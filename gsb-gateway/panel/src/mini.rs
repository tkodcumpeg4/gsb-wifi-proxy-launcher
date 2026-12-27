//! The tray flyout.
use std::cell::{Cell, RefCell};
use std::time::{Duration, SystemTime};

use rune::tok::TextStyle;
use rune::{App, Cx, El, Icon, LineCap, Shape, Tx, WindowOptions, canvas_with, col, el, icon, row, text};

use crate::state::S;
use crate::theme::{self, Tone};

const SIZE: (f32, f32) = (360.0, 540.0);
const MARGIN: f32 = 12.0;

/// Borderless, always on top, bottom-right of the work area, closes on blur.
pub fn window(app: App<S>) -> App<S> {
    let options = WindowOptions::default()
        .borderless(true).always_on_top(true).resizable(false).min_size((0.0, 0.0))
        // It opens in `on_window`, once it is in place.
        .visible(false)
        // Off the taskbar and Alt-Tab; the shadow comes with Windows 11's round corners.
        .windows(|w| w.tool_window(true).undecorated_shadow(true))
        .linux(|l| l.skip_taskbar(true));
    app.window_options(options)
        .on_window(|window| {
            let displays = rune::displays();
            if let Some(d) = displays.iter().find(|d| d.primary).or_else(|| displays.first()) {
                let (at, height) = place(d.work_area(), d.scale as f32);
                if height < SIZE.1 { window.resize_instant((SIZE.0, height)) }
                window.set_position(at);
            }
            window.open();
        })
        .on_focus(on_focus)
}

/// The window's top-left in desktop pixels and its height in points. Low
/// screens with a high scale factor get a shorter flyout, which scrolls.
fn place(((x, y), (w, h)): ((i32, i32), (u32, u32)), scale: f32) -> ((i32, i32), f32) {
    let px = |points: f32| (points * scale).round() as i32;
    let height = SIZE.1.min(h as f32 / scale - 2.0 * MARGIN).max(200.0);
    ((x + w as i32 - px(SIZE.0 + MARGIN), y + h as i32 - px(height + MARGIN)), height)
}

thread_local! {
    static HAD_FOCUS: Cell<bool> = const { Cell::new(false) };
    /// When this process first drew the flyout.
    static OPENED: RefCell<Option<SystemTime>> = const { RefCell::new(None) };
}

/// Closes on blur, but only once it had the focus: that comes late when the
/// tray process has to hand it over, and Windows may report the loss first.
fn on_focus(_: &mut S, focused: bool, tx: &mut Tx) {
    if HAD_FOCUS.replace(focused) && !focused { tx.close_window() }
}

fn close(_: &mut S, tx: &mut Tx) { tx.close_window() }

static CROSS: Icon = Icon { name: "gsb-mini-close", view: 24.0,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" d="M18 6 6 18M6 6l12 12"/>"# };
static PANEL: Icon = Icon { name: "gsb-mini-panel", view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18"/></g>"# };

const DIM: TextStyle = TextStyle::new(11.0, 400.0);

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    let (tun, proxy) = (s.status.tun.running, s.status.sys_proxy.enabled);
    let waiting = !s.online && s.last_sample.is_none() && starting(cx);
    let (tone, state) = match () {
        _ if waiting => (Tone::Info, "Bağlanıyor"),
        _ if !s.online => (Tone::Warn, "Bağlantı yok"),
        _ if tun => (Tone::Ok, "TUN açık"),
        _ if proxy => (Tone::Ok, "Proxy açık"),
        _ => (Tone::Err, "Kapalı"),
    };
    let head = row().w_full().items_center().gap(8.0).pl(16.0).pr(10.0).pt(12.0).pb(4.0)
        .child(text("GSB Proxy").font(TextStyle::new(15.0, 700.0)).color(theme::fg()))
        .child(el().grow(1.0))
        .child(theme::badge(tone, state).key("mini-state"))
        .child(el().key("mini-close").role("button").label("Kapat").focusable(true).size(28.0, 28.0).radius(8.0).center()
            .fill(theme::hull_hi().alpha(0.0)).hover_fill(theme::hull_hi()).on_press(close)
            .child(icon(&CROSS, 14.0).color(theme::muted())));

    let sub = if tun { if s.status.tun.udp { "TCP + UDP tünelde" } else { "TCP + DNS tünelde" } }
        else if s.status.is_admin { "Tüm sistem trafiği" } else { "Yönetici izni ister" };
    let power = col().w_full().items_center().gap(4.0)
        // The planet's room, whatever it measures.
        .child(el().size(150.0, 150.0).center().child(crate::space::planet(s, cx, 150.0)))
        .child(row().gap(6.0).items_center()
            .child(text("Sanal Adaptör (TUN)").font(theme::LABEL).color(theme::fg()))
            .child(text(sub).font(DIM).color(theme::muted())));

    let short = cx.window_height() < SIZE.1;
    let body = col().w_full().gap(9.0).px(16.0).pb(14.0)
        .child(power)
        .child(proxy_card(s))
        .child(rate_card(s))
        .child(switch_row(s, proxy))
        .child(message(s, waiting))
        .child(open_button(s));

    let page = col().w_full().h_full().child(head);
    let page = if short { page.child(body).scroll(rune::ScrollSpec::default()) } else { page.child(body.grow(1.0)) };
    el().key("mini").w_full().h_full().fill(theme::void()).border(1.0, theme::line()).clip_soft(0.0)
        .on_escape(close)
        .child(crate::space::sky(cx.window_size(), None))
        .child(page)
        // Turning TUN on without admin rights asks here, as in the panel.
        .children(crate::overlays::dialog(s, cx))
}

/// Whether the first answer may still be on its way: for the first moments the
/// flyout says so instead of flashing an error.
fn starting(cx: &Cx<S>) -> bool {
    let now = cx.wall_time();
    let until = OPENED.with_borrow_mut(|at| *at.get_or_insert(now)) + Duration::from_millis(1500);
    if now < until { cx.wake_at_wall_time(until) }
    now < until
}

fn card() -> El {
    col().w_full().px(12.0).py(9.0).radius(12.0).fill(theme::hull()).border(1.0, theme::line())
}

pub fn proxy_card(s: &S) -> El {
    let c = &s.status.config;
    let name = if c.active_proxy_uni.is_empty() { "Proxy seçilmedi" } else { &c.active_proxy_uni };
    let addr = if c.active_proxy_host.is_empty() { "—".into() } else { format!("{}:{}", c.active_proxy_host, c.active_proxy_port) };
    card().gap(2.0)
        .child(text(name).key("mini-uni").font(TextStyle::new(13.0, 600.0)).color(theme::fg()).truncate())
        .child(text(addr).key("mini-addr").font(DIM.mono()).color(theme::ion()).truncate())
}

pub fn rate_card(s: &S) -> El {
    let st = &s.status.stats;
    let rates: Vec<f32> = s.history.iter().rev().take(40).rev().map(|x| x.rate).collect();
    card().gap(5.0)
        .child(row().w_full().items_baseline().justify_between()
            .child(text(format!("{}/s", theme::fmt_bytes(s.rate()))).key("mini-rate")
                .font(TextStyle::new(16.0, 600.0).mono()).color(theme::aurora()))
            .child(text(format!("{} tünel · {}", st.active_connections, theme::fmt_bytes(st.bytes_transferred as f64)))
                .key("mini-session").font(DIM).color(theme::muted())))
        .child(canvas_with(move |size, _| chart(&rates, size)).label("Hız grafiği").w_full().h(40.0))
}

/// The last 40 samples, the newest at the right edge.
fn chart(rates: &[f32], [w, h]: [f32; 2]) -> Shape {
    if rates.len() < 2 { return Shape::new().line([0.0, h - 1.0], [w, h - 1.0], 1.0, LineCap::Butt, theme::line()) }
    let top = rates.iter().copied().fold(1024.0, f32::max);
    let step = w / 39.0;
    let from = (40 - rates.len()) as f32;
    let line: Vec<[f32; 2]> = rates.iter().enumerate()
        .map(|(i, r)| [(from + i as f32) * step, h - 2.0 - r / top * (h - 4.0)]).collect();
    let mut area = line.clone();
    area.push([w, h]);
    area.push([from * step, h]);
    Shape::new().fill(area, theme::aurora().alpha(0.14)).stroke(line, 1.75, theme::aurora())
}

/// The whole row is the switch.
fn switch_row(s: &S, on: bool) -> El {
    let enabled = s.busy.is_none();
    let knob = el().key("mini-sys/knob").size(18.0, 18.0).radius(9.0).fill(theme::fg()).absolute(if on { 20.0 } else { 2.0 }, 2.0);
    let track = el().size(40.0, 22.0).radius(11.0).child(knob)
        .fill(if on { theme::ion_deep() } else { theme::fg().alpha(0.14) });
    let r = row().key("mini-sys").role("switch").label("Sistem Proxy").checked(on)
        .w_full().items_center().gap(10.0).px(12.0).py(8.0).radius(12.0).fill(theme::hull()).border(1.0, theme::line())
        .motion(rune::tok::motion::SNAPPY).opacity(if enabled { 1.0 } else { 0.55 })
        .child(col().grow(1.0).min_w(0.0).gap(1.0)
            .child(text("Sistem Proxy").font(TextStyle::new(12.5, 600.0)).color(theme::fg()))
            .child(text("Tarayıcılar ve uygulamalar").font(DIM).color(theme::muted())))
        .child(track);
    if enabled { r.focusable(true).hover_brightness(1.2).on_press(S::toggle_sys_proxy) } else { r.disabled(true) }
}

fn message(s: &S, waiting: bool) -> El {
    let last = s.log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim_start_matches("> ");
    let (line, ink) = if waiting { ("", theme::muted()) }
        else if !s.online { ("Çekirdek yanıt vermiyor", theme::solar()) }
        else if last.starts_with("Hata") { (last, theme::giant()) }
        else { (last, theme::muted()) };
    // Two lines at most, sitting on the button.
    col().w_full().min_h(28.0).grow(1.0).justify_end()
        .child(text(line.to_owned()).key("mini-msg").font(DIM.lh(14.0)).color(ink).w_full().wrap().max_lines(2)
            .live_region(rune::LiveRegion::Polite))
}

fn open_button(s: &S) -> El {
    let enabled = s.busy.is_none();
    let b = row().key("mini-open").role("button").label("Detaylı Paneli Aç").w_full().h(38.0).center().gap(8.0).radius(12.0)
        .fill(theme::ion_deep()).border(1.0, theme::ion().alpha(0.55)).opacity(if enabled { 1.0 } else { 0.5 })
        .child(icon(&PANEL, 16.0).color(theme::fg()))
        .child(text("Detaylı Paneli Aç").font(TextStyle::new(13.0, 600.0)).color(theme::fg()));
    if enabled { b.focusable(true).hover_brightness(1.2).on_press(S::open_panel) } else { b.disabled(true) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Dialog, Window};
    use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};

    fn flyout(setup: impl FnOnce(&mut S) + 'static) -> Runtime<S> {
        let init = move || { let mut s = S::new(Window::Mini, None); setup(&mut s); s };
        let app = App::new(AppSpec::new("t", SIZE, || unreachable!(), view)).init(init);
        let mut rt = window(app).headless_runtime(SIZE, Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn closing(rt: &mut Runtime<S>) -> bool { rt.take_shell_request() == Some(rune::Shell::Close) }

    fn escape(rt: &mut Runtime<S>) {
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn escape_closes_the_dialog_first_and_then_the_flyout() {
        let mut rt = flyout(|s| { s.demo(); s.dialog = Dialog::Elevate });
        escape(&mut rt);
        assert!(rt.state.dialog == Dialog::None);
        assert!(!closing(&mut rt));
        for _ in 0..60 { rt.frame(1.0 / 60.0); }
        escape(&mut rt);
        assert!(closing(&mut rt));
    }

    #[test]
    fn it_closes_on_blur_only_after_it_had_the_focus() {
        let mut rt = flyout(S::demo);
        for (focused, closes) in [(false, false), (true, false), (true, false), (false, true)] {
            rt.window_focus(focused);
            rt.frame(1.0 / 60.0);
            assert_eq!(closing(&mut rt), closes);
        }
    }

    #[test]
    fn it_reports_a_silent_core_after_a_moment() {
        let mut rt = flyout(|_| {});
        let text = |rt: &Runtime<S>| rt.accessibility_json().to_string();
        assert!(text(&rt).contains("Bağlanıyor") && !text(&rt).contains("Çekirdek"));
        rt.set_wall_time(SystemTime::now() + Duration::from_secs(3));
        for _ in 0..200 { rt.frame(1.0 / 60.0); }
        assert!(text(&rt).contains("Çekirdek yanıt vermiyor"));
    }

    #[test]
    fn it_sits_above_the_taskbar_at_every_scale() {
        assert_eq!(place(((0, 0), (1920, 1032)), 1.0), ((1548, 480), 540.0));
        assert_eq!(place(((0, 0), (2560, 1528)), 1.5), ((2002, 700), 540.0));
        assert_eq!(place(((-1920, 40), (1920, 1040)), 1.0), ((-372, 528), 540.0));
        // 1366x768 at 150 %: shorter than usual, still inside.
        let ((_, y), h) = place(((0, 0), (1366, 696)), 1.5);
        assert_eq!((y, h), (18, 440.0));
    }
}
