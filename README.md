# GSB Wi-Fi Proxy Launcher

**[English](#gsb-wi-fi-proxy-launcher) · [Türkçe](#türkçe)**

A Windows (and Linux) tray app that routes a PC's traffic through a **university HTTP proxy**
on a filtered campus/dorm (GSB/KYK) Wi-Fi, using the user's **own** proxy account.
It brings up a virtual network adapter (**GSB-TUN**) so that all **TCP** and **DNS**
— and optionally **UDP** via a self-hosted relay — flow through one secure tunnel,
instead of only a browser's HTTP proxy setting.

> ⚠️ **Disclaimer.** This is a personal tool, for use with your **own** university
> account and your **own** server. Bypassing network filters/restrictions, defeating
> DPI, **tunneling UDP through an external relay** that the proxy does not allow, or
> hiding traffic may violate the relevant institution's Acceptable Use Policy and can
> lead to account suspension or disciplinary action. Enabling the spoofing, UDP relay
> and tunneling features is entirely at the user's discretion and risk. It does
> **not** cover someone else's accounts or any unauthorized access.

---

## How it works

The campus proxy is an **HTTP `CONNECT` proxy** (Squid + FortiGate) that only allows
`CONNECT` to port **443**. It carries TCP but not UDP, and applies the institution's
filtering. This tool terminates a local userspace TCP/IP stack behind a Wintun
adapter and forwards everything through that proxy with the user's credentials.

```mermaid
flowchart LR
    App["Apps (browser, games, CLI…)"] --> TUN["GSB-TUN<br/>(Wintun virtual adapter)"]
    TUN --> Core["gsb-core (Rust)<br/>userspace TCP/IP · fake-IP DNS"]
    Core -->|"TCP + DNS<br/>CONNECT host:443"| Bridge["gsb-gateway (Go)<br/>127.0.0.1:8880 bridge<br/>WARP-Shield · TLS masking · auth"]
    Core -->|"UDP (udpgw)"| Bridge
    Bridge -->|"CONNECT :443"| Proxy["University HTTP proxy<br/>(Squid + FortiGate)"]
    Proxy --> Internet(("Internet"))
    Bridge -.->|"UDP over TLS :443"| Relay["gsb-relay (your VPS)<br/>udpgw over TLS"]
    Relay -.-> Internet
    Panel["Panel / tray UI<br/>gsb-panel (Rust, Rune)"] ---|"HTTP API<br/>127.0.0.1:8765"| Bridge
```

- **TCP** → `CONNECT host:port` through the proxy. Host names come from a local
  **fake-IP DNS**, so the real hostname reaches the proxy and the campus DNS filter
  is never consulted.
- **DNS** → answered locally with fake IPs (`198.18.0.0/15`); the real name is used
  in the subsequent `CONNECT`.
- **Plain HTTP (:80)** → the proxy refuses `CONNECT :80`, so it is re-sent as an
  ordinary absolute-URI proxied request (keep-alive).
- **UDP** → tunneled as **udpgw** frames over a TLS connection to a user-hosted
  **relay** on `:443` (because the proxy only allows `:443`). Without a relay, UDP is
  dropped and apps fall back to TCP.
- **WARP-Shield / TLS masking** → pre-warmed socket pool, DoH, header stripping, and
  a ClientHello record mutation that helps the real certificate pass DPI inspection.

## Components

| Path | Lang | Role |
|---|---|---|
| `gsb-gateway/control` | Go | Tray app, web panel (`:8765`), HTTP/`CONNECT` bridge (`:8880`), OS integration in `*_windows.go` / `*_linux.go` (TUN supervision, routes, system proxy, secret storage). Ships as a single `GSB_Gateway.exe` with the other pieces embedded. |
| `gsb-gateway/core` | Rust | Data plane: creates the TUN adapter (Wintun on Windows, `/dev/net/tun` on Linux) and terminates traffic in a userspace TCP/IP stack ([tun2proxy]/ipstack), forwarding to the bridge. |
| `gsb-gateway/panel` | Rust | The native panel window, the tray flyout and the Android screens, drawn with [Rune](https://github.com/anomalyco/rune); talks to `control` over its local HTTP API. Embedded as `gsb-panel`; `panel/mobile` builds it as `libgsbpanel.so` for Android. |
| `gsb-gateway/relay` | Go | Optional UDP relay for a Linux VPS: TLS on `:443`, shared-token auth, udpgw forwarding. |
| `ui.html`, `mini.html` | HTML | The web panel and flyout, embedded and served locally. Used in a browser and when `gsb-panel` cannot run. |

See [`gsb-gateway/docs/BEHAVIOR.md`](gsb-gateway/docs/BEHAVIOR.md) for the detailed
behavior and the HTTP API.

## Build

Requirements: Windows, **Go 1.26+**, and **Rust** (stable, through rustup:
`gsb-gateway/panel/rust-toolchain.toml` pins the version the panel needs). The WebView2
runtime (present by default on Windows 10/11) is only the fallback for the panel window.

```powershell
powershell -ExecutionPolicy Bypass -File gsb-gateway\build.ps1
```

This compiles the Rust core and the native panel, stages them plus the signed
`wintun.dll` and the proxy list into `gsb-gateway\control\embedded\`, generates the
app icon, builds a single `GSB_Gateway.exe`, and assembles `dist\` + `GSB_Gateway.zip`.

> The committed `embedded/gsb-core.exe`, `gsb-panel.exe` and `wintun.dll` are empty
> placeholders so `go build` compiles on a fresh clone; `build.ps1` fills them with
> the real binaries. See [`gsb-gateway/control/embedded/README.md`](gsb-gateway/control/embedded/README.md).

## Usage

1. Run `GSB_Gateway.exe` — it lives in the system tray (shield icon). **Left-click**
   opens a small preview flyout next to the tray (status, speed graph, TUN and
   system-proxy switches); **Open detailed panel** there opens the full panel window.
   **Right-click** shows the menu.
2. Enter your university proxy username/password and pick a proxy, then **Save & Connect**.
3. To route traffic choose **System Proxy** (browsers) or **Virtual Adapter / TUN**
   (whole system, incl. UDP via the relay). TUN needs administrator rights.
4. **Force traffic through TUN** keeps Windows from falling back to bare Wi-Fi while
   the tunnel is up.

Settings (credentials are DPAPI-encrypted), the proxy list, usage counters and logs
live in `%APPDATA%\GSB Gateway\`. Nothing sensitive is stored next to the exe.
See [`config.example.json`](config.example.json) for the config shape.

## Linux

The same app runs on Linux (x86_64; systemd distros with NetworkManager and
systemd-resolved). Download `GSB_Gateway-linux-amd64.tar.gz` from the releases, then:

```bash
tar xzf GSB_Gateway-linux-amd64.tar.gz && cd GSB_Gateway && ./install.sh
```

Differences from Windows:

- Only the TUN engine (`gsb-core`) runs privileged, started through **pkexec** (the
  desktop's password prompt); the panel and tray stay unprivileged.
- Routes go through iproute2; sockets bound to the Wi-Fi address leave via the Wi-Fi
  gateway (policy rule), and with systemd-resolved all DNS is pointed at the tunnel.
- **System Proxy** sets GNOME (`gsettings`), KDE (`kioslaverc`) and `HTTP_PROXY` & co.
  via `~/.config/environment.d/`.
- Secrets are sealed with AES-GCM under `~/.config/gsb-gateway/secret.key` (weaker
  than DPAPI: the key file sits next to the config). **Force traffic through TUN**
  and WireSock are Windows-only.
- The tray icon opens the full panel; there is no flyout. If `gsb-panel` cannot run
  (it needs glibc), the panel opens as a Chromium/Chrome/Edge/Brave app window, else in
  the default browser. On GNOME the tray icon needs the AppIndicator extension.

Without a desktop (SSH, a server, a console login) use the terminal settings screen:
`gsb-gateway cli` opens tabs for status, login, the proxy list, network options, the
UDP relay and the phone transfer QR, with keys for TUN (`t`) and the system proxy
(`s`); the password for TUN is asked on the terminal (sudo). It attaches to a running
gateway or starts one in that terminal. Under `sudo` the system proxy still goes to
the invoking user's session. One-shot
commands for scripts: `gsb-gateway cli status | tun on|off | sysproxy on|off |
proxy HOST:PORT | login USER | export | import CODE PIN`. With no X11/Wayland session,
plain `gsb-gateway` starts headless.

Build on Linux with Go 1.26+, Rust, the musl target and `musl-tools` (static core), plus
`libxkbcommon-dev` and `libwayland-dev` for the panel, which is a glibc build:

```bash
rustup target add x86_64-unknown-linux-musl
bash gsb-gateway/build-linux.sh   # -> dist-linux/ + GSB_Gateway-linux-amd64.tar.gz
```

## Android (beta)

The Android app (`gsb-gateway/mobile/android`) runs the same Go bridge as a child
process and the Rust core (`gsb-gateway/core-mobile`) on the TUN that `VpnService`
provides, so WARP-Shield, TLS masking, the proxy list and the UDP relay work as on
the desktop. Its screens are native too: Rune draws them with Vulkan, from the same
code as the desktop panel (`gsb-gateway/panel/src/phone.rs`). The home screen has the
connect button; "Ayrıntılı ayarlar" opens the proxy, network and relay settings. It
adds settings import by QR code, a live-speed notification, a Quick Settings tile,
Always-on VPN support and per-app exclusion. Passwords are encrypted with a key
wrapped by the Android Keystore. Turn Android's Private DNS to "Automatic" or "Off":
the proxy only allows port 443, so strict DNS-over-TLS cannot work.

Build with the Android SDK (platform 36, NDK 28.2), JDK 17–21, Go and Rust with the
Android targets: `bash gsb-gateway/build-android.sh` → `GSB_Gateway-android.apk`.

## UDP relay (optional)

To carry UDP (voice, games, QUIC), run `gsb-relay` on a Linux server you control; it
must listen on **:443** because the proxy only allows `CONNECT :443`.

```bash
# on the server (from the built dist\server\ artifacts)
sudo install -m0755 gsb-relay /usr/local/bin/gsb-relay
sudo install -m0644 gsb-relay.service /etc/systemd/system/gsb-relay.service
sudo systemctl daemon-reload && sudo systemctl enable --now gsb-relay
# read the generated token + certificate SHA-256 to enter in the panel:
journalctl -u gsb-relay --no-pager | head
sudo cat /var/lib/private/gsb-relay/token
```

The relay authenticates clients with a shared token and pins its self-signed
certificate by SHA-256 fingerprint; by default it refuses private/loopback UDP
destinations.

## Security & privacy notes

- Passwords and the relay token are encrypted at rest with Windows **DPAPI** (bound
  to your user account); the panel is bound to `127.0.0.1` and rejects cross-origin
  requests.
- The proxy still sees the **destination** (IP, or hostname unless IP-connect mode is
  on) and the data volume; it does not see HTTPS contents except on domains the
  institution actively MITM-inspects. DNS lookups are hidden from the campus resolver.
- A single heavy encrypted flow to one datacenter IP (the relay) is itself a clear
  sign that a tunnel is in use.
- **Anonymous usage count.** The start-up notice describes it, and continuing past the
  notice accepts it; nothing is sent before that. The app then reports once a day:
  its version, the operating system, and whether this is its first report ever or
  this month. There is no user or device ID and nothing about your account, proxy or
  browsing. The report goes through your proxy, so the counter sees the proxy's address,
  not yours; the counter stores only daily totals, but the service it runs on may keep
  connection records for a limited time. The proxy sees a connection to the counter's IP.
  Code:
  [`control/usage_count.go`](gsb-gateway/control/usage_count.go),
  [`counter/worker.js`](gsb-gateway/counter/worker.js).

## License

Licensed under the **Apache License 2.0** — see [LICENSE](LICENSE).

---

# Türkçe

Filtreli bir kampüs/yurt (GSB/KYK) Wi-Fi ağında, kullanıcının **kendi** üniversite
proxy hesabıyla, bilgisayarın trafiğini bir **üniversite HTTP proxy'si** üzerinden
yönlendiren bir Windows (ve Linux) tepsi (tray) uygulaması. Sanal bir ağ bağdaştırıcısı
(**GSB-TUN**) oluşturur; böylece yalnızca tarayıcının proxy ayarı değil, tüm **TCP**
ve **DNS** — ve isteğe bağlı olarak kendi sunucunuzdaki bir röle ile **UDP** — tek bir
güvenli tünelden akar.

> ⚠️ **Sorumluluk Reddi.** Bu araç; kullanıcının **kendi** üniversite hesabı ve
> **kendi** sunucusuyla kişisel kullanım içindir. Ağ filtrelerini/kısıtlamalarını
> atlatmak, DPI'ı aşmak, proxy'nin izin vermediği **UDP trafiğini harici bir röle
> üzerinden tünellemek** veya trafiği gizlemek ilgili kurumun ağ kullanım politikasına
> (AUP) aykırı olabilir ve hesabın askıya alınması dâhil disiplin sonuçları doğurabilir.
> Spoofing, UDP rölesi ve tünelleme özelliklerini kullanmak tamamen kullanıcının
> inisiyatifindedir; her türlü sorumluluk kullanıcıya aittir. Başkasına ait hesapları
> veya izinsiz erişimi kapsamaz.

### Nasıl çalışır

Kampüs proxy'si yalnızca **443 portuna `CONNECT`** izni veren bir HTTP proxy'sidir
(Squid + FortiGate); TCP taşır, UDP taşımaz ve kurumun filtresini uygular. Bu araç,
Wintun adaptörünün arkasında yerel bir TCP/IP yığını çalıştırıp her şeyi kullanıcının
kimlik bilgileriyle bu proxy'den geçirir. Mimari şema için yukarıdaki İngilizce
bölümdeki diyagrama bakın.

- **TCP** → proxy üzerinden `CONNECT host:port`. Alan adları yerel **sahte-IP DNS**'ten
  gelir; gerçek ad proxy'ye iletilir, kampüs DNS filtresi devreye girmez.
- **DNS** → yerel olarak sahte IP'lerle (`198.18.0.0/15`) yanıtlanır.
- **Düz HTTP (:80)** → proxy `CONNECT :80`'i reddettiği için normal proxy isteğine çevrilir.
- **UDP** → `:443`'te çalışan, kullanıcıya ait bir **röleye** TLS üzerinden **udpgw**
  çerçeveleri olarak tünellenir. Röle yoksa UDP düşürülür.
- **WARP-Shield / TLS maskeleme** → ön-ısıtmalı soket havuzu, DoH, başlık temizleme ve
  DPI'ı atlatmaya yardımcı ClientHello maskelemesi.

### Derleme

Gereksinimler: Windows, **Go 1.26+**, **Rust** (stable, rustup ile; panelin sürümünü
`gsb-gateway/panel/rust-toolchain.toml` belirler). WebView2 çalışma zamanı (Windows
10/11'de varsayılan gelir) yalnızca panel penceresinin yedeğidir.

```powershell
powershell -ExecutionPolicy Bypass -File gsb-gateway\build.ps1
```

Bu komut; Rust çekirdeğini ve yerel paneli (`gsb-panel`, Rune) derler, onları +
imzalı `wintun.dll`'i + proxy listesini `gsb-gateway\control\embedded\` altına yerleştirir, ikonu üretir, **tek parça**
`GSB_Gateway.exe` üretir ve `dist\` + `GSB_Gateway.zip` hazırlar.

### Kullanım

1. `GSB_Gateway.exe`'yi çalıştırın — sistem tepsisinde (kalkan simgesi) durur. **Sol
   tık** tepsinin yanında küçük bir önizleme açar (durum, hız grafiği, TUN ve sistem
   proxy anahtarları); oradaki **Detaylı Paneli Aç** geniş paneli açar. **Sağ tık** menü.
2. Üniversite proxy kullanıcı adı/şifrenizi girip bir proxy seçin, **Kaydet ve Bağlan**.
3. Trafiği yönlendirmek için **Sistem Proxy** (tarayıcılar) veya **Sanal Adaptör / TUN**
   (tüm sistem, UDP dâhil) seçin. TUN yönetici izni ister.
4. **Trafiği TUN'a Zorla**, tünel açıkken Windows'un Wi-Fi'ye düşmesini engeller.

Ayarlar (şifreler DPAPI ile şifreli), proxy listesi, kullanım sayaçları ve loglar
`%APPDATA%\GSB Gateway\` altında tutulur; exe'nin yanına hassas bir şey yazılmaz.

### Linux

Aynı uygulama Linux'ta da çalışır (x86_64; systemd + NetworkManager +
systemd-resolved). Sürümlerden `GSB_Gateway-linux-amd64.tar.gz`'yi indirin:

```bash
tar xzf GSB_Gateway-linux-amd64.tar.gz && cd GSB_Gateway && ./install.sh
```

- Yalnızca TUN motoru (`gsb-core`) yetkiyle çalışır; **pkexec** parola penceresi
  açılır. Panel ve tepsi normal kullanıcıda kalır.
- **Sistem Proxy**; GNOME, KDE ve `~/.config/environment.d/` (HTTP_PROXY) ayarlarını yapar.
- Şifreler `~/.config/gsb-gateway/secret.key` ile AES-GCM şifrelenir (DPAPI kadar
  güçlü değildir). **Trafiği TUN'a Zorla** ve WireSock yalnızca Windows içindir.
- Masaüstü yoksa (SSH, sunucu) `gsb-gateway cli` terminalde ayar ekranını açar: durum,
  giriş, proxy listesi, ağ ayarları, UDP rölesi ve telefona aktarım QR'ı; `t` sanal
  adaptör, `s` sistem proxy. Betikler için: `gsb-gateway cli status`, `tun on|off`,
  `export` vb.
- Derleme: `bash gsb-gateway/build-linux.sh` (Go, Rust, musl hedefi, `musl-tools`;
  panel için `libxkbcommon-dev` ve `libwayland-dev`). `gsb-panel` çalışamazsa panel
  tarayıcıda açılır.

### Android (beta)

Android uygulaması (`gsb-gateway/mobile/android`) masaüstündeki Go köprüsünü
çalıştırır, ekranlarını da masaüstü paneli gibi Rune çizer (Vulkan gerekir);
trafik Android'in VPN arayüzünden Rust çekirdeğe gider. Ana ekranda bağlan düğmesi,
"Ayrıntılı ayarlar"da proxy, ağ ve röle ayarları vardır. QR ile ayar aktarımı, bildirimde canlı hız,
Hızlı Ayarlar kutucuğu, her zaman açık VPN ve uygulama hariç tutma vardır. Android'in
"Özel DNS" ayarını "Otomatik" ya da "Kapalı" yapın. Derleme: `bash gsb-gateway/build-android.sh`.

### UDP rölesi (isteğe bağlı)

Sesli arama/oyun/QUIC gibi UDP trafiğini taşımak için kendi Linux sunucunuzda
`gsb-relay`'i çalıştırın; proxy yalnızca `CONNECT :443`'e izin verdiği için **:443**'te
dinlemelidir. Kurulum adımları yukarıdaki İngilizce bölümdedir. Röle, istemcileri
paylaşılan bir token ile doğrular ve sertifikasını SHA-256 parmak iziyle sabitler.

### Gizlilik: anonim kullanım sayımı

Açılış penceresinde anlatılır; **"Anladım, devam et"** ile kabul edilir ve öncesinde hiçbir
şey gönderilmez. Kabulden sonra uygulama günde bir kez şunları gönderir:
sürüm, işletim sistemi, bunun ilk sinyal ve bu ayki ilk sinyal olup olmadığı. Kullanıcı
ya da cihaz kimliği yoktur; hesap, üniversite, proxy ve gezinme bilgisi gönderilmez.

Sinyal proxy'nizin üzerinden gider: sayaç sizin değil proxy'nin adresini görür, proxy de
sayacın IP adresine bir bağlantı görür. Sayaç yalnızca günlük toplamları saklar; üzerinde
çalıştığı hizmet bağlantı kayıtlarını sınırlı bir süre tutabilir.

### Lisans

**Apache License 2.0** — bkz. [LICENSE](LICENSE).
