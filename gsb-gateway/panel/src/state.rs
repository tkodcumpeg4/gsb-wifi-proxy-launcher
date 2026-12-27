//! Window state and every action the panel can take. Requests run on their own
//! threads and land back on the UI thread through `AppHandle::update`.

use std::collections::VecDeque;
use std::time::Instant;

use rune::{AppHandle, SecretInput, TextEdit};
use serde_json::{Value, json};

use crate::api::{Api, Status};
use crate::phone::Phone;

#[derive(Clone, Copy, PartialEq)]
pub enum Window { Panel, Mini, Phone }

#[derive(Clone, Copy, PartialEq)]
pub enum Tab { Login, Net, List, Relay }

#[derive(Clone, Copy, PartialEq)]
pub enum Dialog { None, Intro, Transfer, Elevate }

#[derive(Clone, Default)]
pub struct Transfer { pub code: String, pub pin: String, pub qr_data_url: String, pub expires: u64, pub copied: bool }

#[derive(Clone, Copy)]
pub struct Sample { pub rate: f32, pub conns: f32 }

pub struct S {
    pub window: Window,
    pub api: Option<Api>,
    pub handle: Option<AppHandle<S>>,
    /// What only the Android app has: its host and the state of its pages.
    pub phone: Phone,
    pub status: Status,
    /// The control plane answered the last poll.
    pub online: bool,
    pub log: String,
    pub tab: Tab,
    pub dialog: Dialog,
    pub transfer: Transfer,
    /// Path of the request in flight, if any; its button shows as disabled.
    pub busy: Option<&'static str>,
    pub history: VecDeque<Sample>,
    pub show_metrics: bool,
    pub user: TextEdit,
    pub pass: SecretInput,
    pub filter: TextEdit,
    pub new_uni: TextEdit,
    pub new_addr: TextEdit,
    pub relay_server: TextEdit,
    pub relay_token: SecretInput,
    pub relay_fp: TextEdit,
    pub last_sample: Option<(Instant, u64)>,
    /// Last values copied from the status into the fields: a field that still
    /// holds them was not edited, so newer values may replace it.
    pub seen: [String; 3],
}

impl S {
    pub fn new(window: Window, api: Option<Api>) -> Self {
        let line = |s: &str| TextEdit::new(s);
        S {
            window, api, handle: None, phone: Phone::default(), status: Status::default(), online: false, log: "Hazır.".into(),
            tab: Tab::Login, dialog: if window == Window::Panel { Dialog::Intro } else { Dialog::None },
            transfer: Transfer::default(), busy: None, history: VecDeque::new(), show_metrics: false,
            user: line(""), pass: SecretInput::empty(), filter: line(""), new_uni: line(""), new_addr: line(""),
            relay_server: line(""), relay_token: SecretInput::empty(), relay_fp: line(""),
            last_sample: None, seen: Default::default(),
        }
    }

    /// Fills the window with the fixture, for `--scene` renders and tests.
    pub fn demo(&mut self) {
        let st: Status = serde_json::from_str(include_str!("../fixtures/status.json")).expect("fixture");
        self.api = None;
        self.dialog = Dialog::None;
        self.land(st);
        self.history = (0..60).map(|i| {
            let x = i as f32 * 0.21;
            Sample { rate: ((x.sin() + 1.2) * 900.0 + (x * 3.1).cos().abs() * 700.0) * 1024.0, conns: 14.0 + (x * 0.7).sin() * 9.0 }
        }).collect();
        self.log = "[1] Wi-Fi: 198.51.100.121\n[3] Proxy CONNECT: 200 (38 ms)\n[5] 8.8.8.8 Doğrulaması: BAŞARILI! (61 ms)".into();
    }

    pub fn land(&mut self, st: Status) {
        self.online = true;
        let now = Instant::now();
        let total = st.stats.bytes_transferred;
        let rate = match self.last_sample {
            Some((t, b)) if now > t => total.saturating_sub(b) as f32 / (now - t).as_secs_f32(),
            _ => 0.0,
        };
        self.last_sample = Some((now, total));
        self.history.push_back(Sample { rate, conns: st.stats.active_connections as f32 });
        if self.history.len() > 60 { self.history.pop_front(); }
        let fresh = [&st.config.username, &st.relay.server, &st.relay.fingerprint];
        for ((field, seen), new) in [&mut self.user, &mut self.relay_server, &mut self.relay_fp].into_iter().zip(&mut self.seen).zip(fresh) {
            if field.text == *seen && *seen != *new { *field = TextEdit::new(new.as_str()); *seen = new.clone(); }
        }
        self.status = st;
        self.phone_landed();
    }

    pub fn rate(&self) -> f64 { self.history.back().map_or(0.0, |s| s.rate as f64) }

    pub fn refresh(&self) {
        let (Some(api), Some(h)) = (self.api, self.handle.clone()) else { return };
        let host = self.phone.host.clone();
        std::thread::spawn(move || {
            let r = crate::phone::status(api, host.as_ref());
            h.update(move |s, _| s.land_phone(r));
        });
    }

    /// Posts and hands the answer to `done`, then refreshes. One at a time:
    /// a second click while a request runs does nothing.
    pub fn send(&mut self, path: &'static str, body: Value, done: impl FnOnce(&mut S, Value) + Send + 'static) {
        let (Some(api), Some(h)) = (self.api, self.handle.clone()) else { return };
        if self.busy.is_some() { return }
        self.busy = Some(path);
        std::thread::spawn(move || {
            let r = api.post(path, &body);
            h.update(move |s, _| {
                s.busy = None;
                match r { Ok(v) => done(s, v), Err(e) => s.log = format!("> Hata: {e}") }
                s.refresh();
            });
        });
    }

    fn show_diag(&mut self, v: &Value) {
        if let Some(logs) = v["diag"]["logs"].as_array() {
            self.log = logs.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
        }
    }

    pub fn toggle_tun(&mut self) {
        if self.window == Window::Phone { return self.toggle_vpn() }
        let on = self.status.tun.running;
        if !on && !self.status.is_admin { self.dialog = Dialog::Elevate; return }
        self.log = if on { "> Sanal adaptör kapatılıyor, rotalar geri alınıyor..." } else { "> GSB-TUN sanal adaptörü oluşturuluyor..." }.into();
        self.send("/api/tun/toggle", json!({"enable": !on}), move |s, v| {
            s.log = if v["ok"] != true { format!("> Hata: {}", v["error"].as_str().unwrap_or("Bilinmeyen hata")) }
                else if on { "> Sanal adaptör kapatıldı. Trafik normal Wi-Fi rotasına döndü.".into() }
                else if v["tun"]["udp"] == true { "> Sanal adaptör aktif: TCP ve DNS proxy'den, UDP röleden akıyor.".into() }
                else { "> Sanal adaptör aktif: TCP ve DNS proxy'den akıyor. UDP engellendi; uygulamalar TCP'ye geçer.".into() };
        });
    }

    pub fn elevate(&mut self) {
        self.dialog = Dialog::None;
        self.log = "> Yönetici olarak yeniden başlatılıyor (UAC onayı bekleniyor)...".into();
        self.send("/api/app/elevate", json!({}), |_, _| {});
    }

    pub fn toggle_sys_proxy(&mut self) {
        let on = self.status.sys_proxy.enabled;
        self.send("/api/sysproxy/toggle", json!({"enable": !on}), |s, v| if v["ok"] != true { s.log = "> Sistem proxy'si değiştirilemedi.".into() });
    }

    /// `None` saves the typed credentials for the active proxy; `Some` selects another one.
    pub fn select_proxy(&mut self, target: Option<(String, u16, String)>) {
        let mut body = json!({"username": self.user.text, "password": self.password_text()});
        if let Some((host, port, uni)) = target {
            self.log = format!("> {uni} ({host}:{port}) seçiliyor...");
            body["host"] = host.into(); body["port"] = port.into(); body["uni"] = uni.into();
        } else {
            self.log = "> Proxy bağlantısı ve 8.8.8.8 erişimi doğrulanıyor...".into();
        }
        self.send("/api/proxy/select", body, |s, v| {
            s.pass = SecretInput::empty();
            s.seen[0] = s.user.text.to_string();
            s.show_diag(&v);
        });
    }

    pub fn add_proxy(&mut self) {
        if self.new_addr.text.trim().is_empty() { self.log = "> Lütfen IP:Port girin.".into(); return }
        self.send("/api/proxy/add", json!({"uni": self.new_uni.text, "host_port": self.new_addr.text}), |s, v| {
            if v["ok"] == true { s.new_uni = TextEdit::new(""); s.new_addr = TextEdit::new(""); s.log = "> Proxy eklendi.".into(); }
            else { s.log = format!("> Hata: {}", v["error"].as_str().unwrap_or("Eklenemedi")); }
        });
    }

    pub fn scan(&mut self) { self.send("/api/proxy/scan", json!({}), |_, _| {}); }

    pub fn test_8888(&mut self) {
        self.log = "> 8.8.8.8 doğrulaması yapılıyor...".into();
        self.send("/api/test/8888", json!({}), |s, v| s.show_diag(&v));
    }

    pub fn test_speed(&mut self) {
        self.log = "> Hız ölçümü yapılıyor...".into();
        self.send("/api/test/speed", json!({}), |s, v| s.log = if v["ok"] == true { format!("> {}", v["log"].as_str().unwrap_or("")) }
            else { format!("> Hata: {}", v["error"].as_str().unwrap_or("Bilinmeyen hata")) });
    }

    pub fn set_shield(&mut self, shield: bool, tls: bool, ip: bool) {
        self.send("/api/warp/toggle", json!({"mode": "shield", "enable": shield, "tls_fragment": tls, "ip_connect_mode": ip}), |_, _| {});
    }

    pub fn toggle_wiresock(&mut self) {
        let on = self.status.stats.wiresock_running;
        self.send("/api/warp/toggle", json!({"mode": "wiresock", "enable": !on}), |s, v| if let Some(m) = v["message"].as_str() { s.log = format!("[WireSock] {m}") });
    }

    pub fn set_bind_wifi(&mut self, on: bool) { self.send("/api/wifi/bind", json!({"bind_to_wifi": on}), |_, _| {}); }
    /// "Anladım, devam et": going past the notice accepts the usage count it
    /// describes. If the notice could not mention it yet, the next start does.
    pub fn accept_intro(&mut self) {
        self.close_dialog();
        if self.window == Window::Phone { return self.accept_phone_notice() }
        let count = &self.status.usage_count;
        if self.online && count.available && !count.accepted { self.send("/api/usage/accept", json!({}), |_, _| {}); }
    }
    pub fn set_force_tun(&mut self, on: bool) { self.send("/api/tun/force", json!({"enable": on}), |_, _| {}); }

    pub fn connect_wifi(&mut self) {
        self.log = "> GSBWIFI ağına bağlanılıyor...".into();
        self.send("/api/wifi/connect", json!({}), |s, v| s.log = match v["output"].as_str() {
            Some(o) if !o.is_empty() => o.into(),
            _ if v["ok"] == true => "Bağlandı.".into(),
            _ => "Bağlanılamadı.".into(),
        });
    }

    pub fn save_relay(&mut self) {
        let body = json!({"server": self.relay_server.text, "token": self.relay_token_text(), "fingerprint": self.relay_fp.text});
        self.send("/api/tun/udpgw", body, |s, v| {
            if v["ok"] != true { s.log = format!("> Hata: {}", v["error"].as_str().unwrap_or("Kaydedilemedi")); return }
            s.log = format!("> Röle ayarları kaydedildi. {}", v["note"].as_str().unwrap_or(""));
            s.relay_token = SecretInput::empty();
            s.seen[1] = s.relay_server.text.to_string();
            s.seen[2] = s.relay_fp.text.to_string();
        });
    }

    pub fn test_relay(&mut self) {
        self.log = "> Röle test ediliyor (proxy → röle → 1.1.1.1:53 UDP)...".into();
        self.send("/api/relay/test", json!({}), |s, v| s.log = if v["ok"] == true { format!("> Röle çalışıyor: UDP DNS yanıtı {} ms içinde geldi.", v["latency_ms"]) }
            else { format!("> Röle hatası: {}", v["error"].as_str().unwrap_or("Bilinmeyen hata")) });
    }

    pub fn open_transfer(&mut self) {
        self.send("/api/transfer/export", json!({}), |s, v| {
            if v["ok"] != true { s.log = format!("> Aktarım kodu oluşturulamadı: {}", v["error"].as_str().unwrap_or("")); return }
            let get = |k: &str| v[k].as_str().unwrap_or("").to_owned();
            s.transfer = Transfer { code: get("code"), pin: get("pin"), qr_data_url: get("qr"), expires: v["expires"].as_u64().unwrap_or(0), copied: false };
            s.dialog = Dialog::Transfer;
        });
    }

    pub fn close_dialog(&mut self) { self.dialog = Dialog::None; self.transfer = Transfer::default(); }

    pub fn open_github(&mut self) {
        if self.window == Window::Phone { return self.ask_host("url", "https://github.com/tkodcumpeg4", |_, _| {}) }
        self.send("/api/open", json!({"url": "https://github.com/tkodcumpeg4"}), |_, _| {});
    }

    /// The flyout's "open the full panel": the Go side owns the windows.
    pub fn open_panel(&mut self) { self.send("/api/window/panel", json!({}), |_, _| {}); }

    pub fn password_text(&self) -> String { self.pass.expose_secret(str::to_owned) }
    pub fn relay_token_text(&self) -> String { self.relay_token.expose_secret(str::to_owned) }
}
