//! Window header (drag area, actions, caption buttons) and modal dialogs.
use std::cell::RefCell;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::image::ImageFilter;
use rune::tok::{TextStyle, motion};
use rune::{Color, Cx, El, Icon, Pixels, Span, Tx, col, el, icon, rich, row, text};

use crate::state::{Dialog, S, Window};
use crate::theme::{self, Kind};

macro_rules! line_icon {
    ($id:ident, $name:literal, $body:literal) => {
        static $id: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#, $body, "</g>"),
        };
    };
}
line_icon!(BOLT, "gsb-bolt", r#"<path d="M13 2 3 14h9l-1 8 10-12h-9l1-8z"/>"#);
line_icon!(PULSE, "gsb-pulse", r#"<polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/>"#);
line_icon!(PHONE, "gsb-phone", r#"<rect x="6" y="2" width="12" height="20" rx="2"/><path d="M11 18h2"/>"#);
line_icon!(SEARCH, "gsb-search", r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"#);
/// The brand: a ringed planet.
static LOGO: Icon = Icon {
    name: "gsb-logo",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="5.4" fill="currentColor"/><path d="M6.6 14.5C3.9 16.7 2.4 18.6 3 19.6c1 1.6 6.5-.6 11.6-4.2S22 7.3 21 5.5c-.6-1-3-.7-6.1.6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
};
static GITHUB: Icon = Icon {
    name: "gsb-github",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M12 .5C5.73.5.5 5.73.5 12c0 5.08 3.29 9.39 7.86 10.91.58.1.79-.25.79-.56v-2c-3.2.7-3.88-1.54-3.88-1.54-.52-1.33-1.28-1.68-1.28-1.68-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.69 0-1.26.45-2.29 1.19-3.1-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.18 1.18a11 11 0 0 1 5.8 0c2.2-1.49 3.17-1.18 3.17-1.18.63 1.59.23 2.76.11 3.05.74.81 1.19 1.84 1.19 3.1 0 4.42-2.69 5.39-5.25 5.68.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A10.52 10.52 0 0 0 23.5 12C23.5 5.73 18.27.5 12 .5z"/>"#,
};
macro_rules! caption_icon {
    ($id:ident, $name:literal, $d:literal) => {
        static $id: Icon = Icon {
            name: $name,
            view: 10.0,
            body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1" d=""#, $d, r#""/>"#),
        };
    };
}
caption_icon!(MINIMIZE, "gsb-min", "M0 5h10");
caption_icon!(MAXIMIZE, "gsb-max", "M.5.5h9v9h-9z");
caption_icon!(RESTORE, "gsb-restore", "M.5 2.5h7v7h-7zM2.5 2.5V.5h7v7h-2");
caption_icon!(CLOSE, "gsb-close", "M.5.5l9 9M9.5.5l-9 9");

const HEADER_H: f32 = 72.0;

pub fn header(s: &S, cx: &mut Cx<S>) -> El {
    let tight = cx.window_width() < 1000.0;
    // `S::send` takes one request at a time, so any of them blocks the others.
    let free = s.busy.is_none();
    let brand = row().key("brand").h_full().items_center().gap(12.0)
        .child(logo(36.0))
        .child(col().gap(1.0)
            .child(text("GSB Proxy").font(TextStyle::new(17.0, 700.0)).color(theme::fg()))
            .child(text("127.0.0.1:8880").font(TextStyle::new(11.0, 400.0).mono()).color(theme::muted())));
    let actions = row().key("header-actions").items_center().gap(if tight { 6.0 } else { 8.0 })
        .child(action("act-speed", &BOLT, "Hız Testi", "Hız Testi", Kind::Primary, tight, free, S::test_speed))
        .child(action("act-8888", &PULSE, "8.8.8.8", "8.8.8.8 Testi", Kind::Plain, tight, free, S::test_8888))
        .child(action("act-transfer", &PHONE, "Telefona Aktar", "Telefona Aktar", Kind::Plain, tight, free, S::open_transfer)
            .help("Ayarları QR kodla telefona aktar"))
        .child(action("act-scan", &SEARCH, if s.status.stats.scan_in_progress { "Taranıyor…" } else { "Listeyi Tara" }, "Listeyi Tara",
            Kind::Plain, tight, free && !s.status.stats.scan_in_progress, S::scan))
        .child(action("act-github", &GITHUB, "", "GitHub: tkodcumpeg4", Kind::Plain, tight, free, S::open_github)
            .help("GitHub: tkodcumpeg4"));
    let maximized = cx.is_maximized();
    let (max_icon, max_label) = if maximized { (&RESTORE, "Önceki boyuta döndür") } else { (&MAXIMIZE, "Ekranı kapla") };
    // Dialogs leave the caption buttons and the drag area alive: the window can
    // always be moved, minimized and closed.
    let caption = row().key("caption").modal_exempt(true).self_start()
        .child(caption_button("win-min", &MINIMIZE, "Simge durumuna küçült", false, |tx| tx.minimize()))
        .child(caption_button("win-max", max_icon, max_label, false, |tx| tx.toggle_maximized()))
        .child(caption_button("win-close", &CLOSE, "Kapat", true, |tx| tx.close_window())
            .help("Kapat (uygulama tepside çalışmaya devam eder)"));
    let drag = el().key("header-drag").modal_exempt(true).window_drag().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    row().key("header").w_full().h(HEADER_H).items_center().pl(22.0)
        .child(drag)
        .child(brand)
        .child(el().grow(1.0))
        .child(actions)
        .child(el().w(if tight { 12.0 } else { 20.0 }))
        .child(caption)
}

pub fn logo(d: f32) -> El {
    el().size(d, d).radius(d * 0.28).center().a11y_hidden()
        .linear_gradient(2.45, [(0.0, theme::ion()), (1.0, theme::ion_deep())])
        .child(icon(&LOGO, d * 0.66).color(theme::fg()))
}

/// A header button with an icon; without `label` it is a square icon button.
#[allow(clippy::too_many_arguments)]
fn action(key: &str, i: &'static Icon, label: &str, name: &str, kind: Kind, tight: bool, enabled: bool, on: fn(&mut S)) -> El {
    let (fill, ink, edge) = match kind {
        Kind::Primary => (theme::ion_deep(), theme::fg(), theme::ion().alpha(0.55)),
        _ => (theme::hull_hi(), theme::fg2(), theme::line()),
    };
    let b = row().key(key).role("button").label(name).h(36.0).center().gap(7.0).radius(10.0)
        .fill(fill).border(1.0, edge).opacity(if enabled { 1.0 } else { 0.5 }).motion(motion::SNAPPY)
        .child(icon(i, 15.0).color(ink));
    let b = if label.is_empty() { b.w(36.0) } else {
        b.px(if tight { 10.0 } else { 13.0 }).child(text(label.to_owned()).font(theme::LABEL).color(ink))
    };
    if enabled { b.focusable(true).hover_brightness(1.2).on_press(on) } else { b.disabled(true) }
}

fn caption_button(key: &str, i: &'static Icon, label: &str, danger: bool, on: fn(&mut Tx)) -> El {
    let hover = if danger { Color::srgb(0xe5484d) } else { theme::hull_hi() };
    el().key(key).role("button").label(label).focusable(true).size(46.0, 32.0).center()
        .fill(hover.alpha(0.0)).hover_fill(hover)
        .on_press(move |_: &mut S, tx: &mut Tx| on(tx))
        .child(icon(i, 10.0).color(theme::fg2()))
}

/// Works in the flyout as well: the box is never wider than the window.
pub fn dialog(s: &S, cx: &mut Cx<S>) -> Option<El> {
    if s.dialog != Dialog::Transfer { QR.with_borrow_mut(|q| *q = None) }
    let (width, content): (f32, El) = match s.dialog {
        Dialog::None => return None,
        Dialog::Intro => (580.0, intro(s)),
        Dialog::Elevate => (430.0, elevate()),
        Dialog::Transfer => (700.0, transfer(s, cx)),
    };
    let (w, h) = cx.window_size();
    let [top, _, bottom, _] = cx.safe_area();
    let sheet = content.key("dialog").role("dialog").w(width.min(w - 32.0)).max_h(h - 32.0 - 2.0 * top.max(bottom))
        .padding(if w < 500.0 { 18.0 } else { 26.0 }).radius(18.0)
        .fill(Color::srgb(0x0d1124)).border(1.0, theme::line())
        .shadow(24.0, 70.0, Color::srgba(0x00000099));
    // On a phone the notice can be taller than the screen.
    let sheet = if s.window == Window::Phone { sheet.scroll(rune::ScrollSpec { stick_bottom: false }) } else { sheet };
    let sheet = match s.dialog {
        Dialog::Intro => sheet.label("GSB Proxy").modal_trap(),
        Dialog::Transfer => sheet.label("Ayarları telefona aktar").modal(false, S::close_dialog),
        _ => sheet.label("Yönetici yetkisi gerekli").modal(false, S::close_dialog),
    };
    Some(el().key("scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center()
        .fill(theme::void().alpha(0.74)).child(sheet))
}

const PROSE: TextStyle = TextStyle::new(13.5, 400.0).lh(21.5);
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0);

/// Wrapped text; the parts between asterisks are strong.
pub fn prose(marked: &str, font: TextStyle, ink: Color) -> El {
    let (mut out, mut spans) = (String::new(), Vec::new());
    for (i, part) in marked.split('*').enumerate() {
        let from = out.len();
        out.push_str(part);
        if i % 2 == 1 { spans.push(Span::new(from, out.len()).weight(700.0).color(theme::fg())); }
    }
    rich(out, spans).font(font).color(ink).w_full()
}

const PURPOSE: &str = "Bu araç; GSB/KYK Wi-Fi ağında, kullanıcının *kendi* üniversite proxy hesabı ve *kendi* sunucusuyla tüm sistem trafiğini (TCP, DNS ve röle üzerinden UDP) bir tünelden geçirmek için kişisel bir araçtır. Sanal bir ağ bağdaştırıcısı (GSB-TUN) oluşturur.";
const PHONE_PURPOSE: &str = "Bu uygulama; GSB/KYK Wi-Fi ağında telefonun bütün trafiğini (TCP, DNS ve röle üzerinden UDP) *kendi* üniversite proxy hesabınla bir VPN tüneli üzerinden geçirir.";
const DISCLAIMER: &str = "*Sorumluluk Reddi.* Ağ filtrelerini/kısıtlamalarını atlatmak, DPI'ı aşmak, proxy'nin izin vermediği *UDP trafiğini harici bir röle üzerinden tünellemek* veya trafiği gizlemek ilgili kurumun ağ kullanım politikasına (AUP) aykırı olabilir ve hesabın askıya alınması dâhil disiplin sonuçları doğurabilir. Spoofing, UDP rölesi ve tünelleme özelliklerini kullanmak tamamen kullanıcının inisiyatifindedir; her türlü sorumluluk kullanıcıya aittir. Başkasına ait hesapları veya izinsiz erişimi kapsamaz.";
/// What the usage count sends (control/usage_count.go); keep the two in step.
const COUNT: &str = "*Anonim kullanım sayımı.* Devam ettiğinizde uygulama, kaç kurulumun kullanıldığını saymak için günde bir kez sürümünü, işletim sistemini ve bunun ilk ya da bu ayki ilk sinyal olup olmadığını gönderir. Kimlik, hesap, proxy ya da gezinme bilgisi içermez.";

fn intro(s: &S) -> El {
    let phone = s.window == Window::Phone;
    // The phone shows this before the control plane runs, so it cannot ask yet
    // whether this build counts; `accept_phone_notice` waits for the answer.
    let counts = if s.online { s.status.usage_count.available } else { phone };
    col().gap(16.0)
        .child(row().items_center().gap(12.0).child(logo(36.0)).child(text(if phone { "GSB Gateway" } else { "GSB Proxy" }).font(theme::H1).color(theme::fg())))
        .child(prose(if phone { PHONE_PURPOSE } else { PURPOSE }, PROSE, theme::fg2()))
        .child(el().w_full().px(15.0).py(13.0).radius(12.0).fill(theme::solar().alpha(0.08)).border(1.0, theme::solar().alpha(0.28))
            .child(prose(DISCLAIMER, NOTE, theme::fg2()).shrink()))
        .children(counts.then(|| prose(COUNT, NOTE, theme::muted())))
        .child(theme::button("intro-ok", "Anladım, devam et", Kind::Primary, true, S::accept_intro)
            .w_full().h(42.0).autofocus().default_button())
}

fn elevate() -> El {
    col().gap(14.0)
        .child(text("Yönetici yetkisi gerekli").font(TextStyle::new(17.0, 700.0)).color(theme::fg()))
        .child(prose("Sanal ağ bağdaştırıcısı yönetici yetkisi ister. GSB Proxy yönetici olarak yeniden başlatılsın mı?", PROSE, theme::fg2()))
        .child(row().w_full().justify_end().gap(10.0).mt(4.0)
            .child(theme::button("elevate-cancel", "Vazgeç", Kind::Plain, true, S::close_dialog))
            .child(theme::button("elevate-ok", "Yeniden başlat", Kind::Primary, true, S::elevate).autofocus().default_button()))
}

fn unix(at: SystemTime) -> u64 { at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// The control plane's codes live this long (transfer.go, transferTTL).
const TTL: u64 = 600;

fn countdown(left: u64) -> String {
    if left == 0 { return "Süresi doldu, yeni kod oluşturun".into() }
    let left = left.min(TTL);
    format!("{}:{:02} içinde geçersiz olur", left / 60, left % 60)
}

fn transfer(s: &S, cx: &mut Cx<S>) -> El {
    let t = &s.transfer;
    let now = unix(cx.wall_time());
    let left = t.expires.saturating_sub(now);
    let live = left > 0;
    if live { cx.wake_at_wall_time(UNIX_EPOCH + Duration::from_secs(now + 1)) }

    // The PIN alone opens nothing, and whoever cannot see it needs to hear it.
    let spoken = t.pin.chars().map(String::from).collect::<Vec<_>>().join(" ");
    let pin = col().gap(6.0)
        .child(text("PIN").font(TextStyle::new(11.0, 600.0).tracking(1.0)).color(theme::muted()).a11y_hidden())
        .child(text(t.pin.clone()).key("transfer-pin").label(format!("PIN {spoken}"))
            .font(TextStyle::new(34.0, 700.0).mono().tracking(9.0)).color(theme::fg()).opacity(if live { 1.0 } else { 0.35 }))
        .child(text(countdown(left)).key("transfer-time").font(theme::SMALL.features("'tnum' 1"))
            .color(if live { theme::muted() } else { theme::solar() }));
    let step = |n: &str, body: &str| row().w_full().gap(10.0)
        .child(el().size(20.0, 20.0).radius(10.0).center().fill(theme::ion().alpha(0.16)).border(1.0, theme::ion().alpha(0.35))
            .child(text(n.to_owned()).font(TextStyle::new(11.0, 700.0)).color(theme::ion())))
        .child(prose(body, TextStyle::new(13.0, 400.0).lh(20.0), theme::fg2()).shrink().grow(1.0));
    let side = col().grow(1.0).min_w(0.0).gap(18.0).justify_center()
        .child(pin)
        .child(col().w_full().gap(10.0)
            .child(step("1", "Telefonda GSB Gateway'i aç, ana ekranda *Bilgisayardan aktar*'a dokun."))
            .child(step("2", "Bu QR kodu kameraya okut."))
            .child(step("3", "Yukarıdaki PIN'i gir.")));

    let copy = move |s: &mut S, tx: &mut Tx| {
        let left = s.transfer.expires.saturating_sub(unix(tx.wall_time()));
        // Kept out of the clipboard history, and wiped when the code expires.
        // (The handle only reports on the copy; dropping it changes nothing.)
        drop(tx.copy_secret(s.transfer.code.clone(), Duration::from_secs(left.clamp(1, TTL))));
        s.transfer.copied = true;
    };
    let can_copy = live && !t.code.is_empty();
    let copy_button = theme::button("transfer-copy", if t.copied { "Kopyalandı" } else { "Kodu kopyala" }, Kind::Plain, can_copy, |_| {});
    let copy_button = if can_copy { copy_button.on_press(copy) } else { copy_button };
    let buttons = row().w_full().justify_end().gap(10.0)
        .child(copy_button)
        .child(theme::button("transfer-new", "Yeni kod", Kind::Plain, s.busy.is_none(), S::open_transfer))
        .child(theme::button("transfer-close", "Kapat", Kind::Primary, true, S::close_dialog).autofocus());

    col().gap(18.0)
        .child(text("Ayarları telefona aktar").font(TextStyle::new(18.0, 700.0)).color(theme::fg()))
        .child(row().w_full().gap(26.0).items_center().child(qr_card(&t.qr_data_url, live, cx.env().scale)).child(side))
        .child(prose("Kod proxy'yi, kullanıcı adını, parolayı, eklediğin proxy'leri ve UDP rölesini taşır. PIN olmadan açılamaz ve 10 dakika sonra geçersiz olur.", NOTE, theme::muted()))
        .child(buttons)
}

const QR_SIZE: f32 = 292.0;

/// The code on a white card. Every module gets the same whole number of device
/// pixels: uneven ones are what makes a phone camera give up.
fn qr_card(url: &str, live: bool, scale: f32) -> El {
    let card = el().key("transfer-qr").role("image").size(QR_SIZE, QR_SIZE).radius(14.0).center();
    let Some(px) = qr(url) else {
        return card.label("QR kodu yok").fill(theme::hull_hi()).border(1.0, theme::line()).border_dash(5.0, 5.0)
            .child(text("QR kodu gösterilemiyor").font(theme::SMALL).color(theme::muted()));
    };
    let n = px.size().0 as f32;
    let side = ((QR_SIZE * scale / n).floor() / scale * n).max(1.0);
    let side = if side <= 1.0 { QR_SIZE } else { side };
    card.label("Aktarım QR kodu").fill(Color::WHITE)
        .child(el().size(side, side).pixels(&px).image_filter(ImageFilter::Nearest).opacity(if live { 1.0 } else { 0.12 }))
}

thread_local! {
    /// The decoded code of the open dialog, by its URL. `dialog` drops it on close.
    static QR: RefCell<Option<(String, Option<Pixels>)>> = const { RefCell::new(None) };
}

fn qr(url: &str) -> Option<Pixels> {
    QR.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|(u, _)| u != url) { *cache = Some((url.to_owned(), decode_image(url))); }
        cache.as_ref().and_then(|(_, px)| px.clone())
    })
}

/// transfer.go draws the code as an SVG with one unit per module, so it is
/// rasterized at one pixel per module; a PNG is taken as it is.
fn decode_image(url: &str) -> Option<Pixels> {
    let (head, body) = url.strip_prefix("data:image/")?.split_once(";base64,")?;
    let bytes = base64(body)?;
    if head != "svg+xml" {
        let image = rune::ImageCache::new(std::sync::Arc::new(|| {})).load(bytes);
        image.wait().ok()?;
        return Some(image.pixels().clone());
    }
    let svg = std::str::from_utf8(&bytes).ok()?;
    let units: u32 = svg.split_once("viewBox=\"0 0 ")?.1.split([' ', '"']).next()?.parse().ok()?;
    if !(21..=1024).contains(&units) { return None }
    let (w, h, rgba) = rune::image::svg_rgba(&bytes, units).ok()?;
    (w == h).then(|| Pixels::from_rgba(w, h, rgba))
}

/// Standard base64 with padding (RFC 4648).
fn base64(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    });
    if !text.len().is_multiple_of(4) { return None }
    let body = text.trim_end_matches('=');
    if text.len() - body.len() > 2 { return None }
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    for four in body.as_bytes().chunks(4) {
        let mut bits = 0u32;
        for &c in four { bits = bits << 6 | u32::from(digit(c)?); }
        bits <<= 6 * (4 - four.len());
        out.extend_from_slice(&bits.to_be_bytes()[1..four.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Window;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn screen(s: &S, cx: &mut Cx<S>) -> El {
        el().w_full().h_full().child(header(s, cx)).children(dialog(s, cx))
    }

    const NOW: u64 = 1_800_000_000;

    fn open(d: Dialog) -> Runtime<S> {
        let mut s = S::new(Window::Panel, None);
        s.demo();
        s.dialog = d;
        s.transfer.code = "GSB1.gizli-kod".into();
        s.transfer.pin = "482915".into();
        s.transfer.expires = NOW + 65;
        let mut rt = Runtime::new(s, screen, (900.0, 640.0), Env::new(true, 1.0));
        rt.set_wall_time(UNIX_EPOCH + Duration::from_secs(NOW));
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<S>) { for _ in 0..60 { rt.frame(1.0 / 60.0); } }

    fn press(rt: &mut Runtime<S>, key: &str) {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn escape(rt: &mut Runtime<S>) {
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    fn tree(rt: &Runtime<S>) -> String { rt.accessibility_json().to_string() }

    #[test]
    fn going_past_the_notice_accepts_the_count_it_describes() {
        for (available, accepted, want) in [(true, false, Some("/api/usage/accept")), (true, true, None), (false, false, None)] {
            let mut rt = open(Dialog::Intro);
            let app = rune::App::new(rune::AppSpec::new("test", (900.0, 640.0), || unreachable!(), screen));
            rt.update(|s, _| {
                s.api = Some(crate::api::Api("127.0.0.1:9".parse().unwrap()));
                s.handle = Some(app.handle());
                s.status.usage_count = crate::api::UsageCount { available, accepted };
            });
            rt.frame(0.0);
            assert_eq!(rt.state.busy, None);
            rt.click("intro-ok");
            assert!(rt.state.dialog == Dialog::None);
            assert_eq!(rt.state.busy, want);
        }
    }

    #[test]
    fn escape_closes_all_dialogs_but_the_intro() {
        for (d, stays) in [(Dialog::Intro, true), (Dialog::Elevate, false), (Dialog::Transfer, false)] {
            let mut rt = open(d);
            escape(&mut rt);
            assert_eq!(rt.state.dialog == d, stays);
            assert_eq!(rt.state.transfer.code.is_empty(), !stays);
        }
        let mut rt = open(Dialog::Intro);
        press(&mut rt, "intro-ok");
        assert!(rt.state.dialog == Dialog::None);
    }

    #[test]
    fn a_dialog_keeps_the_header_actions_out_of_reach() {
        let mut rt = open(Dialog::Elevate);
        let log = rt.state.log.clone();
        press(&mut rt, "act-speed");
        assert_eq!(rt.state.log, log);
        for _ in 0..8 {
            rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
            rt.frame(1.0 / 60.0);
            rt.update(|s: &mut S, tx| s.log = tx.focused().unwrap_or("none").to_owned());
            assert!(rt.state.log.starts_with("elevate-"), "focus left the dialog: {}", rt.state.log);
        }
        rt.update(|s: &mut S, _| s.dialog = Dialog::None);
        settle(&mut rt);
        press(&mut rt, "act-speed");
        assert!(rt.state.log.contains("Hız ölçümü"));
    }

    #[test]
    fn the_window_can_be_moved_and_closed_even_behind_a_dialog() {
        for d in [Dialog::None, Dialog::Intro, Dialog::Transfer] {
            let mut rt = open(d);
            rt.pointer_move(220.0, 60.0);
            rt.pointer_down(220.0, 60.0);
            assert_eq!(rt.take_titlebar_action(), Some(rune::TitlebarAction::Drag));
            rt.pointer_up(220.0, 60.0);
            assert_eq!(rt.take_shell_request(), None);
            press(&mut rt, "win-close");
            assert_eq!(rt.take_shell_request(), Some(rune::Shell::Close));
        }
    }

    #[test]
    fn copying_hands_over_the_code_as_a_secret() {
        let mut rt = open(Dialog::Transfer);
        assert!(tree(&rt).contains("Kodu kopyala"));
        assert!(!tree(&rt).contains("gizli"), "the code must not reach the accessibility tree");
        press(&mut rt, "transfer-copy");
        let copy = rt.take_copy_request().expect("a clipboard write");
        assert!(copy.is_secret());
        assert_eq!(copy.content().text(), "GSB1.gizli-kod");
        settle(&mut rt);
        assert!(tree(&rt).contains("Kopyalandı"));
    }

    #[test]
    fn the_countdown_ticks_and_expires() {
        // The runtime's wall clock runs with its frames: nothing but the
        // dialog's own wake makes the text change here.
        let mut rt = open(Dialog::Transfer);
        for shown in ["1:04 içinde", "1:03 içinde", "1:02 içinde"] {
            assert!(tree(&rt).contains(shown), "{shown}: {}", tree(&rt));
            settle(&mut rt);
        }
        rt.set_wall_time(UNIX_EPOCH + Duration::from_secs(NOW + 63));
        settle(&mut rt);
        assert!(tree(&rt).contains("0:01 içinde"));
        settle(&mut rt);
        assert!(tree(&rt).contains("Süresi doldu, yeni kod oluşturun"));
        press(&mut rt, "transfer-copy");
        assert!(rt.take_copy_request().is_none(), "an expired code is not worth copying");
    }

    #[test]
    fn countdown_text() {
        assert_eq!(countdown(600), "10:00 içinde geçersiz olur");
        assert_eq!(countdown(61), "1:01 içinde geçersiz olur");
        assert_eq!(countdown(9), "0:09 içinde geçersiz olur");
        assert_eq!(countdown(0), "Süresi doldu, yeni kod oluşturun");
        assert_eq!(countdown(u64::MAX), "10:00 içinde geçersiz olur");
    }

    #[test]
    fn base64_decodes() {
        for (text, bytes) in [("", ""), ("Zg==", "f"), ("Zm8=", "fo"), ("Zm9v", "foo"), ("Zm9vYmFy", "foobar")] {
            assert_eq!(base64(text).as_deref(), Some(bytes.as_bytes()));
        }
        assert_eq!(base64("+/8="), Some(vec![0xfb, 0xff]));
        for bad in ["Zg", "Zg=", "Z===", "Zm 9", "====", "Zg==Zg==", "Zmü="] { assert_eq!(base64(bad), None, "{bad}"); }
    }

    #[test]
    fn a_code_decodes_to_one_pixel_per_module() {
        // As transfer.go writes it: 21 units, black at (4,4) and (6,5).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" shape-rendering="crispEdges"><rect width="21" height="21" fill="#fff"/><path fill="#000" d="M4 4h1v1h-1zM6 5h1v1h-1z"/></svg>"##;
        let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut url = String::from("data:image/svg+xml;base64,");
        for c in svg.as_bytes().chunks(3) {
            let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
            for i in 0..4 { url.push(if i <= c.len() { digits[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
        }
        let (w, h, rgba) = decode_image(&url).unwrap().to_rgba().unwrap();
        assert_eq!((w, h), (21, 21));
        for y in 0..21 { for x in 0..21 {
            let black = (x, y) == (4, 4) || (x, y) == (6, 5);
            assert_eq!(rgba[(y * 21 + x) * 4], if black { 0 } else { 255 }, "{x},{y}");
        } }
        assert!(decode_image("data:image/png;base64,Zm9v").is_none());
        assert!(decode_image("").is_none());
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        assert_eq!(decode_image(png).unwrap().size(), (1, 1));
    }
}
