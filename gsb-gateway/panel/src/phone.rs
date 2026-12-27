//! The Android app: home, settings, the apps outside the tunnel and the
//! import from the desktop. Android's own parts (VPN consent, app list,
//! camera, links) stay in Kotlin behind `Host` (mobile/src/lib.rs,
//! PanelHost.kt); everything else is the Go control plane's API, as on the
//! desktop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::tok::{TextStyle, motion};
use rune::{App, AppSpec, Cx, El, Icon, ScrollSpec, SecretInput, TextEdit, Tx, col, el, icon, row, text, text_input};
use rune::{BackGestureEvent, InputMode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Api, Status, Tun};
use crate::state::{Dialog, S, Tab, Window};
use crate::theme::{self, Kind, Tone, badge, button};
use crate::{mini, overlays, space, tabs};

/// Runs a command in the Kotlin host and returns its answer. It may block (the
/// QR scanner does), so it is only called off the UI thread.
pub type Host = Arc<dyn Fn(&str, &str) -> String + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Page { #[default] Home, Settings, Apps, Import }

/// An installed app and whether it stays outside the VPN.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AppEntry { pub pkg: String, pub label: String, pub excluded: bool }

/// `PanelHost.status` in Kotlin.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct VpnStatus { running: bool, starting: bool, udp: bool, error: String, tx: u64, rx: u64, excluded: usize, private_dns_strict: bool }

pub struct Phone {
    pub host: Option<Host>,
    pub page: Page,
    /// The start-up notice was accepted; the control plane starts only then.
    pub accepted: Arc<AtomicBool>,
    /// The notice described the usage count and was accepted before the
    /// control plane could be told.
    pub count_accepted: bool,
    pub boot_failed: bool,
    pub excluded: usize,
    pub private_dns_strict: bool,
    /// `None` until the list has loaded.
    pub apps: Option<Vec<AppEntry>>,
    pub app_filter: TextEdit,
    pub scanning: bool,
    pub code: SecretInput,
    pub pin: TextEdit,
    pub import: Option<(Tone, String)>,
}

impl Default for Phone {
    fn default() -> Self {
        Phone {
            host: None, page: Page::Home, accepted: Arc::default(), count_accepted: false, boot_failed: false,
            excluded: 0, private_dns_strict: false, apps: None, app_filter: TextEdit::new(""),
            scanning: false, code: SecretInput::empty(), pin: TextEdit::new(""), import: None,
        }
    }
}

/// The control plane's status with the app's VPN folded in as its TUN; the Go
/// process on Android does not own the tunnel (control/tun_android.go).
pub fn status(api: Api, host: Option<&Host>) -> Result<(Status, Option<(usize, bool)>), String> {
    let mut st = api.status()?;
    let Some(host) = host else { return Ok((st, None)) };
    let v: VpnStatus = serde_json::from_str(&host("status", "")).unwrap_or_default();
    st.tun = Tun { running: v.running, starting: v.starting, udp: v.udp, tx_bytes: v.tx, rx_bytes: v.rx, last_error: v.error };
    st.is_admin = true;
    Ok((st, Some((v.excluded, v.private_dns_strict))))
}

impl S {
    /// Runs a host command on its own thread and hands the answer to `done`.
    pub fn ask_host(&self, cmd: &'static str, arg: &str, done: impl FnOnce(&mut S, String) + Send + 'static) {
        let (Some(host), Some(h)) = (self.phone.host.clone(), self.handle.clone()) else { return };
        let arg = arg.to_owned();
        std::thread::spawn(move || {
            let answer = host(cmd, &arg);
            h.update(move |s, _| done(s, answer));
        });
    }

    pub fn toggle_vpn(&mut self) {
        if self.busy.is_some() || self.phone.host.is_none() || self.handle.is_none() { return }
        self.busy = Some("/api/tun/toggle");
        let on = self.status.tun.running;
        self.status.tun.last_error.clear();
        self.ask_host("vpn", if on { "0" } else { "1" }, |s, _| { s.busy = None; s.refresh(); });
    }

    /// Runs after every status: tells the control plane about an acceptance it
    /// missed, or shows the notice to someone who accepted it before it
    /// described the usage count.
    pub fn phone_landed(&mut self) {
        if self.window != Window::Phone { return }
        self.phone.boot_failed = false;
        let count = &self.status.usage_count;
        if !count.available || count.accepted { self.phone.count_accepted = false; return }
        if !self.phone.count_accepted {
            if self.phone.host.is_some() && self.phone.page == Page::Home { self.dialog = Dialog::Intro }
        } else if self.busy.is_none() {
            self.phone.count_accepted = false;
            self.send("/api/usage/accept", json!({}), |_, _| {});
        }
    }

    pub fn accept_phone_notice(&mut self) {
        // Offline the notice always describes the count (overlays.rs).
        self.phone.count_accepted = !self.online || self.status.usage_count.available;
        self.phone.accepted.store(true, Ordering::Relaxed);
        self.ask_host("accept_notice", "", |_, _| {});
        if self.online { self.phone_landed() }
    }

    pub fn open_page(&mut self, page: Page) {
        self.phone.page = page;
        self.phone.import = None;
        if page == Page::Apps {
            self.ask_host("apps", "", |s, v| s.phone.apps = Some(serde_json::from_str(&v).unwrap_or_default()));
        }
    }

    /// Back to the home page; what was typed for an import does not stay.
    pub fn go_home(&mut self) {
        self.phone.page = Page::Home;
        self.phone.code = SecretInput::empty();
        self.phone.pin = TextEdit::new("");
        self.phone.app_filter = TextEdit::new("");
        self.phone.import = None;
        self.refresh();
    }

    fn toggle_app(&mut self, pkg: &str) {
        let Some(app) = self.phone.apps.iter_mut().flatten().find(|a| a.pkg == pkg) else { return };
        app.excluded = !app.excluded;
        let arg = json!({"pkg": pkg, "excluded": app.excluded}).to_string();
        self.ask_host("exclude", &arg, |s, _| s.refresh());
    }

    fn scan_code(&mut self) {
        if self.phone.scanning { return }
        self.phone.scanning = true;
        self.phone.import = None;
        self.ask_host("scan", "", |s, code| {
            s.phone.scanning = false;
            if s.phone.page != Page::Import || code.is_empty() { return }
            if let Some(why) = code.strip_prefix('!') { s.phone.import = Some((Tone::Err, why.into())); return }
            s.phone.code = SecretInput::new(code);
            s.phone.import = Some((Tone::Ok, "QR okundu. Şimdi PIN'i gir.".into()));
        });
    }

    fn import(&mut self) {
        let code = self.phone.code.expose_secret(|c| c.trim().to_owned());
        let pin = self.phone.pin.text.trim().to_owned();
        if code.is_empty() || pin.is_empty() {
            self.phone.import = Some((Tone::Warn, if code.is_empty() { "Önce QR kodu okut ya da kodu yapıştır." } else { "Bilgisayarda görünen PIN'i gir." }.into()));
            return;
        }
        if self.busy.is_some() { return }
        self.phone.import = Some((Tone::Info, "Çözülüyor…".into()));
        self.send("/api/transfer/import", json!({"code": code, "pin": pin}), |s, v| s.imported(&v));
    }

    fn imported(&mut self, v: &Value) {
        if v["ok"] != true {
            self.phone.import = Some((Tone::Err, v["error"].as_str().unwrap_or("Aktarılamadı").into()));
            return;
        }
        let relay = if v["relay"] == true { " + UDP rölesi" } else { "" };
        self.phone.import = Some((Tone::Ok, format!("Aktarıldı: {} ({}){relay}. Artık bağlanabilirsin.", v["uni"].as_str().unwrap_or("proxy"), v["proxy"].as_str().unwrap_or("?"))));
        self.phone.code = SecretInput::empty();
        self.phone.pin = TextEdit::new("");
    }
}

/// Starts the app (Android only gets here, through mobile/src/lib.rs).
pub fn start(host: Host) {
    let app = App::new(AppSpec::new("GSB Gateway", super::PHONE, || unreachable!(), super::view));
    let handle = app.handle();
    let accepted = host("notice", "") == "1";
    let api = Api(([127, 0, 0, 1], 8765).into());
    let flag = Arc::new(AtomicBool::new(accepted));
    let (h, k, f) = (handle.clone(), host.clone(), flag.clone());
    let app = app.init(move || {
        let mut s = S::new(Window::Phone, Some(api));
        s.handle = Some(h);
        s.phone.host = Some(k);
        s.phone.accepted = f;
        s.dialog = if accepted { Dialog::None } else { Dialog::Intro };
        s
    });
    app.on_ready(move |_| {
        let (handle, host, accepted) = (handle.clone(), host.clone(), flag.clone());
        std::thread::spawn(move || loop {
            // Nothing runs before the notice is accepted, and nobody looks at
            // the numbers while the app is in the background.
            if !accepted.load(Ordering::Relaxed) || host("visible", "") != "1" {
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }
            let mut r = status(api, Some(&host));
            // First start, or the process died: this waits until it answers.
            if r.is_err() && host("boot", "") == "1" { r = status(api, Some(&host)); }
            h_land(&handle, r);
            std::thread::sleep(Duration::from_secs(2));
        });
    }).run();
}

fn h_land(handle: &rune::AppHandle<S>, r: Result<(Status, Option<(usize, bool)>), String>) {
    handle.update(move |s, _| s.land_phone(r));
}

impl S {
    pub fn land_phone(&mut self, r: Result<(Status, Option<(usize, bool)>), String>) {
        match r {
            Ok((st, phone)) => {
                if let Some((excluded, strict)) = phone { self.phone.excluded = excluded; self.phone.private_dns_strict = strict; }
                self.land(st);
            }
            Err(_) => { self.online = false; self.phone.boot_failed = self.phone.accepted.load(Ordering::Relaxed); }
        }
    }
}

/// Fills a page with example data, for `--scene` renders and tests.
pub fn scene(s: &mut S, page: Page) {
    s.window = Window::Phone;
    s.demo();
    s.phone.page = page;
    s.phone.excluded = 2;
    s.phone.apps = Some([("Banka", "com.example.banka", true), ("Harita", "com.example.harita", false), ("Çok Uzun İsimli Bir Mobil Bankacılık Uygulaması", "com.example.cok.uzun.paket.adi.uygulama", true), ("Mesajlar", "com.example.mesaj", false)]
        .map(|(label, pkg, excluded)| AppEntry { pkg: pkg.into(), label: label.into(), excluded }).into());
}

macro_rules! line_icon {
    ($id:ident, $name:literal, $body:literal) => {
        static $id: Icon = Icon { name: $name, view: 24.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>") };
    };
}
line_icon!(BACK, "gsb-back", r#"<path d="M15 18l-6-6 6-6"/>"#);
line_icon!(NEXT, "gsb-next", r#"<path d="M9 18l6-6-6-6"/>"#);
line_icon!(QR, "gsb-qr", r#"<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><path d="M14 14h3v3M21 14v.01M14 21h.01M18 21h3v-3"/>"#);
line_icon!(APPS, "gsb-apps", r#"<rect x="3" y="3" width="7" height="7" rx="2"/><rect x="14" y="3" width="7" height="7" rx="2"/><rect x="3" y="14" width="7" height="7" rx="2"/><circle cx="17.5" cy="17.5" r="3.5"/>"#);
line_icon!(TUNE, "gsb-tune", r#"<path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/>"#);

const TITLE: TextStyle = TextStyle::new(18.0, 700.0);
const ROW: TextStyle = TextStyle::new(14.0, 600.0);
const HINT: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);
const FIELD: TextStyle = TextStyle::new(15.0, 400.0).lh(20.0);
/// Android's smallest comfortable touch target.
const TOUCH: f32 = 48.0;
/// Tablets and landscape: the column stays readable.
const MAX_W: f32 = 560.0;

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    let [top, right, bottom, left] = cx.safe_area();
    let bottom = bottom.max(cx.keyboard_inset());
    let page = match s.phone.page {
        Page::Home => home(s, cx),
        Page::Settings => settings(s),
        Page::Apps => apps(s),
        Page::Import => import(s),
    };
    let body = el().w_full().h_full().pt(top + 6.0).pr(right).pb(bottom + 8.0).pl(left)
        .child(row().w_full().h_full().justify_center()
            .child(page.key("page").w_full().max_w(MAX_W).h_full().min_h(0.0).px(16.0).gap(12.0)));
    let root = el().key("phone").w_full().h_full()
        .child(space::sky(cx.window_size(), Some(cx.env().scale)))
        .child(body)
        .children(overlays::dialog(s, cx));
    if s.phone.page == Page::Home || s.dialog != Dialog::None { return root }
    // Android 13+ only reports Back to those who ask for it; older versions
    // send Escape.
    root.on_escape(|s: &mut S, _: &mut Tx| s.go_home())
        .on_back_gesture(|s: &mut S, ev, _| { if matches!(ev, BackGestureEvent::Committed) { s.go_home() } true })
}

// ---- home ----

fn home(s: &S, cx: &mut Cx<S>) -> El {
    let tun = &s.status.tun;
    let (tone, state) = match () {
        _ if !s.online && s.phone.boot_failed => (Tone::Err, "Başlatılamadı"),
        _ if !s.online => (Tone::Info, "Başlatılıyor"),
        _ if tun.starting => (Tone::Info, "Bağlanıyor"),
        _ if tun.running => (Tone::Ok, "Bağlı"),
        _ => (Tone::Warn, "Kapalı"),
    };
    let head = row().w_full().h(TOUCH).items_center().gap(10.0)
        .child(overlays::logo(32.0))
        .child(text("GSB Gateway").font(TITLE).color(theme::fg()).role("heading"))
        .child(el().grow(1.0))
        .child(badge(tone, state).key("state"));
    let sub = match () {
        _ if !tun.running => "Telefonun bütün trafiği",
        _ if tun.udp => "TCP + UDP tünelde",
        _ => "TCP + DNS tünelde",
    };
    let (w, h) = cx.window_size();
    let d = (w * 0.62).min(h * 0.32).clamp(170.0, 270.0);
    let power = col().w_full().items_center().gap(4.0)
        .child(space::planet(s, cx, d))
        .child(text(sub).font(HINT).color(theme::muted()));
    let proxy = mini::proxy_card(s).key("open-proxy").role("button").label("Proxy ayarları").focusable(true)
        .press_scale(0.98).motion(motion::SNAPPY).on_press(|s: &mut S| s.open_page(Page::Settings));
    let links = col().w_full().radius(14.0).fill(theme::hull()).border(1.0, theme::line())
        .child(link("open-import", &QR, "Bilgisayardan aktar", "Masaüstündeki \"Telefona Aktar\" QR kodunu okut", None, true, Page::Import))
        .child(link("open-apps", &APPS, "Tünel dışı uygulamalar", "Seçilenler VPN'e girmez (ör. bankacılık)", Some(s.phone.excluded), true, Page::Apps))
        .child(link("open-settings", &TUNE, "Ayrıntılı ayarlar", "Proxy, ağ, röle ve bağlantı testleri", None, false, Page::Settings));
    col().child(head)
        .child(col().key("home").w_full().grow(1.0).min_h(0.0).gap(12.0).scroll(ScrollSpec { stick_bottom: false })
            .child(power).children(message(s)).child(proxy).child(mini::rate_card(s)).child(links))
}

/// What needs attention, if anything does.
fn message(s: &S) -> Option<El> {
    let line: (Tone, &str) = if !s.online {
        if !s.phone.boot_failed { return None }
        (Tone::Err, "Köprü başlatılamadı; yeniden deneniyor. Düzelmezse uygulamayı kapatıp yeniden aç.")
    } else if !s.status.tun.last_error.is_empty() && !s.status.tun.running { (Tone::Err, &s.status.tun.last_error) }
    else if s.phone.private_dns_strict {
        (Tone::Warn, "Özel DNS (DoT) açık: proxy 853'e izin vermediği için DNS çalışmaz. Ayarlar > Ağ > Özel DNS'i \"Otomatik\" yap.")
    } else if s.status.config.active_proxy_host.is_empty() { (Tone::Info, "Bağlanmadan önce bilgisayardan aktar ya da ayarlardan bir proxy seç.") }
    else { return None };
    Some(notice(line.0, line.1).key("message"))
}

fn notice(tone: Tone, line: &str) -> El {
    let c = tone.color();
    el().w_full().px(12.0).py(10.0).radius(12.0).fill(c.alpha(0.10)).border(1.0, c.alpha(0.3))
        .child(text(line.to_owned()).font(TextStyle::new(12.5, 400.0).lh(18.0)).color(theme::fg()).w_full().wrap()
            .live_region(rune::LiveRegion::Polite))
}

fn link(key: &str, i: &'static Icon, title: &str, about: &str, count: Option<usize>, edge: bool, page: Page) -> El {
    row().key(key).role("button").label(title).focusable(true).w_full().min_h(60.0).items_center().gap(12.0).px(12.0).py(9.0)
        .border_sides([0.0, 0.0, if edge { 1.0 } else { 0.0 }, 0.0], theme::line()).on_press(move |s: &mut S| s.open_page(page))
        .child(el().size(34.0, 34.0).center().radius(10.0).fill(theme::ion().alpha(0.14)).child(icon(i, 18.0).color(theme::ion()).a11y_hidden()))
        .child(col().grow(1.0).min_w(0.0).gap(1.0)
            .child(text(title).font(ROW).color(theme::fg()).truncate())
            .child(text(about).font(HINT).color(theme::muted()).w_full().wrap()))
        .children(count.map(|n| text(n.to_string()).font(ROW).color(theme::fg2())))
        .child(icon(&NEXT, 18.0).color(theme::muted()).a11y_hidden())
}

/// A page's title row with the way back.
fn top_bar(title: &str) -> El {
    row().w_full().h(TOUCH).items_center().gap(4.0)
        .child(el().key("back").role("button").label("Geri").focusable(true).size(TOUCH, TOUCH).center().radius(14.0).ml(-12.0)
            .on_press(|s: &mut S| s.go_home()).child(icon(&BACK, 24.0).color(theme::fg())))
        .child(text(title).font(TITLE).color(theme::fg()).role("heading").truncate())
}

// ---- settings ----

fn settings(s: &S) -> El {
    let free = tabs::ready(s);
    let last = s.log.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n");
    let tests = theme::card().key("tests").w_full()
        .child(row().w_full().gap(10.0)
            .child(button("act-speed", "Hız Testi", Kind::Primary, free, S::test_speed).h(44.0).grow(1.0))
            .child(button("act-8888", "8.8.8.8 Testi", Kind::Plain, free, S::test_8888).h(44.0).grow(1.0)))
        .child(text(last).key("log-text").font(TextStyle::new(12.0, 400.0).mono().lh(18.0)).color(theme::fg2()).wrap_anywhere().w_full()
            .selectable(true).live_region(rune::LiveRegion::Polite))
        .child(button("act-github", "GitHub: tkodcumpeg4", Kind::Plain, true, S::open_github).h(44.0).w_full());
    let page = col().child(top_bar("Ayarlar")).child(tabs::phone(s, tests));
    // The list tab has no log of its own.
    if s.tab != Tab::List || !s.log.starts_with('>') { return page }
    page.child(text(s.log.lines().next().unwrap_or("").trim_start_matches("> ").to_owned()).key("list-log").font(HINT).color(theme::muted()).truncate())
}

// ---- apps ----

fn apps(s: &S) -> El {
    let page = col().child(top_bar("Tünel dışı uygulamalar"))
        .child(text("İşaretlediklerin VPN'e girmez, doğrudan Wi-Fi'den çıkar.").font(HINT).color(theme::muted()).w_full().wrap());
    let Some(all) = &s.phone.apps else {
        return page.child(el().w_full().grow(1.0).center().child(text("Uygulamalar okunuyor…").font(ROW).color(theme::muted())));
    };
    let q = tabs::fold(s.phone.app_filter.text.trim());
    let shown: Vec<AppEntry> = all.iter().filter(|a| tabs::fold(&a.label).contains(&q) || a.pkg.contains(&q)).cloned().collect();
    let n = shown.len();
    let page = page.child(field(text_input(&s.phone.app_filter, FIELD), "app-filter", "Uygulama ara").input_mode(InputMode::Search)
        .on_edit(|s: &mut S| &mut s.phone.app_filter));
    if n == 0 { return page.child(el().w_full().grow(1.0).center().child(text("Eşleşen uygulama yok.").font(ROW).color(theme::muted()))) }
    let shown = std::rc::Rc::new(shown);
    let keys = shown.clone();
    page.child(col().key("apps").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(18.0)
        .child(col().key("app-list").w_full().virtual_rows(n, 60.0,
            move |_: &S, i| format!("app-{}", keys[i].pkg).into(),
            move |_: &S, i| app_row(&shown[i]))))
}

fn app_row(a: &AppEntry) -> El {
    let pkg = a.pkg.clone();
    // The whole row is the switch.
    let knob = el().size(18.0, 18.0).radius(9.0).fill(theme::fg()).absolute(if a.excluded { 20.0 } else { 2.0 }, 2.0);
    row().key(format!("app-{}", a.pkg)).role("switch").label(a.label.clone()).checked(a.excluded).focusable(true)
        .w_full().h(60.0).items_center().gap(12.0).px(4.0).border_sides([0.0, 0.0, 1.0, 0.0], theme::line())
        .on_press(move |s: &mut S| s.toggle_app(&pkg))
        .child(col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text(a.label.clone()).font(ROW).color(theme::fg()).truncate())
            .child(text(a.pkg.clone()).font(TextStyle::new(11.0, 400.0).mono()).color(theme::muted()).truncate()))
        .child(el().size(40.0, 22.0).radius(11.0).fill(if a.excluded { theme::ion_deep() } else { theme::fg().alpha(0.14) }).child(knob))
}

// ---- import ----

fn field(e: El, key: &str, label: &str) -> El {
    e.key(key).label(label).single_line().placeholder(label, theme::muted().alpha(0.75)).color(theme::fg()).w_full()
        .h(TOUCH).px(14.0).py(14.0).radius(12.0).fill(theme::void().alpha(0.6)).border(1.0, theme::line())
        .caret(theme::ion(), theme::ion_deep().alpha(0.5)).focus_within_ring(1.5, 0.0, theme::ion())
}

fn import(s: &S) -> El {
    let p = &s.phone;
    let go = |s: &mut S, _: &mut Tx| s.import();
    let busy = s.busy.is_some();
    let step = |n: &str, line: &str| text(format!("{n}. {line}")).font(TextStyle::new(13.5, 400.0).lh(20.0)).color(theme::fg2()).w_full().wrap();
    col().child(top_bar("Bilgisayardan aktar"))
        .child(col().key("import").w_full().grow(1.0).min_h(0.0).gap(14.0).scroll(ScrollSpec { stick_bottom: false })
            .child(theme::card().w_full()
                .child(step("1", "Bilgisayardaki panelde \"Telefona Aktar\"a tıkla."))
                .child(step("2", "Çıkan QR kodu okut."))
                .child(button("scan", if p.scanning { "Kamera açık…" } else { "QR kodu okut" }, Kind::Primary, !p.scanning, S::scan_code).h(TOUCH).w_full())
                .child(text("Kamera çalışmazsa bilgisayardaki \"Kodu kopyala\" ile aldığın kodu yapıştır:").font(HINT).color(theme::muted()).w_full().wrap())
                .child(field(rune::secret_input(&p.code, FIELD.mono()), "code", "GSB1.…").label("Aktarım kodu")
                    .on_secret_edit(|s: &mut S| &mut s.phone.code)))
            .child(theme::card().w_full()
                .child(step("3", "Bilgisayarda görünen 6 haneli PIN'i gir."))
                .child(field(text_input(&p.pin, TextStyle::new(20.0, 600.0).mono().tracking(6.0).lh(22.0)), "pin", "••••••").label("PIN")
                    .input_mode(InputMode::Numeric).max_len(6).py(13.0)
                    .on_edit(|s: &mut S| &mut s.phone.pin).on_submit(go))
                .child(button("import-go", "Ayarları aktar", Kind::Primary, s.online && !busy, S::import).h(TOUCH).w_full()))
            .children(p.import.as_ref().map(|(tone, line)| notice(*tone, line).key("import-result"))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use std::sync::Mutex;

    type Calls = Arc<Mutex<Vec<(String, String)>>>;

    /// A phone with a recording host. Nothing answers on its API port.
    fn phone(setup: impl FnOnce(&mut S)) -> (Runtime<S>, Calls) {
        let calls = Calls::default();
        let log = calls.clone();
        let app = App::new(AppSpec::new("t", (360.0, 780.0), || unreachable!(), crate::view));
        let mut s = S::new(Window::Phone, None);
        scene(&mut s, Page::Home);
        s.handle = Some(app.handle());
        s.phone.host = Some(Arc::new(move |c, a| { log.lock().unwrap().push((c.into(), a.into())); String::new() }));
        setup(&mut s);
        let mut rt = Runtime::new(s, crate::view, (360.0, 780.0), Env::new(true, 2.0));
        settle(&mut rt);
        (rt, calls)
    }

    fn settle(rt: &mut Runtime<S>) { for _ in 0..50 { rt.frame(1.0 / 60.0); } }

    fn wait(calls: &Calls) -> Vec<(String, String)> {
        for _ in 0..200 {
            if !calls.lock().unwrap().is_empty() { break }
            std::thread::sleep(Duration::from_millis(10));
        }
        calls.lock().unwrap().clone()
    }

    fn escape(rt: &mut Runtime<S>) {
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        settle(rt);
    }

    #[test]
    fn the_planet_switches_the_vpn_through_the_host() {
        for (running, want) in [(true, "0"), (false, "1")] {
            let (mut rt, calls) = phone(|s| { s.status.tun.running = running; s.status.is_admin = false });
            rt.click("tun");
            assert_eq!(rt.state.busy, Some("/api/tun/toggle"));
            assert!(rt.state.dialog == Dialog::None, "no administrator question on a phone");
            assert_eq!(wait(&calls), [("vpn".to_owned(), want.to_owned())]);
        }
    }

    #[test]
    fn back_leaves_a_page_and_forgets_the_import() {
        for (key, page) in [("open-settings", Page::Settings), ("open-apps", Page::Apps), ("open-import", Page::Import)] {
            let (mut rt, _) = phone(|_| {});
            let (x, y) = rt.find(key).unwrap();
            for _ in 0..40 { rt.wheel(x.min(300.0), y.min(700.0), -60.0); rt.frame(1.0 / 60.0); }
            settle(&mut rt);
            rt.click(key);
            settle(&mut rt);
            assert!(rt.state.phone.page == page);
            rt.update(|s, _| s.phone.pin = TextEdit::new("482915"));
            escape(&mut rt);
            assert!(rt.state.phone.page == Page::Home && rt.state.phone.pin.text.is_empty());
            assert!(!rt.back_gesture(BackGestureEvent::Committed), "home leaves Back to Android");
        }
    }

    #[test]
    fn an_app_row_flips_only_that_app() {
        let (mut rt, calls) = phone(|s| s.phone.page = Page::Apps);
        rt.click("app-com.example.harita");
        settle(&mut rt);
        let on: Vec<_> = rt.state.phone.apps.iter().flatten().filter(|a| a.excluded).map(|a| a.pkg.as_str()).collect();
        assert_eq!(on, ["com.example.banka", "com.example.harita", "com.example.cok.uzun.paket.adi.uygulama"]);
        let (cmd, arg) = wait(&calls)[0].clone();
        assert_eq!((cmd.as_str(), serde_json::from_str::<Value>(&arg).unwrap()), ("exclude", json!({"pkg": "com.example.harita", "excluded": true})));
    }

    #[test]
    fn accepting_the_notice_starts_the_bridge_and_keeps_the_count_for_later() {
        let (mut rt, calls) = phone(|s| { s.online = false; s.dialog = Dialog::Intro });
        assert!(rt.accessibility_json().to_string().contains("Anonim kullanım sayımı"));
        assert!(!rt.state.phone.accepted.load(Ordering::Relaxed));
        rt.click("intro-ok");
        settle(&mut rt);
        assert!(rt.state.dialog == Dialog::None && rt.state.phone.accepted.load(Ordering::Relaxed) && rt.state.phone.count_accepted);
        assert_eq!(wait(&calls), [("accept_notice".to_owned(), String::new())]);
        // The control plane answers: now it is told, and nobody is asked again.
        rt.update(|s, _| { s.api = Some(Api("127.0.0.1:9".parse().unwrap())); let st = s.status.clone(); s.land(st) });
        assert_eq!(rt.state.busy, Some("/api/usage/accept"));
        assert!(rt.state.dialog == Dialog::None && !rt.state.phone.count_accepted);
    }

    #[test]
    fn someone_who_never_saw_the_count_is_shown_the_notice() {
        let (mut rt, _) = phone(|_| {});
        for (available, accepted, shown) in [(false, false, false), (true, true, false), (true, false, true)] {
            rt.update(move |s, _| {
                s.dialog = Dialog::None;
                let mut st = s.status.clone();
                st.usage_count = crate::api::UsageCount { available, accepted };
                s.land(st);
            });
            assert_eq!(rt.state.dialog == Dialog::Intro, shown);
        }
    }

    #[test]
    fn the_import_needs_a_code_and_a_pin_and_clears_them_after() {
        let (mut rt, _) = phone(|s| s.phone.page = Page::Import);
        rt.click("import-go");
        assert!(rt.state.phone.import.as_ref().unwrap().1.contains("QR"));
        rt.update(|s, _| s.phone.code = SecretInput::new("GSB1.gizli"));
        settle(&mut rt);
        assert!(!rt.accessibility_json().to_string().contains("gizli"));
        rt.click("import-go");
        assert!(rt.state.phone.import.as_ref().unwrap().1.contains("PIN"));
        rt.update(|s, _| { s.phone.pin = TextEdit::new("482915"); s.imported(&json!({"ok": false, "error": "PIN yanlış"})) });
        assert!(rt.state.phone.import == Some((Tone::Err, "PIN yanlış".into())) && !rt.state.phone.pin.text.is_empty());
        rt.update(|s, _| s.imported(&json!({"ok": true, "uni": "Örnek", "proxy": "192.0.2.1:8080", "relay": true})));
        assert_eq!(rt.state.phone.import.as_ref().unwrap().1, "Aktarıldı: Örnek (192.0.2.1:8080) + UDP rölesi. Artık bağlanabilirsin.");
        assert!(rt.state.phone.pin.text.is_empty() && rt.state.phone.code.expose_secret(str::is_empty));
    }

    #[test]
    fn a_silent_bridge_is_reported_and_blocks_the_switch() {
        let (mut rt, calls) = phone(|_| {});
        rt.update(|s, _| { s.phone.accepted.store(true, Ordering::Relaxed); s.land_phone(Err("x".into())) });
        settle(&mut rt);
        assert!(rt.accessibility_json().to_string().contains("Köprü başlatılamadı"));
        rt.click("tun");
        assert!(rt.state.busy.is_none() && calls.lock().unwrap().is_empty());
    }
}
