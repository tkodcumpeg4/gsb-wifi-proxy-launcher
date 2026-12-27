//! Left column: planet power button, system proxy, telemetry, log.
use rune::tok::{Family, TextStyle};
use rune::{Color, Cx, El, ShapeGradient as Gradient, LineCap, ScrollSpec, Shape, canvas, col, el, row, spacer, text};

use crate::space;
use crate::state::{S, Sample};
use crate::theme::{self, H2, Kind, SMALL, Tone, badge, button, card, fmt_bytes};

const WIDTH: f32 = 300.0;
const PAD: f32 = 16.0;
/// Width inside a card.
const INNER: f32 = WIDTH - 2.0 * PAD;
const SLOTS: usize = 60;
const FIGURE: TextStyle = TextStyle::new(20.0, 700.0).features("'tnum' 1");
const MONO: TextStyle = TextStyle::new(11.5, 400.0).family(Family::SystemMono).lh(17.0);

pub fn view(s: &S, cx: &mut Cx<S>) -> El {
    col().key("sidebar").w(WIDTH).h_full().min_h(0.0).gap(14.0).scroll(ScrollSpec::default())
        .child(power(s, cx)).child(telemetry(s)).child(log(s))
}

fn head(title: &str, end: El) -> El {
    row().w_full().min_h(22.0).items_center().gap(8.0).child(text(title).font(H2).color(theme::fg())).child(spacer()).child(end)
}

fn power(s: &S, cx: &mut Cx<S>) -> El {
    let (tun, proxy_on) = (&s.status.tun, s.status.sys_proxy.enabled);
    let failed = !tun.last_error.is_empty();
    let (tone, label) = if !s.online { (Tone::Err, "Çekirdek yanıt vermiyor".to_owned()) }
        else if tun.starting { (Tone::Info, "Başlatılıyor".into()) }
        else if tun.running {
            let mb = (tun.tx_bytes + tun.rx_bytes) as f64 / 1048576.0;
            (Tone::Ok, format!("Açık · TCP+{} · {mb:.0} MB", if tun.udp { "UDP" } else { "DNS" }))
        } else { (if failed { Tone::Err } else { Tone::Warn }, "Kapalı".into()) };
    let error = (s.online && !tun.running && !tun.starting && failed).then(|| {
        text(tun.last_error.as_str()).key("tun-error").font(SMALL).color(theme::giant()).wrap_anywhere().w_full().selectable(true)
    });
    let (caption, kind) = if proxy_on { ("Sistem Proxy: Kapat", Kind::Danger) } else { ("Sistem Proxy: Aç", Kind::Plain) };
    let state = if !s.online { badge(Tone::Err, "Bilinmiyor") } else if proxy_on { badge(Tone::Ok, "Açık") } else { badge(Tone::Warn, "Kapalı") };

    card().key("power").w_full()
        .child(col().w_full().items_center().gap(10.0).child(space::planet(s, cx, 202.0)).child(badge(tone, label)))
        .children(error)
        .child(head("Sistem Proxy", state))
        .child(button("sys-proxy", caption, kind, s.online && s.busy.is_none(), |s| s.toggle_sys_proxy()).w_full())
}

fn telemetry(s: &S) -> El {
    let shield = s.status.config.warp_shield_enabled;
    let state = if !s.online { badge(Tone::Err, "Veri yok") } else if shield { badge(Tone::Ok, "Aktif") } else { badge(Tone::Warn, "Kapalı") };
    let (now, tunnels) = if s.online { (format!("{}/s", fmt_bytes(s.rate())), s.status.stats.active_connections.to_string()) } else { ("–".to_owned(), "–".to_owned()) };
    let label = format!("Telemetri: {now}, {tunnels} aktif tünel. {}", if s.show_metrics { "Grafiği göster" } else { "Sayaçları göster" });
    let body = if s.show_metrics { metrics(s, shield) } else { live(s, now, &tunnels) };
    card().key("telemetry").w_full().role("button").label(label).focusable(true)
        .focus_ring(2.0, -2.0, theme::ion()).hover_border(theme::ion().alpha(0.5))
        .on_press(|s: &mut S| s.show_metrics = !s.show_metrics)
        .child(head("Telemetri", state)).child(body)
}

/// Both faces of the card are this tall, so flipping it moves nothing.
const FACE: f32 = 128.0;

fn live(s: &S, now: String, tunnels: &str) -> El {
    let key = |c: Color, name: &str| row().items_center().gap(6.0)
        .child(el().size(12.0, 3.0).radius(1.5).fill(c)).child(text(name).font(SMALL).color(theme::muted()));
    col().w_full().h(FACE).gap(8.0)
        .child(row().w_full().items_center().child(text(now).font(FIGURE).color(theme::fg())).child(spacer())
            .child(text(format!("{tunnels} aktif tünel")).font(SMALL).color(theme::fg2())))
        .child(chart(&s.history, INNER, 72.0))
        .child(row().w_full().gap(16.0).child(key(theme::aurora(), "Hız")).child(key(theme::ion(), "Tünel")))
}

/// The two lines have their own scales: they show shape over time, the figures
/// above carry the values.
fn chart<'a>(history: impl IntoIterator<Item = &'a Sample>, w: f32, h: f32) -> El {
    let data: Vec<Sample> = history.into_iter().copied().collect();
    let data = &data[data.len().saturating_sub(SLOTS)..];
    let line = |v: fn(&Sample) -> f32| -> Vec<[f32; 2]> {
        let top = data.iter().map(v).fold(1.0_f32, f32::max);
        let first = SLOTS - data.len();
        data.iter().enumerate().map(|(i, p)| [(first + i) as f32 * w / (SLOTS - 1) as f32, h - 2.0 - (v(p) / top).max(0.0) * (h - 8.0)]).collect()
    };
    let mut shape = Shape::new();
    for i in 0..=2 {
        let y = 0.5 + ((h - 1.0) * i as f32 / 2.0).round();
        shape = shape.line([0.0, y], [w, y], 1.0, LineCap::Butt, theme::line().alpha(if i == 2 { 0.16 } else { 0.07 }));
    }
    let (rate, conns) = (line(|p| p.rate), line(|p| p.conns));
    if let ([first, _, ..], Some(last)) = (rate.as_slice(), rate.last()) {
        let mut area = rate.clone();
        area.extend([[last[0], h], [first[0], h]]);
        shape = shape
            .fill_gradient(area, Gradient::linear([0.0, 0.0], [0.0, h], [(0.0, theme::aurora().alpha(0.32)), (1.0, theme::aurora().alpha(0.0))]))
            .stroke(conns, 1.5, theme::ion())
            .stroke(rate, 1.75, theme::aurora());
    }
    canvas(shape).size(w, h).label("Son 60 ölçümde hız ve tünel sayısı")
}

fn metrics(s: &S, shield: bool) -> El {
    let st = &s.status.stats;
    let cell = |name: &str, value: String| col().grow(1.0).min_w(0.0).gap(1.0)
        .child(text(name).font(SMALL).color(theme::muted()).truncate())
        .child(text(value).font(TextStyle::new(14.0, 600.0).features("'tnum' 1")).color(theme::fg()).truncate());
    let pair = |a: El, b: El| row().w_full().gap(12.0).child(a).child(b);
    let mode = if shield { ("WARP-Shield", "Soket havuzu · DoH") } else { ("Standart", "Doğrudan") };
    let mode = col().grow(1.0).min_w(0.0).gap(1.0)
        .child(text(mode.0).font(SMALL).color(if shield { theme::aurora() } else { theme::muted() }).truncate())
        .child(text(mode.1).font(SMALL).color(theme::fg()).truncate());
    col().w_full().h(FACE).gap(10.0)
        .child(pair(cell("Hazır Soket", st.pooled_hits.to_string()), cell("Aktif Tünel", st.active_connections.to_string())))
        .child(pair(cell("İstek", st.anonymized_connects.to_string()), cell("Oturum", fmt_bytes(st.bytes_transferred as f64))))
        .child(pair(cell("Toplam", fmt_bytes(st.total_bytes as f64)), mode))
}

fn log(s: &S) -> El {
    let ip = &s.status.stats.last_8888_check.exit_ip;
    let ip = if ip.is_empty() { "-" } else { ip };
    card().key("log").w_full().grow(1.0).min_h(140.0).gap(8.0)
        .child(col().w_full().gap(2.0)
            .child(text("Bağlantı Günlüğü").font(H2).color(theme::fg()))
            .child(text(format!("Çıkış IP: {ip}")).font(SMALL).color(theme::muted()).truncate()))
        .child(col().key("log-view").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default())
            .child(text(s.log.as_str()).key("log-text").font(MONO).color(theme::fg2()).wrap_anywhere().w_full().selectable(true)))
}
