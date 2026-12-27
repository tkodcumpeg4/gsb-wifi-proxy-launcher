//! Right column: the four status cards, the tab bar and its panes.

use std::collections::HashMap;
use std::rc::Rc;

use rune::tok::{TextStyle, motion};
use rune::{Cx, El, Icon, ScrollSpec, Span, col, el, icon, rich, row, secret_input, text, text_input};

use crate::api::Proxy;
use crate::state::{S, Tab, Window};
use crate::theme::*;

macro_rules! line_icon {
    ($id:ident, $name:literal, $paths:literal) => {
        static $id: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $paths,
                "</g>"
            ),
        };
    };
}
line_icon!(WIFI, "gsb-wifi", r#"<path d="M12 20h.01"/><path d="M2 8.82a15 15 0 0 1 20 0"/><path d="M5 12.859a10 10 0 0 1 14 0"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/>"#);
line_icon!(SERVER, "gsb-server", r#"<rect width="20" height="8" x="2" y="2" rx="2"/><rect width="20" height="8" x="2" y="14" rx="2"/><path d="M6 6h.01"/><path d="M6 18h.01"/>"#);
line_icon!(SHIELD, "gsb-shield", r#"<path d="M12 3l8 3v6c0 4.5-3.4 8-8 9c-4.6-1-8-4.5-8-9V6z"/><path d="m9 12 2 2 4-4"/>"#);
line_icon!(GLOBE, "gsb-globe", r#"<circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>"#);
line_icon!(LOCK, "gsb-lock", r#"<rect width="18" height="11" x="3" y="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#);
line_icon!(NODES, "gsb-nodes", r#"<rect x="16" y="16" width="6" height="6" rx="1"/><rect x="2" y="16" width="6" height="6" rx="1"/><rect x="9" y="2" width="6" height="6" rx="1"/><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3"/><path d="M12 12V8"/>"#);
line_icon!(ALERT, "gsb-alert", r#"<path d="M12 2 4 5v6c0 5 3.5 8 8 11 4.5-3 8-6 8-11V5z"/><path d="M12 8v4"/><path d="M12 16h.01"/>"#);
line_icon!(KEY, "gsb-key", r#"<circle cx="7.5" cy="15.5" r="5.5"/><path d="m21 2-9.6 9.6"/><path d="m15.5 7.5 3 3L22 7l-3-3"/>"#);

const VALUE: TextStyle = TextStyle::new(14.0, 600.0);
const FIELD: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0);
const FINE: TextStyle = TextStyle::new(11.5, 400.0).lh(17.0);
const ROW_H: f32 = 52.0;
const PHONE_ROW_H: f32 = 66.0;

/// What the window leaves for this column: the sidebar takes 300 plus the gaps.
fn column_width(cx: &Cx<S>) -> f32 { cx.window_size().0 - 362.0 }

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    let wide = column_width(cx) >= 700.0;
    let pane = match s.tab {
        Tab::Login => login(s),
        Tab::Net => net(s),
        Tab::List => list(s, wide),
        Tab::Relay => relay(s),
    };
    // The column itself scrolls when the window is too short; the list pane
    // takes the free height and scrolls its own rows.
    col().key("main").grow(1.0).min_w(0.0).min_h(0.0).gap(14.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(20.0)
        .child(cards(s, wide))
        .child(tab_bar(s))
        .child(pane.role("tabpanel"))
        .child(disclaimer())
}

/// The same panes for the phone's settings page. The list takes the whole
/// height and scrolls its own rows; every other tab scrolls as one page.
pub fn phone(s: &S, extra: El) -> El {
    let page = col().key("main").w_full().grow(1.0).min_h(0.0).gap(12.0).child(tab_bar(s));
    if s.tab == Tab::List { return page.child(list(s, false).role("tabpanel")) }
    let pane = match s.tab { Tab::Net => net(s), Tab::Relay => relay(s), _ => login(s) };
    page.child(col().key("pane-scroll").w_full().grow(1.0).min_h(0.0).gap(12.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0)
        .child(pane.role("tabpanel")).child(extra).child(cards(s, false)).child(disclaimer()))
}

fn is_phone(s: &S) -> bool { s.window == Window::Phone }

/// Fields side by side; one under the other on a phone.
fn pair(s: &S) -> El { if is_phone(s) { col().w_full().gap(14.0) } else { row().w_full().gap(14.0) } }

/// A thumb needs more height than a mouse.
fn tall(s: &S, b: El) -> El { if is_phone(s) { b.h(44.0).grow(1.0) } else { b } }

/// Actions reach the control plane, one at a time.
pub fn ready(s: &S) -> bool { s.online && s.busy.is_none() }

fn or_dash(v: &str) -> String { if v.is_empty() { "—".into() } else { v.into() } }

fn endpoint(s: &S) -> String {
    let c = &s.status.config;
    match (s.online, c.active_proxy_host.is_empty()) {
        (false, _) => "—".into(),
        (_, true) => "Proxy seçilmedi".into(),
        _ => format!("{}:{}", c.active_proxy_host, c.active_proxy_port),
    }
}

// ---- status cards ----

#[derive(PartialEq)]
struct Card { value: String, meta: String, badge: String, tone: Tone }

fn card_data(s: &S) -> [Card; 4] {
    let card = |value: String, meta: String, tone, badge: String| Card { value, meta, badge, tone };
    if !s.online {
        return std::array::from_fn(|_| card("—".into(), "Veri bekleniyor".into(), Tone::Info, "Bilinmiyor".into()));
    }
    let (w, c, p, r) = (&s.status.wifi, &s.status.config, &s.status.stats.last_proxy_check, &s.status.stats.last_8888_check);
    let ms = |v: Option<i64>| v.map_or("-".into(), |v| v.to_string());
    let wifi = if w.connected { card(or_dash(&w.ip), format!("Ağ Geçidi: {}", or_dash(&w.gateway)), Tone::Ok, "Bağlı".into()) }
        else { card("Bağlı Değil".into(), "GSBWIFI ağına bağlanın".into(), Tone::Err, "Kopuk".into()) };
    let (tone, badge) = match p.status_code {
        200 => (Tone::Ok, "Aktif".into()),
        407 => (Tone::Warn, "407".into()),
        n if p.tcp_ok => (Tone::Warn, format!("Kod {n}")),
        _ => (Tone::Err, "Kapalı".into()),
    };
    let proxy = card(endpoint(s), or_dash(&c.active_proxy_uni), tone, badge);
    let (tone, badge) = if c.warp_shield_enabled { (Tone::Ok, "Aktif") } else { (Tone::Warn, "Kapalı") };
    let tunnel = card("WARP-Shield".into(), "Soket havuzu · DoH · maskeleme".into(), tone, badge.into());
    let direct = if r.direct_8888_ok { format!("Doğrudan: Açık ({} ms)", ms(r.direct_latency_ms)) } else { "Doğrudan: Engelli".into() };
    let reach = if r.proxy_8888_ok { card(format!("Erişim Var ({} ms)", ms(r.proxy_8888_latency_ms)), direct, Tone::Ok, "Açık".into()) }
        else {
            let detail = if r.proxy_8888_detail.is_empty() { "Bekleniyor".into() } else { r.proxy_8888_detail.clone() };
            card(detail, direct, Tone::Warn, if p.status_code == 407 { "407" } else { "Kapalı" }.into())
        };
    [wifi, proxy, tunnel, reach]
}

fn cards(s: &S, wide: bool) -> El {
    let heads = [("wifi", "Wi-Fi", &WIFI), ("proxy", "Proxy Sunucusu", &SERVER), ("tunnel", "Güvenli Tünel", &SHIELD), ("reach", "8.8.8.8 Erişimi", &GLOBE)];
    let mut els = heads.into_iter().zip(card_data(s)).map(|((key, label, ic), c)| {
        let card = status_card(key, label, ic, c, s.online, wide);
        if is_phone(s) { card.w_full() } else { card }
    });
    if is_phone(s) { return col().key("cards").w_full().gap(10.0).children(els) }
    if wide { return row().key("cards").w_full().gap(12.0).children(els) }
    let mut pair = || row().w_full().gap(12.0).children(els.by_ref().take(2).collect::<Vec<_>>());
    let (a, b) = (pair(), pair());
    col().key("cards").w_full().gap(12.0).child(a).child(b)
}

fn status_card(key: &str, label: &str, ic: &'static Icon, c: Card, online: bool, wide: bool) -> El {
    let tint = if online { c.tone.color() } else { muted() };
    let tile = el().size(32.0, 32.0).center().radius(9.0).fill(tint.alpha(0.12)).border(1.0, tint.alpha(0.28))
        .child(icon(ic, 17.0).color(tint).a11y_hidden());
    let state = if online { badge(c.tone, c.badge) } else {
        row().h(22.0).px(9.0).items_center().radius(11.0).fill(hull_hi()).border(1.0, line()).child(text(c.badge).font(LABEL).color(muted()))
    };
    let label = text(label).font(SMALL).color(muted()).truncate();
    let value = text(c.value.clone()).font(VALUE).color(if online { fg() } else { muted() }).help(c.value);
    // A long host keeps its port in sight.
    let value = if key == "proxy" { value.truncate_middle() } else { value.truncate() };
    let meta = text(c.meta.clone()).font(TextStyle::new(11.0, 400.0)).color(muted()).truncate().help(c.meta);
    let base = col().key(key).grow(1.0).min_w(0.0).radius(16.0).fill(hull()).border(1.0, tint.alpha(if online { 0.3 } else { 0.16 }));
    if wide {
        base.px(12.0).py(14.0).gap(10.0)
            .child(row().w_full().items_center().justify_between().child(tile).child(state))
            .child(col().w_full().gap(3.0).child(label).child(value).child(meta))
    } else {
        base.padding(10.0).child(row().w_full().items_center().gap(10.0).child(tile)
            .child(col().grow(1.0).min_w(0.0).gap(1.0)
                .child(row().w_full().items_center().justify_between().gap(6.0).child(label).child(state))
                .child(value).child(meta)))
    }
}

// ---- tab bar ----

fn tab_bar(s: &S) -> El {
    let phone = is_phone(s);
    let tab = |key: &'static str, long: &'static str, short: &'static str, t: Tab| {
        let label = if phone { short } else { long };
        let on = s.tab == t;
        el().key(key).role("tab").label(long).checked(on).focusable(true).focus_selected(on)
            .grow(1.0).min_w(0.0).h(if phone { 42.0 } else { 34.0 }).center().radius(9.0).motion(motion::SNAPPY)
            .fill(if on { ion_deep().alpha(0.55) } else { hull_hi().alpha(0.0) })
            .border(1.0, ion().alpha(if on { 0.6 } else { 0.0 }))
            .hover_brightness(1.15).focus_ring(2.0, 1.0, ion())
            .on_press(move |s: &mut S| s.tab = t)
            .child(text(label).font(TextStyle::new(13.0, 600.0)).color(if on { fg() } else { muted() }))
    };
    row().key("tabbar").role("tablist").label("Bölümler").focus_group().w_full().padding(4.0).gap(4.0)
        .radius(13.0).fill(hull()).border(1.0, line())
        .child(tab("tab-login", "Proxy Girişi", "Giriş", Tab::Login))
        .child(tab("tab-net", "Ağ Ayarları", "Ağ", Tab::Net))
        .child(tab("tab-list", "Proxy Listesi", "Liste", Tab::List))
        .child(tab("tab-relay", "UDP Rölesi", "Röle", Tab::Relay))
}

// ---- shared pane parts ----

fn pane(key: &str) -> El { card().key(key).w_full().padding(18.0).gap(16.0) }

fn heading(title: &str, badge: El) -> El {
    row().w_full().items_center().justify_between().gap(12.0)
        .child(text(title).font(H2).color(fg()).role("heading"))
        .child(badge)
}

/// The look of every input: `w` is fixed when given, otherwise it fills its row.
fn input(e: El, key: &str, label: &str, hint: &str) -> El {
    e.key(key).label(label).single_line().placeholder(hint, muted().alpha(0.75)).color(fg())
        .h(38.0).px(12.0).py(10.0).radius(10.0).fill(void().alpha(0.6)).border(1.0, line())
        .caret(ion(), ion_deep().alpha(0.5)).focus_within_ring(1.5, 0.0, ion())
}

fn field(label: &str, saved: bool, input: El) -> El {
    col().w_full().grow(1.0).min_w(0.0).gap(6.0)
        .child(row().w_full().justify_between().gap(8.0)
            .child(text(label).font(LABEL).color(fg2()).truncate())
            .children(saved.then(|| text("(Kayıtlı)").font(SMALL).color(aurora()))))
        .child(input.w_full())
}

// ---- login ----

fn login(s: &S) -> El {
    let submit = |s: &mut S, _: &mut rune::Tx| if ready(s) { s.select_proxy(None) };
    let tone = if s.online && !s.status.config.active_proxy_host.is_empty() { Tone::Ok } else { Tone::Info };
    pane("pane-login")
        .child(heading("Proxy Giriş Bilgileri", badge(tone, endpoint(s))))
        .child(pair(s)
            .child(field("Kullanıcı Adı", false, input(text_input(&s.user, FIELD.mono()), "user", "Kullanıcı Adı", "Kullanıcı adınız")
                .on_edit(|s: &mut S| &mut s.user).on_submit(submit)))
            .child(field("Parola", s.online && s.status.config.has_password, input(secret_input(&s.pass, FIELD), "pass", "Parola", "Parola")
                .on_secret_edit(|s: &mut S| &mut s.pass).on_submit(submit))))
        .child(row().w_full().child(tall(s, button("save-login", "Kaydet ve Bağlan", Kind::Primary, ready(s), |s| s.select_proxy(None)))))
}

// ---- network settings ----

fn net(s: &S) -> El {
    let c = &s.status.config;
    let (shield, tls, ip) = (c.warp_shield_enabled, c.tls_fragment_enabled, c.ip_connect_mode);
    let wifi_ip = if s.online && s.status.wifi.connected && !s.status.wifi.ip.is_empty() { s.status.wifi.ip.as_str() } else { "10.x.x.x" };
    let lock = format!("Trafiği doğrudan GSB Wi-Fi ({wifi_ip}) üzerinden çıkarır.");
    let wiresock = s.status.stats.wiresock_running;
    let ws = if s.online && wiresock { ("WireSock: Durdur", Kind::Danger) } else { ("WireSock: Başlat", Kind::Plain) };
    let pane = pane("pane-net").gap(0.0).py(8.0)
        .child(option(s, &SHIELD, "sw-shield", "WARP-Shield Soket Havuzu", "Ön-ısıtmalı TCP tünelleri ve Cloudflare 1.1.1.1 DoH katmanı.", shield, move |s| s.set_shield(!shield, tls, ip)))
        .child(option(s, &LOCK, "sw-tls", "TLS Maskeleme (Spoofing)", "ClientHello kaydını değiştirip DPI'ı atlatır, başlık sızıntılarını gizler.", tls, move |s| s.set_shield(shield, !tls, ip)))
        .child(option(s, &GLOBE, "sw-ip", "IP Bağlantı Modu", "CONNECT'te alan adı yerine IP gönderir; proxy loglarında site adını gizler.", ip, move |s| s.set_shield(shield, tls, !ip)));
    // The rest belongs to a computer: the app owns the phone's network.
    if is_phone(s) { return pane }
    pane
        .child(option(s, &NODES, "sw-bind", "Wi-Fi Adaptör Kilidi", &lock, c.bind_to_wifi, { let on = c.bind_to_wifi; move |s| s.set_bind_wifi(!on) }))
        .child(option(s, &ALERT, "sw-force", "Trafiği TUN'a Zorla", "Sanal adaptör açıkken Windows'un Wi-Fi'ye düşmesini engeller (Linux'ta gerekmez).", s.status.force_tun, { let on = s.status.force_tun; move |s| s.set_force_tun(!on) }))
        .child(row().w_full().flex_wrap().gap(10.0).pt(14.0).pb(8.0)
            .child(button("wifi-connect", "GSB Wi-Fi'ye Bağlan", Kind::Plain, ready(s), S::connect_wifi))
            .child(button("wiresock", ws.0, ws.1, ready(s), S::toggle_wiresock)))
}

fn option(s: &S, ic: &'static Icon, key: &str, title: &str, about: &str, on: bool, f: impl Fn(&mut S) + 'static) -> El {
    let on = s.online && on;
    // While a request runs a flip does nothing (`S::send`), so it only dims and
    // keeps the keyboard focus. Offline there is no state to show at all.
    let control = if s.online { switch(key, title, on, f).description(about).focus_ring(2.0, 2.0, ion()).opacity(if s.busy.is_some() { 0.6 } else { 1.0 }) }
        else { text("—").font(VALUE).color(muted()).label("Bilinmiyor") };
    let tint = if on { ion() } else { muted() };
    row().w_full().items_center().gap(14.0).py(11.0).border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(el().size(32.0, 32.0).center().radius(9.0).fill(tint.alpha(0.12)).child(icon(ic, 17.0).color(tint).a11y_hidden()))
        .child(col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text(title).font(H2).color(fg()).w_full().wrap())
            .child(text(about).font(NOTE).color(muted()).w_full().wrap()))
        .child(control)
}

// ---- proxy list ----

/// Lower case for searching. The four Turkish i's count as one letter, so
/// "istanbul", "ISTANBUL" and "İstanbul" all find each other.
pub fn fold(v: &str) -> String {
    v.chars().flat_map(|c| {
        let c = if matches!(c, 'İ' | 'I' | 'ı') { 'i' } else { c };
        c.to_lowercase()
    }).filter(|c| *c != '\u{307}').collect()
}

/// The rows to show: matching ones, active first, then reachable, then fastest.
fn visible(all: &[Proxy], filter: &str) -> Vec<Proxy> {
    let q = fold(filter.trim());
    let mut out: Vec<Proxy> = all.iter().filter(|p| [&p.uni, &p.host, &p.ip].iter().any(|v| fold(v).contains(&q))).cloned().collect();
    out.sort_by_key(|p| {
        let up = p.scan.as_ref().is_some_and(|c| c.tcp_ok);
        // 0 means "not measured", as in the old panel.
        let ms = p.scan.as_ref().and_then(|c| c.latency_ms).filter(|ms| *ms > 0).unwrap_or(i64::MAX);
        (!p.is_active, !up, ms)
    });
    out
}

/// One unique key per row, even if an address is listed twice.
fn row_keys(rows: &[Proxy]) -> Vec<String> {
    let mut seen = HashMap::new();
    rows.iter().map(|p| {
        let addr = format!("{}:{}", p.host, p.port);
        let n = seen.entry(addr.clone()).and_modify(|n| *n += 1).or_insert(0);
        if *n == 0 { addr } else { format!("{addr}#{n}") }
    }).collect()
}

fn scan_badge(p: &Proxy) -> (Tone, String) {
    match &p.scan {
        None => (Tone::Info, "Bekliyor".into()),
        Some(c) if c.status_code == 200 => (Tone::Ok, "Açık".into()),
        Some(c) if c.status_code == 407 => (Tone::Warn, "407".into()),
        Some(c) if c.tcp_ok => (Tone::Warn, c.status_code.to_string()),
        Some(_) => (Tone::Err, "Kapalı".into()),
    }
}

fn list(s: &S, wide: bool) -> El {
    let all = if s.online { s.status.proxies.as_slice() } else { &[] };
    let rows = visible(all, &s.filter.text);
    let count = if !s.online { "—".into() }
        else if s.status.stats.scan_in_progress { "Taranıyor…".into() }
        else if rows.len() == all.len() { format!("{} kayıt", all.len()) }
        else { format!("{} / {} kayıt", rows.len(), all.len()) };
    let add = |s: &mut S, _: &mut rune::Tx| if ready(s) { s.add_proxy() };
    let phone = is_phone(s);
    let new_w = if wide { 160.0 } else { 118.0 };
    let filter = input(text_input(&s.filter, FIELD), "filter", "Kurum veya IP ara", "Kurum veya IP ara…").grow(1.0).min_w(0.0)
        .on_edit(|s: &mut S| &mut s.filter);
    let sized = |e: El, w: f32| if phone { e.grow(1.0).min_w(0.0) } else { e.w(w) };
    let new_uni = sized(input(text_input(&s.new_uni, FIELD), "new-uni", "Yeni kayıt: Kurum Adı", "Kurum Adı"), new_w)
        .on_edit(|s: &mut S| &mut s.new_uni).on_submit(add);
    let new_addr = sized(input(text_input(&s.new_addr, FIELD.mono()), "new-addr", "Yeni kayıt: IP:Port", "IP:Port"), new_w)
        .on_edit(|s: &mut S| &mut s.new_addr).on_submit(add);
    let add_button = button("add-proxy", "+ Ekle", Kind::Primary, ready(s), S::add_proxy);
    let line = || row().w_full().items_center().gap(8.0);
    let tools = if phone {
        let free = ready(s) && !s.status.stats.scan_in_progress;
        col().w_full().gap(8.0)
            .child(line().child(filter).child(button("act-scan", "Tara", Kind::Plain, free, S::scan).label("Listeyi Tara").h(40.0)))
            .child(line().child(new_uni).child(new_addr).child(add_button.h(40.0)))
    } else {
        line().child(filter).child(new_uni).child(new_addr).child(add_button)
    };

    let head = |t: &'static str| text(t).font(LABEL).color(muted()).truncate();
    let header = cells(wide, [head("Durum"), head(if wide { "Kurum" } else { "Kurum · Adres / IP" }), head("Adres / IP"), head("Yanıt"), head("Gecikme"), el()])
        .h(30.0).fill(hull_hi()).radius(8.0);
    let header = (!phone).then_some(header);

    let body = if rows.is_empty() {
        let why = if !s.online { "Kontrol servisine ulaşılamıyor; liste bağlantı gelince yüklenecek." }
            else if all.is_empty() { "Listede henüz proxy yok. Yukarıdan ekleyebilirsiniz." }
            else { "Aramayla eşleşen kurum yok." };
        el().key("empty").w_full().grow(1.0).min_h(0.0).center().padding(20.0).child(text(why).font(BODY).color(muted()).wrap().align(rune::Align::Center))
    } else {
        // The rows own their data, so a scroll between two polls never mixes lists.
        let (keys, n, enabled) = (row_keys(&rows), rows.len(), ready(s));
        let rows = Rc::new((rows, keys));
        let by_key = rows.clone();
        col().key("rows").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(18.0).child(
            col().key("list").w_full().virtual_rows(n, if phone { PHONE_ROW_H } else { ROW_H },
                move |_: &S, i| by_key.1[i].clone().into(),
                move |_: &S, i| if phone { phone_row(&rows.0[i], &rows.1[i], enabled) } else { proxy_row(&rows.0[i], &rows.1[i], wide, enabled) }))
    };
    pane("pane-list").grow(1.0).min_h(330.0).gap(10.0)
        .child(heading("Proxy Listesi", badge(Tone::Info, count)))
        .child(tools).children(header).child(body)
}

/// The table's columns. Narrow, the address moves under the name.
fn cells(wide: bool, [state, uni, addr, answer, ms, act]: [El; 6]) -> El {
    let cell = |w: f32, e: El| row().w(w).items_center().child(e);
    let r = row().w_full().items_center().gap(10.0).pl(10.0).pr(14.0)
        .child(cell(if wide { 78.0 } else { 66.0 }, state))
        .child(row().grow(1.0).min_w(0.0).items_center().child(uni.grow(1.0).min_w(0.0)));
    let r = if wide { r.child(cell(166.0, addr)) } else { r };
    r.child(cell(if wide { 128.0 } else { 84.0 }, answer))
        .child(cell(if wide { 62.0 } else { 58.0 }, ms))
        .child(row().w(68.0).justify_end().child(act))
}

fn proxy_row(p: &Proxy, key: &str, wide: bool, enabled: bool) -> El {
    let (tone, state) = scan_badge(p);
    let addr = format!("{}:{}", p.host, p.port);
    let answer = p.scan.as_ref().map_or("-".into(), |c| if c.status_text.is_empty() { "-".into() } else { c.status_text.clone() });
    let ms = p.scan.as_ref().and_then(|c| c.latency_ms).map_or("-".into(), |v| format!("{v} ms"));
    let name = text(p.uni.clone()).font(TextStyle::new(13.0, 600.0)).color(fg()).truncate().help(p.uni.clone());
    let address = || text(addr.clone()).font(SMALL.mono()).color(ion()).truncate_middle().help(addr.clone());
    let mark = || icon(&KEY, 12.0).color(aurora());
    let uni = if wide {
        col().gap(3.0).child(name).children(p.has_saved_creds.then(|| row().gap(5.0).items_center()
            .child(mark().a11y_hidden()).child(text("Kayıtlı").font(TextStyle::new(11.0, 500.0)).color(aurora()))))
    } else {
        col().gap(3.0)
            .child(row().w_full().items_center().gap(6.0).child(name).children(p.has_saved_creds.then(|| mark().label("Kayıtlı").help("Kayıtlı"))))
            .child(address())
    };
    let ip = (!p.ip.is_empty() && p.ip != p.host).then(|| text(p.ip.clone()).font(TextStyle::new(11.0, 400.0).mono()).color(muted()).truncate());
    let target = (p.host.clone(), p.port, p.uni.clone());
    let (label, kind) = if p.is_active { ("Seçili", Kind::Primary) } else { ("Seç", Kind::Plain) };
    let pick = button(&format!("pick-{key}"), label, kind, enabled, move |s| s.select_proxy(Some(target.clone())))
        .label(format!("{label}: {}", p.uni)).h(30.0).px(0.0).w(62.0);
    cells(wide, [
        badge(tone, state),
        uni,
        col().w_full().gap(3.0).child(address()).children(ip),
        text(answer.clone()).font(SMALL).color(muted()).truncate().help(answer),
        text(ms).font(SMALL.mono()).color(fg2()).truncate(),
        pick,
    ])
    .h(ROW_H).border_sides([0.0, 0.0, 1.0, 0.0], line().alpha(0.08))
    .radius(if p.is_active { 8.0 } else { 0.0 }).fill(ion_deep().alpha(if p.is_active { 0.16 } else { 0.0 }))
}

/// Name over address over state, with a button a thumb can hit.
fn phone_row(p: &Proxy, key: &str, enabled: bool) -> El {
    let (tone, state) = scan_badge(p);
    let ms = p.scan.as_ref().and_then(|c| c.latency_ms).map_or(String::new(), |v| format!(" · {v} ms"));
    let saved = if p.has_saved_creds { " · Kayıtlı" } else { "" };
    let target = (p.host.clone(), p.port, p.uni.clone());
    let (label, kind) = if p.is_active { ("Seçili", Kind::Primary) } else { ("Seç", Kind::Plain) };
    row().w_full().h(PHONE_ROW_H).items_center().gap(10.0).px(8.0).border_sides([0.0, 0.0, 1.0, 0.0], line().alpha(0.08))
        .radius(if p.is_active { 8.0 } else { 0.0 }).fill(ion_deep().alpha(if p.is_active { 0.16 } else { 0.0 }))
        .child(col().grow(1.0).min_w(0.0).gap(1.0)
            .child(text(p.uni.clone()).font(TextStyle::new(13.0, 600.0)).color(fg()).truncate())
            .child(text(format!("{}:{}", p.host, p.port)).font(SMALL.mono()).color(ion()).truncate_middle())
            .child(text(format!("{state}{ms}{saved}")).font(TextStyle::new(11.0, 500.0)).color(tone.color()).truncate()))
        .child(button(&format!("pick-{key}"), label, kind, enabled, move |s| s.select_proxy(Some(target.clone())))
            .label(format!("{label}: {}", p.uni)).h(40.0).px(0.0).w(66.0))
}

// ---- relay ----

fn relay(s: &S) -> El {
    let r = &s.status.relay;
    let save = |s: &mut S, _: &mut rune::Tx| if ready(s) { s.save_relay() };
    let state = if !s.online { badge(Tone::Info, "—") }
        else if r.server.is_empty() { badge(Tone::Warn, "kapalı") }
        else { badge(Tone::Ok, r.server.clone()) };
    const ABOUT: &str = "UDP (sesli arama, oyun, QUIC) HTTP proxy'den geçemez. Kendi sunucunuzda gsb-relay çalıştırırsanız UDP trafiği proxy üzerinden ona taşınır. Sunucu 443 portunu kullanmalıdır.";
    let at = ABOUT.find("gsb-relay").unwrap_or(0);
    pane("pane-relay")
        .child(heading("UDP Rölesi", state))
        .child(rich(ABOUT, vec![Span { mono: true, ..Span::new(at, at + 9) }.color(fg2())]).font(NOTE).color(muted()).w_full())
        .child(pair(s)
            .child(field("Röle adresi (IP:443)", false, input(text_input(&s.relay_server, FIELD.mono()), "relay-server", "Röle adresi (IP:443)", "203.0.113.10:443")
                .on_edit(|s: &mut S| &mut s.relay_server).on_submit(save)))
            .child(field("Token", s.online && r.has_token, input(secret_input(&s.relay_token, FIELD.mono()), "relay-token", "Token", "64 hex karakter")
                .on_secret_edit(|s: &mut S| &mut s.relay_token).on_submit(save))))
        .child(row().w_full().child(field("Sertifika SHA-256 parmak izi", false, input(text_input(&s.relay_fp, FIELD.mono()), "relay-fp", "Sertifika SHA-256 parmak izi", "gsb-relay açılışta yazdırır")
            .on_edit(|s: &mut S| &mut s.relay_fp).on_submit(save))))
        .child(row().w_full().gap(10.0)
            .child(tall(s, button("save-relay", "Kaydet", Kind::Primary, ready(s), S::save_relay)))
            .child(tall(s, button("test-relay", "Röleyi Test Et", Kind::Plain, ready(s), S::test_relay))))
}

// ---- footer ----

fn disclaimer() -> El {
    #[derive(PartialEq)]
    enum K { Text, Strong, Em }
    use K::*;
    const PARTS: &[(K, &str)] = &[
        (Strong, "Sorumluluk Reddi Beyanı."),
        (Text, " Bu araç yalnızca kullanıcının "), (Em, "kendi"), (Text, " üniversite hesabı ve "), (Em, "kendi"),
        (Text, " sunucusuyla, kişisel kullanım için sağlanmıştır. Ağ filtrelerini/kısıtlamalarını atlatmak, DPI'ı aşmak, proxy'nin izin vermediği "),
        (Strong, "UDP trafiğini harici bir röle üzerinden tünellemek"),
        (Text, " veya trafiği gizlemek ilgili kurumun ağ kullanım politikasına (AUP) aykırı olabilir ve hesabın askıya alınması dâhil disiplin sonuçları doğurabilir. Spoofing, UDP rölesi ve tünelleme özelliklerini açmak tamamen kullanıcının inisiyatifindedir; doğacak her türlü sorumluluk kullanıcıya aittir. Başkasına ait hesapları veya izinsiz erişimi kapsamaz."),
    ];
    let (mut all, mut spans) = (String::new(), Vec::new());
    for (kind, part) in PARTS {
        let span = Span::new(all.len(), all.len() + part.len());
        match kind { Strong => spans.push(span.bold().color(fg())), Em => spans.push(Span { italic: true, ..span }.color(fg2())), Text => {} }
        all.push_str(part);
    }
    el().key("disclaimer").w_full().px(14.0).py(11.0).radius(13.0).fill(solar().alpha(0.07)).border(1.0, solar().alpha(0.24))
        .child(rich(all, spans).font(FINE).color(muted()).grow(1.0).min_w(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    use rune::{App, AppSpec, Env, Key, KeyEvent, Mods, Runtime, TextEdit};

    use crate::api::{Api, ProxyCheck};
    use crate::state::Window;

    fn proxy(uni: &str, host: &str, scan: Option<(bool, i64, Option<i64>)>) -> Proxy {
        let scan = scan.map(|(tcp_ok, status_code, latency_ms)| ProxyCheck { tcp_ok, status_code, latency_ms, ..Default::default() });
        Proxy { uni: uni.into(), host: host.into(), port: 8080, scan, ..Default::default() }
    }

    fn names(v: &[Proxy]) -> Vec<&str> { v.iter().map(|p| p.uni.as_str()).collect() }

    #[test]
    fn filter_folds_turkish_i_and_reads_every_column() {
        let mut all = vec![
            proxy("İSTANBUL ÜNİVERSİTESİ", "192.0.2.1", None),
            proxy("Isparta Üniversitesi", "PROXY.ISP.example", None),
            proxy("Iğdır Üniversitesi", "192.0.2.3", None),
        ];
        all[2].ip = "198.51.100.9".into();
        for q in ["istanbul", "ISTANBUL", "İstanbul", "ıstanbul", " istanbul "] { assert_eq!(names(&visible(&all, q)), ["İSTANBUL ÜNİVERSİTESİ"], "{q}"); }
        for q in ["ısparta", "ISPARTA", "isparta", "proxy.isp"] { assert_eq!(names(&visible(&all, q)), ["Isparta Üniversitesi"], "{q}"); }
        for q in ["ığdır", "IĞDIR", "iğdir", "198.51"] { assert_eq!(names(&visible(&all, q)), ["Iğdır Üniversitesi"], "{q}"); }
        assert_eq!(visible(&all, "üniversitesi").len(), 3);
        assert_eq!(visible(&all, "").len(), 3);
        assert!(visible(&all, "yok").is_empty());
    }

    #[test]
    fn sort_puts_active_then_reachable_then_fast_first() {
        let mut all = vec![
            proxy("closed", "a", Some((false, 0, None))),
            proxy("slow", "b", Some((true, 200, Some(90)))),
            proxy("unmeasured", "c", Some((true, 407, None))),
            proxy("fast", "d", Some((true, 407, Some(12)))),
            proxy("waiting", "e", None),
            proxy("active", "f", Some((false, 0, None))),
        ];
        all[5].is_active = true;
        assert_eq!(names(&visible(&all, "")), ["active", "fast", "slow", "unmeasured", "closed", "waiting"]);
    }

    #[test]
    fn badges_and_keys() {
        let label = |scan| scan_badge(&proxy("", "", scan)).1;
        assert_eq!(label(None), "Bekliyor");
        assert_eq!(label(Some((true, 200, None))), "Açık");
        assert_eq!(label(Some((true, 407, None))), "407");
        assert_eq!(label(Some((true, 502, None))), "502");
        assert_eq!(label(Some((false, 0, None))), "Kapalı");
        let twice = [proxy("a", "h", None), proxy("b", "h", None)];
        assert_eq!(row_keys(&twice), ["h:8080", "h:8080#1"]);
    }

    #[test]
    fn cards_follow_the_status_and_hide_it_offline() {
        let mut s = demo(Tab::Login);
        let badges = |s: &S| card_data(s).map(|c| c.badge);
        assert_eq!(badges(&s), ["Bağlı", "Aktif", "Aktif", "Açık"]);
        s.status.wifi.connected = false;
        s.status.config.warp_shield_enabled = false;
        s.status.stats.last_proxy_check.status_code = 407;
        s.status.stats.last_8888_check.proxy_8888_ok = false;
        assert_eq!(badges(&s), ["Kopuk", "407", "Kapalı", "407"]);
        s.status.stats.last_proxy_check.status_code = 502;
        assert_eq!(badges(&s)[1..], ["Kod 502", "Kapalı", "Kapalı"]);
        s.status.stats.last_proxy_check.tcp_ok = false;
        assert_eq!(badges(&s)[1], "Kapalı");
        s.online = false;
        assert!(card_data(&s).iter().all(|c| c.value == "—" && c.badge == "Bilinmiyor"));
    }

    fn demo(tab: Tab) -> S {
        let mut s = S::new(Window::Panel, None);
        s.demo();
        s.tab = tab;
        s
    }

    fn screen(s: &S, cx: &mut Cx<S>) -> El { row().w_full().h_full().child(view(s, cx)) }

    fn run(s: S) -> Runtime<S> {
        let mut rt = Runtime::new(s, screen, (840.0, 720.0), Env { system_dark: true, scale: 1.0 });
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<S>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }

    fn press(rt: &mut Runtime<S>, key: Key) {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    fn type_into(rt: &mut Runtime<S>, field: &str, what: &str) {
        rt.click(field);
        rt.frame(1.0 / 60.0);
        for c in what.chars() { press(rt, Key::Text(c.into())); }
        rt.frame(1.0 / 60.0);
    }

    /// A control plane on a free port that answers `{"ok":true}` and hands
    /// over each request it got.
    fn fake_api() -> (Api, mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || for c in l.incoming() {
            let mut c = c.unwrap();
            let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
            loop {
                let n = c.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let t = String::from_utf8_lossy(&got).into_owned();
                let done = t.split_once("\r\n\r\n").is_some_and(|(h, b)| {
                    let len = h.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|v| v.parse().ok()).unwrap_or(0);
                    b.len() >= len
                });
                if n == 0 || done { let _ = tx.send(t); break }
            }
            let _ = c.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"ok\":true}");
        });
        (Api(addr), rx)
    }

    /// Runs the pane against the fake API and returns the first request.
    fn first_request(tab: Tab, act: impl FnOnce(&mut Runtime<S>)) -> (String, serde_json::Value) {
        let (api, rx) = fake_api();
        let app = App::new(AppSpec::new("test", (840.0, 720.0), || unreachable!(), screen));
        let mut s = demo(tab);
        s.api = Some(api);
        s.handle = Some(app.handle());
        let mut rt = run(s);
        act(&mut rt);
        settle(&mut rt);
        assert!(rt.state.busy.is_some(), "a request is running");
        let req = rx.recv_timeout(Duration::from_secs(5)).expect("a request");
        let (head, body) = req.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_owned(), serde_json::from_str(body).unwrap())
    }

    #[test]
    fn typing_and_enter_submit_the_login() {
        let (line, body) = first_request(Tab::Login, |rt| {
            rt.update(|s, _| s.user = TextEdit::new(""));
            rt.frame(0.0);
            type_into(rt, "user", "şule");
            type_into(rt, "pass", "gizli");
            assert_eq!(rt.state.user.text.to_string(), "şule");
            assert_eq!(rt.state.password_text(), "gizli");
            press(rt, Key::Enter);
        });
        assert!(line.starts_with("POST /api/proxy/select "));
        assert_eq!(body, serde_json::json!({"username": "şule", "password": "gizli"}));
    }

    #[test]
    fn a_switch_flips_only_its_own_setting() {
        for (key, want) in [("sw-shield", (false, true, false)), ("sw-tls", (true, false, false)), ("sw-ip", (true, true, true))] {
            let (line, body) = first_request(Tab::Net, |rt| rt.click(key));
            assert!(line.starts_with("POST /api/warp/toggle "));
            assert_eq!(body, serde_json::json!({"mode": "shield", "enable": want.0, "tls_fragment": want.1, "ip_connect_mode": want.2}), "{key}");
        }
        let (line, body) = first_request(Tab::Net, |rt| rt.click("sw-bind"));
        assert!(line.starts_with("POST /api/wifi/bind ") && body["bind_to_wifi"] == false);
        let (line, body) = first_request(Tab::Net, |rt| rt.click("sw-force"));
        assert!(line.starts_with("POST /api/tun/force ") && body["enable"] == false);
    }

    #[test]
    fn the_knob_moves_with_the_status() {
        let mut rt = run(demo(Tab::Net));
        let x = |rt: &Runtime<S>| rt.presented("sw-ip/knob").unwrap().0[0];
        let off = x(&rt);
        rt.update(|s, _| s.status.config.ip_connect_mode = true);
        settle(&mut rt);
        assert!((x(&rt) - off - 18.0).abs() < 0.1);
    }

    #[test]
    fn list_filters_selects_and_adds() {
        let mut rt = run(demo(Tab::List));
        assert!(rt.find("pick-203.0.113.12:8080").is_some());
        type_into(&mut rt, "filter", "DENEME");
        settle(&mut rt);
        assert!(rt.find("pick-203.0.113.12:8080").is_none());
        assert!(rt.find("pick-proxy.deneme.example:3128").is_some());

        let (line, body) = first_request(Tab::List, |rt| rt.click("pick-proxy.deneme.example:3128"));
        assert!(line.starts_with("POST /api/proxy/select "));
        assert_eq!((&body["host"], &body["port"], &body["uni"]), (&"proxy.deneme.example".into(), &3128.into(), &"Deneme Üniversitesi".into()));

        let (line, body) = first_request(Tab::List, |rt| {
            type_into(rt, "new-uni", "Yeni");
            type_into(rt, "new-addr", "192.0.2.9:80");
            press(rt, Key::Enter);
        });
        assert!(line.starts_with("POST /api/proxy/add "));
        assert_eq!(body, serde_json::json!({"uni": "Yeni", "host_port": "192.0.2.9:80"}));
    }

    #[test]
    fn relay_saves_what_was_typed() {
        let (line, body) = first_request(Tab::Relay, |rt| {
            type_into(rt, "relay-token", "abc123");
            rt.click("save-relay");
        });
        assert!(line.starts_with("POST /api/tun/udpgw "));
        assert_eq!(body, serde_json::json!({"server": "203.0.113.10:443", "token": "abc123", "fingerprint": "AB:CD:EF"}));
    }

    #[test]
    fn tabs_work_from_mouse_and_keyboard() {
        let mut rt = run(demo(Tab::Login));
        assert!(rt.find("pane-login").is_some());
        rt.click("tab-relay");
        settle(&mut rt);
        assert!(rt.state.tab == Tab::Relay && rt.find("pane-relay").is_some() && rt.find("pane-login").is_none());
        press(&mut rt, Key::Left);
        press(&mut rt, Key::Text(" ".into()));
        assert!(rt.state.tab == Tab::List);
    }

    #[test]
    fn nothing_can_be_sent_or_mistaken_for_real_while_offline() {
        let mut s = demo(Tab::List);
        s.online = false;
        let mut rt = run(s);
        assert!(rt.find("empty").is_some() && rt.find("list").is_none());
        rt.update(|s, _| s.tab = Tab::Net);
        settle(&mut rt);
        assert!(rt.find("sw-shield").is_none());
        rt.update(|s, _| { s.tab = Tab::Login; s.log = "x".into() });
        settle(&mut rt);
        rt.click("pass");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.log, "x");
    }

    #[test]
    fn a_long_list_mounts_only_what_shows_and_scrolls() {
        let mut s = demo(Tab::List);
        s.status.proxies = (0..400).map(|i| proxy(&format!("Çok Uzun İsimli Deneme Üniversitesi Rektörlüğü {i}"), &format!("h{i:03}"), Some((true, 200, Some(i + 1))))).collect();
        let mut rt = run(s);
        let mounted = |rt: &Runtime<S>| (0..400).filter(|i| rt.find(&format!("pick-h{i:03}:8080")).is_some()).collect::<Vec<_>>();
        let first = mounted(&rt);
        assert!(first.first() == Some(&0) && first.len() < 60, "{} rows mounted", first.len());
        let (x, y) = rt.find("rows").unwrap();
        for _ in 0..500 { rt.wheel(x, y, -400.0); rt.frame(1.0 / 60.0); }
        settle(&mut rt);
        let last = mounted(&rt);
        assert!(last.last() == Some(&399) && last.len() < 60, "{last:?}");
    }
}
