//go:build linux && !android

package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"rsc.io/qr"
)

// `gsb-gateway cli` is the terminal front end for machines without a desktop
// (servers, SSH, a console login). It talks to a running gateway through the
// same HTTP API as the web panel; when none is running it starts one inside
// its own process and stops it again on exit. Without a subcommand it opens
// the interactive settings screen (tui_linux.go).

const cliUsage = `kullanım: gsb-gateway cli [seçenekler] [komut]

Komutsuz: etkileşimli ayar ekranını açar (sekmeler, formlar, tablo).

Komutlar (çalışan bir gsb-gateway gerekir, ör. gsb-gateway --no-tray):
  status                  durumu yazdır
  tun on|off              sanal adaptörü (VPN) aç/kapat
  sysproxy on|off         sistem proxy ayarını aç/kapat
  proxy HOST:PORT         etkin proxy'yi seç
  login KULLANICI         giriş bilgilerini kaydet (parola terminalden sorulur)
  export                  telefona aktarım QR kodu + PIN göster
  import KOD PIN          başka cihazdan alınan aktarım kodunu içe aktar

Seçenekler:
`

// headlessDefault: with no X11/Wayland session there is no tray or browser.
func headlessDefault() bool {
	return os.Getenv("DISPLAY") == "" && os.Getenv("WAYLAND_DISPLAY") == ""
}

func runSubcommand(name string, args []string) bool {
	if name != "cli" && name != "tui" {
		return false
	}
	fs := flag.NewFlagSet("cli", flag.ExitOnError)
	api := fs.String("api", webUIAddr, "bağlanılacak gsb-gateway paneli (host:port)")
	dir := fs.String("data-dir", "", "gömülü çalıştırmada ayar klasörü (varsayılan: ~/.config/gsb-gateway)")
	fs.Usage = func() {
		fmt.Fprint(os.Stderr, cliUsage)
		fs.PrintDefaults()
	}
	fs.Parse(args)
	c := &cliClient{base: "http://" + *api, host: *api, hc: &http.Client{Timeout: 150 * time.Second}}

	if fs.NArg() == 0 {
		os.Exit(runTUI(c, *api, *dir))
	}
	if err := runCLICommand(c, fs.Args()); err != nil {
		fmt.Fprintln(os.Stderr, "hata:", err)
		os.Exit(1)
	}
	return true
}

// ---- API client ----

type cliClient struct {
	base, host string
	hc         *http.Client
}

func (c *cliClient) reachable() bool {
	conn, err := net.DialTimeout("tcp", c.host, 500*time.Millisecond)
	if err != nil {
		return false
	}
	conn.Close()
	return true
}

func (c *cliClient) do(method, path string, body, out any) error {
	var rd *bytes.Reader
	if body != nil {
		raw, _ := json.Marshal(body)
		rd = bytes.NewReader(raw)
	} else {
		rd = bytes.NewReader(nil)
	}
	req, err := http.NewRequest(method, c.base+path, rd)
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := c.hc.Do(req)
	if err != nil {
		return errors.New("gsb-gateway'e ulaşılamadı (" + c.host + ")")
	}
	defer resp.Body.Close()
	if out == nil {
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(out)
}

func (c *cliClient) get(path string, out any) error        { return c.do("GET", path, nil, out) }
func (c *cliClient) post(path string, body, out any) error { return c.do("POST", path, body, out) }

// okReply is the common {"ok": …, "error": …} answer shape.
type okReply struct {
	OK      bool   `json:"ok"`
	Error   string `json:"error"`
	Message string `json:"message"`
}

func (r okReply) err(fallback string) error {
	if r.OK {
		return nil
	}
	if r.Error != "" {
		return errors.New(r.Error)
	}
	if r.Message != "" {
		return errors.New(r.Message)
	}
	return errors.New(fallback)
}

// cliStatus mirrors /api/status (apiStatus in api.go).
type cliStatus struct {
	Wifi   WifiInfo `json:"wifi"`
	Config struct {
		ActiveProxyHost    string `json:"active_proxy_host"`
		ActiveProxyPort    int    `json:"active_proxy_port"`
		ActiveProxyUni     string `json:"active_proxy_uni"`
		ActiveProxyIP      string `json:"active_proxy_ip"`
		Username           string `json:"username"`
		HasPassword        bool   `json:"has_password"`
		WarpShieldEnabled  bool   `json:"warp_shield_enabled"`
		IPConnectMode      bool   `json:"ip_connect_mode"`
		TLSFragmentEnabled bool   `json:"tls_fragment_enabled"`
		TLSFragmentMode    string `json:"tls_fragment_mode"`
		BindToWifi         bool   `json:"bind_to_wifi"`
	} `json:"config"`
	SysProxy SysProxyStatus `json:"sys_proxy"`
	Tun      TunStatus      `json:"tun"`
	Relay    struct {
		Server      string `json:"server"`
		HasToken    bool   `json:"has_token"`
		Fingerprint string `json:"fingerprint"`
	} `json:"relay"`
	Stats struct {
		ActiveConnections  int64      `json:"active_connections"`
		PooledHits         int64      `json:"pooled_hits"`
		AnonymizedConnects int64      `json:"anonymized_connects"`
		BytesTransferred   int64      `json:"bytes_transferred"`
		TotalBytes         int64      `json:"total_bytes"`
		LastError          string     `json:"last_error"`
		LastSpeedMbps      float64    `json:"last_speed_mbps"`
		ScanInProgress     bool       `json:"scan_in_progress"`
		Last8888           *Check8888 `json:"last_8888_check"`
	} `json:"stats"`
	Proxies []ProxyItem `json:"proxies"`
}

// ---- one-shot commands ----

func runCLICommand(c *cliClient, args []string) error {
	if !c.reachable() {
		return errors.New("gsb-gateway çalışmıyor; önce `gsb-gateway --no-tray` (veya systemd servisi) ile başlatın ya da `gsb-gateway cli` ile etkileşimli açın")
	}
	onOff := func() (bool, error) {
		if len(args) < 2 || (args[1] != "on" && args[1] != "off") {
			return false, fmt.Errorf("`%s on` ya da `%s off` yazın", args[0], args[0])
		}
		return args[1] == "on", nil
	}
	switch args[0] {
	case "status":
		var st cliStatus
		if err := c.get("/api/status", &st); err != nil {
			return err
		}
		fmt.Print(statusText(&st))
		return nil
	case "tun":
		on, err := onOff()
		if err != nil {
			return err
		}
		if on {
			fmt.Println("Sanal adaptör açılıyor…")
		}
		var r okReply
		if err := c.post("/api/tun/toggle", map[string]any{"enable": on}, &r); err != nil {
			return err
		}
		if err := r.err("TUN değiştirilemedi"); err != nil {
			if os.Geteuid() != 0 {
				return fmt.Errorf("%w\nParola arka plandaki gsb-gateway'den sorulamıyorsa `sudo gsb-gateway cli` ile açın", err)
			}
			return err
		}
		fmt.Println(map[bool]string{true: "Sanal adaptör açık.", false: "Sanal adaptör kapalı."}[on])
		return nil
	case "sysproxy":
		on, err := onOff()
		if err != nil {
			return err
		}
		var r okReply
		if err := c.post("/api/sysproxy/toggle", map[string]any{"enable": on}, &r); err != nil {
			return err
		}
		if err := r.err("Sistem proxy ayarlanamadı (gsettings/kwriteconfig yok mu?)"); err != nil {
			return err
		}
		fmt.Println(map[bool]string{true: "Sistem proxy açık.", false: "Sistem proxy kapalı."}[on])
		return nil
	case "proxy":
		if len(args) < 2 {
			return errors.New("`proxy HOST:PORT` yazın")
		}
		host, port, ok := strings.Cut(args[1], ":")
		if !ok || host == "" {
			return errors.New("adres HOST:PORT biçiminde olmalı (ör. 193.140.97.32:8080)")
		}
		var r okReply
		if err := c.post("/api/proxy/select", map[string]any{"host": host, "port": port}, &r); err != nil {
			return err
		}
		if err := r.err("proxy seçilemedi"); err != nil {
			return err
		}
		fmt.Println("Etkin proxy:", args[1])
		return nil
	case "login":
		if len(args) < 2 {
			return errors.New("`login KULLANICI` yazın")
		}
		pass, err := readPassword("Parola: ")
		if err != nil {
			return err
		}
		var r okReply
		if err := c.post("/api/proxy/select", map[string]any{"username": args[1], "password": pass}, &r); err != nil {
			return err
		}
		if err := r.err("giriş bilgileri kaydedilemedi"); err != nil {
			return err
		}
		fmt.Println("Giriş bilgileri kaydedildi.")
		return nil
	case "export":
		var r struct {
			okReply
			Code    string `json:"code"`
			PIN     string `json:"pin"`
			Expires int64  `json:"expires"`
		}
		if err := c.post("/api/transfer/export", nil, &r); err != nil {
			return err
		}
		if err := r.err("aktarım kodu oluşturulamadı"); err != nil {
			return err
		}
		fmt.Println("Telefonda GSB Gateway → Bilgisayardan aktar → bu QR'ı okutun:")
		fmt.Println()
		fmt.Print(qrANSI(r.Code))
		fmt.Printf("\nPIN: %s   (%s'e kadar geçerli)\n", r.PIN, time.Unix(r.Expires, 0).Format("15:04"))
		fmt.Printf("Kamera çalışmazsa kodu yapıştırın:\n%s\n", r.Code)
		return nil
	case "import":
		if len(args) < 3 {
			return errors.New("`import KOD PIN` yazın")
		}
		var r struct {
			okReply
			Proxy string `json:"proxy"`
			Uni   string `json:"uni"`
		}
		if err := c.post("/api/transfer/import", map[string]any{"code": args[1], "pin": args[2]}, &r); err != nil {
			return err
		}
		if err := r.err("aktarılamadı"); err != nil {
			return err
		}
		fmt.Printf("Aktarıldı: %s (%s)\n", r.Uni, r.Proxy)
		return nil
	case "help", "-h", "--help":
		fmt.Print(cliUsage)
		return nil
	}
	return fmt.Errorf("bilinmeyen komut %q; `gsb-gateway cli help`", args[0])
}

func onOffTR(b bool) string {
	if b {
		return "açık"
	}
	return "kapalı"
}

func statusText(st *cliStatus) string {
	var b strings.Builder
	c := st.Config
	proxy := "seçilmedi"
	if c.ActiveProxyHost != "" {
		proxy = fmt.Sprintf("%s (%s:%d)", c.ActiveProxyUni, c.ActiveProxyHost, c.ActiveProxyPort)
	}
	user := "girilmedi"
	if c.Username != "" {
		user = c.Username
		if !c.HasPassword {
			user += " (parola yok)"
		}
	}
	fmt.Fprintf(&b, "Proxy        : %s\n", proxy)
	fmt.Fprintf(&b, "Kullanıcı    : %s\n", user)
	if st.Wifi.Connected {
		fmt.Fprintf(&b, "Ağ           : %s %s → %s\n", st.Wifi.AdapterName, st.Wifi.IP, st.Wifi.Gateway)
	} else {
		fmt.Fprintf(&b, "Ağ           : Wi-Fi bulunamadı\n")
	}
	tun := onOffTR(st.Tun.Running)
	if st.Tun.Running {
		tun += " (" + st.Tun.Adapter + map[bool]string{true: ", TCP+UDP", false: ", TCP+DNS"}[st.Tun.UDP] + ")"
	} else if st.Tun.LastError != "" {
		tun += " — son hata: " + st.Tun.LastError
	}
	fmt.Fprintf(&b, "Sanal adaptör: %s\n", tun)
	fmt.Fprintf(&b, "Sistem proxy : %s\n", onOffTR(st.SysProxy.Enabled))
	tls := onOffTR(c.TLSFragmentEnabled)
	if c.TLSFragmentEnabled {
		tls += " (" + c.TLSFragmentMode + ")"
	}
	fmt.Fprintf(&b, "WARP-Shield  : %s · TLS maskeleme %s · IP bağlantı %s · Wi-Fi kilidi %s\n",
		onOffTR(c.WarpShieldEnabled), tls, onOffTR(c.IPConnectMode), onOffTR(c.BindToWifi))
	relay := "yok"
	if st.Relay.Server != "" {
		relay = st.Relay.Server + map[bool]string{true: " (token kayıtlı)", false: " (token yok)"}[st.Relay.HasToken]
	}
	fmt.Fprintf(&b, "UDP rölesi   : %s\n", relay)
	fmt.Fprintf(&b, "Trafik       : oturum %s · toplam %s · %d aktif tünel\n",
		fmtSize(st.Stats.BytesTransferred), fmtSize(st.Stats.TotalBytes), st.Stats.ActiveConnections)
	if k := st.Stats.Last8888; k != nil && k.ExitIP != "" && k.ExitIP != "-" {
		fmt.Fprintf(&b, "Çıkış IP     : %s %s\n", k.ExitIP, k.ExitOrg)
	}
	return b.String()
}

func fmtSize(n int64) string {
	switch {
	case n < 1<<20:
		return fmt.Sprintf("%.1f KB", float64(n)/1024)
	case n < 1<<30:
		return fmt.Sprintf("%.1f MB", float64(n)/(1<<20))
	default:
		return fmt.Sprintf("%.2f GB", float64(n)/(1<<30))
	}
}

// qrLines renders text as a QR code with half-block characters, two modules
// per character cell, including the 4-module quiet zone. "█" is a light
// module pair, so the code reads on dark and light terminals alike when the
// caller paints it white on black.
func qrLines(text string) ([]string, error) {
	code, err := qr.Encode(text, qr.L)
	if err != nil {
		return nil, err
	}
	light := func(x, y int) bool { return !code.Black(x-4, y-4) }
	n := code.Size + 8
	var lines []string
	for y := 0; y < n; y += 2 {
		var b strings.Builder
		for x := 0; x < n; x++ {
			top, bottom := light(x, y), y+1 >= n || light(x, y+1)
			switch {
			case top && bottom:
				b.WriteRune('█')
			case top:
				b.WriteRune('▀')
			case bottom:
				b.WriteRune('▄')
			default:
				b.WriteRune(' ')
			}
		}
		lines = append(lines, b.String())
	}
	return lines, nil
}

func qrANSI(text string) string {
	lines, err := qrLines(text)
	if err != nil {
		return "QR oluşturulamadı: " + err.Error() + "\n"
	}
	var b strings.Builder
	for _, l := range lines {
		b.WriteString("\x1b[97;40m" + l + "\x1b[0m\n")
	}
	return b.String()
}

// embedGateway starts a gateway inside this process for the terminal UI. Its
// log lines go to <data>/gateway.log instead of the screen; the returned file
// is the original stdout, for messages printed while the UI is suspended.
func embedGateway(c *cliClient, dir string) (*os.File, error) {
	d := dir
	if d == "" {
		d = defaultDataDir()
	}
	if err := os.MkdirAll(d, 0o700); err != nil {
		return nil, err
	}
	logf, err := os.OpenFile(filepath.Join(d, "gateway.log"), os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return nil, err
	}
	tty := os.Stdout
	os.Stdout, os.Stderr = logf, logf
	startGateway(dir, false, false)
	for i := 0; i < 50 && !c.reachable(); i++ {
		time.Sleep(200 * time.Millisecond)
	}
	if !c.reachable() {
		return tty, errors.New("gömülü gsb-gateway başlatılamadı; ayrıntı: " + logf.Name())
	}
	return tty, nil
}
