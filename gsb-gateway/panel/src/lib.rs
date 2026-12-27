//! GSB Gateway's native screens, drawn with Rune: the desktop panel and tray
//! flyout (`desktop`, the gsb-panel binary) and the Android app (`phone`,
//! loaded through the `mobile` crate). All of them talk to the Go control
//! plane over its local API.
#![forbid(unsafe_code)]

mod api;
mod mini;
mod overlays;
mod paint;
pub mod phone;
mod sidebar;
mod space;
pub mod state;
mod tabs;
mod theme;

use std::time::Duration;

use rune::{App, AppSpec, Cx, El, Titlebar, col, el, row};
use state::{Dialog, S, Tab, Window};

const PANEL: (f32, f32) = (1180.0, 820.0);
const MINI: (f32, f32) = (360.0, 540.0);
const PHONE: (f32, f32) = (360.0, 780.0);

fn view(s: &S, cx: &mut Cx<S>) -> El {
    match s.window {
        Window::Mini => return mini::view(s, cx),
        Window::Phone => return phone::view(s, cx),
        Window::Panel => {}
    }
    let body = row().w_full().grow(1.0).min_h(0.0).gap(18.0).px(22.0).pb(22.0)
        .child(sidebar::view(s, cx))
        .child(tabs::view(s, cx));
    el().w_full().h_full().fill(theme::void())
        .child(space::sky(cx.window_size(), None))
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
    ("phone", |s| phone::scene(s, phone::Page::Home)),
    ("phone-off", |s| { phone::scene(s, phone::Page::Home); s.status.tun.running = false; s.status.tun.last_error = "VPN izni verilmedi".into() }),
    ("phone-start", |s| { s.window = Window::Phone; s.dialog = Dialog::None }),
    ("phone-notice", |s| { phone::scene(s, phone::Page::Home); s.dialog = Dialog::Intro }),
    ("phone-login", |s| phone::scene(s, phone::Page::Settings)),
    ("phone-net", |s| { phone::scene(s, phone::Page::Settings); s.tab = Tab::Net }),
    ("phone-list", |s| { phone::scene(s, phone::Page::Settings); s.tab = Tab::List }),
    ("phone-relay", |s| { phone::scene(s, phone::Page::Settings); s.tab = Tab::Relay }),
    ("phone-apps", |s| phone::scene(s, phone::Page::Apps)),
    ("phone-import", |s| phone::scene(s, phone::Page::Import)),
];

/// The gsb-panel binary. `--phone` only previews the Android screens.
pub fn desktop() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mini = args.iter().any(|a| a == "--mini");
    let api = args.iter().position(|a| a == "--api").and_then(|i| args.get(i + 1)).map_or("127.0.0.1:8765", String::as_str);
    let Ok(addr) = api.parse() else {
        eprintln!("--api IP:port olmalı: {api}");
        std::process::exit(2);
    };
    let phone = args.iter().any(|a| a == "--phone");
    let window = if mini { Window::Mini } else if phone { Window::Phone } else { Window::Panel };
    // Rune parses the rest (--snap, --scene, --tree, ...).
    let mut skip = false;
    let rest = args.into_iter().filter(move |a| {
        if std::mem::take(&mut skip) { return false }
        skip = a == "--api";
        !skip && a != "--mini" && a != "--phone"
    });

    let mut spec = AppSpec::new(if mini { "GSB Proxy" } else { "GSB Proxy Kontrol Paneli" }, if mini { MINI } else if phone { PHONE } else { PANEL }, || unreachable!(), view);
    spec.min_size = (window == Window::Panel).then_some((900.0, 640.0));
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
