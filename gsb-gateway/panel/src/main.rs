//! gsb-panel: GSB Gateway's native window, drawn with Rune. The Go control
//! plane starts it (control/panel_rune.go) and it talks back over the local API.
//!
//!   gsb-panel [--mini] [--api 127.0.0.1:8765]
//!
//! `--snap out.png --scene list` (Rune's own flags) renders without a window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod api;
mod mini;
mod overlays;
mod sidebar;
mod space;
mod state;
mod tabs;
mod theme;

use std::time::Duration;

use rune::{App, AppSpec, Cx, El, Titlebar, col, el, row};
use state::{Dialog, S, Tab, Window};

const PANEL: (f32, f32) = (1180.0, 820.0);
const MINI: (f32, f32) = (360.0, 540.0);

fn view(s: &S, cx: &mut Cx<S>) -> El {
    if s.window == Window::Mini { return mini::view(s, cx) }
    let body = row().w_full().grow(1.0).min_h(0.0).gap(18.0).px(22.0).pb(22.0)
        .child(sidebar::view(s, cx))
        .child(tabs::view(s, cx));
    el().w_full().h_full().fill(theme::void())
        .child(space::sky(cx.window_size()))
        .child(col().w_full().h_full().child(overlays::header(s, cx)).child(body))
        .children(overlays::dialog(s, cx))
}

const SCENES: &[(&str, fn(&mut S))] = &[
    ("login", |s| s.demo()),
    ("net", |s| { s.demo(); s.tab = Tab::Net }),
    ("list", |s| { s.demo(); s.tab = Tab::List }),
    ("relay", |s| { s.demo(); s.tab = Tab::Relay }),
    ("metrics", |s| { s.demo(); s.show_metrics = true }),
    ("off", |s| { s.demo(); s.status.tun.running = false; s.status.sys_proxy.enabled = false; s.status.wifi.connected = false }),
    ("offline", |s| { s.dialog = Dialog::None }),
    ("intro", |s| { s.demo(); s.dialog = Dialog::Intro }),
    ("elevate", |s| { s.demo(); s.dialog = Dialog::Elevate }),
    ("transfer", |s| { s.demo(); s.dialog = Dialog::Transfer; s.transfer.pin = "482915".into(); s.transfer.expires = u64::MAX }),
    ("mini", |s| { s.window = Window::Mini; s.demo() }),
    ("mini-off", |s| { s.window = Window::Mini; s.demo(); s.status.tun.running = false; s.status.sys_proxy.enabled = false }),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mini = args.iter().any(|a| a == "--mini");
    let api = args.iter().position(|a| a == "--api").and_then(|i| args.get(i + 1)).map_or("127.0.0.1:8765", String::as_str);
    let Ok(addr) = api.parse() else {
        eprintln!("--api IP:port olmalı: {api}");
        std::process::exit(2);
    };
    let window = if mini { Window::Mini } else { Window::Panel };
    // Rune parses the rest (--snap, --scene, --tree, ...).
    let mut skip = false;
    let rest = args.into_iter().filter(move |a| {
        if std::mem::take(&mut skip) { return false }
        skip = a == "--api";
        !skip && a != "--mini"
    });

    let mut spec = AppSpec::new(if mini { "GSB Proxy" } else { "GSB Proxy Kontrol Paneli" }, if mini { MINI } else { PANEL }, || unreachable!(), view);
    spec.min_size = (!mini).then_some((900.0, 640.0));
    spec.scenes = SCENES;
    let app = App::new(spec).args(rest);
    let handle = app.handle();
    let h = handle.clone();
    let app = app.init(move || { let mut s = S::new(window, Some(api::Api(addr))); s.handle = Some(h); s });
    let app = if mini { mini::window(app) } else { app.titlebar(Titlebar::new(44.0).controls(false)).centered() };
    app.on_ready(move |_| {
        let h = handle.clone();
        // The old panel's pace: 3 s, 2 s for the flyout.
        std::thread::spawn(move || loop {
            h.update(|s, _| s.refresh());
            std::thread::sleep(Duration::from_secs(if mini { 2 } else { 3 }));
        });
    }).run();
}
