//! The space theme: colours, type and the few widgets every screen shares.
//! Deep-space navy, ion violet for actions, aurora green for "live", and a
//! solar amber / red-giant red for warnings and errors.

use rune::tok::{TextStyle, motion};
use rune::{Color, El, col, el, row, text};

use crate::state::S;

pub fn void() -> Color { Color::srgb(0x05060f) }
pub fn hull() -> Color { Color::srgba(0x10142ccc) }
pub fn hull_hi() -> Color { Color::srgba(0xffffff12) }
pub fn line() -> Color { Color::srgba(0x9fb0ff24) }
pub fn fg() -> Color { Color::srgb(0xeef2ff) }
pub fn fg2() -> Color { Color::srgb(0xc3cdf0) }
pub fn muted() -> Color { Color::srgb(0x9aa6cc) }
pub fn ion() -> Color { Color::srgb(0xa78bfa) }
pub fn ion_deep() -> Color { Color::srgb(0x6d4df2) }
pub fn aurora() -> Color { Color::srgb(0x2ee59d) }
pub fn solar() -> Color { Color::srgb(0xf8c870) }
pub fn giant() -> Color { Color::srgb(0xff6b70) }

pub const H1: TextStyle = TextStyle::new(20.0, 700.0);
pub const H2: TextStyle = TextStyle::new(14.0, 600.0);
pub const BODY: TextStyle = TextStyle::new(13.0, 400.0);
pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0);
pub const LABEL: TextStyle = TextStyle::new(12.0, 600.0);

#[derive(Clone, Copy, PartialEq)]
pub enum Tone { Ok, Warn, Err, Info }

impl Tone {
    pub fn color(self) -> Color {
        match self { Tone::Ok => aurora(), Tone::Warn => solar(), Tone::Err => giant(), Tone::Info => ion() }
    }
}

/// A translucent hull panel; the stars shine through.
pub fn card() -> El {
    col().padding(16.0).gap(12.0).radius(16.0).fill(hull()).border(1.0, line())
}

pub fn badge(tone: Tone, label: impl Into<String>) -> El {
    let c = tone.color();
    row().h(22.0).px(9.0).items_center().radius(11.0).fill(c.alpha(0.14)).border(1.0, c.alpha(0.3))
        .child(text(label.into()).font(LABEL).color(c))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Primary, Plain, Danger }

/// Buttons need a unique `key`. `on` runs on click, Enter and Space.
pub fn button(key: &str, label: impl Into<String>, kind: Kind, enabled: bool, on: impl Fn(&mut S) + 'static) -> El {
    let label = label.into();
    let (fill, ink, edge) = match kind {
        Kind::Primary => (ion_deep(), fg(), ion().alpha(0.55)),
        Kind::Plain => (hull_hi(), fg2(), line()),
        Kind::Danger => (giant().alpha(0.16), giant(), giant().alpha(0.35)),
    };
    let b = el().key(key).role("button").label(label.clone()).h(36.0).px(14.0).center().radius(10.0)
        .fill(fill).border(1.0, edge).opacity(if enabled { 1.0 } else { 0.5 }).motion(motion::SNAPPY)
        .child(text(label).font(LABEL).color(ink));
    // Still focusable while disabled, so a keyboard user keeps their place
    // when a request starts.
    let b = b.focusable(true).focus_ring(2.0, 2.0, ion());
    if enabled { b.hover_brightness(1.2).on_press(on) } else { b.aria_disabled(true) }
}

pub fn switch(key: &str, label: &str, on: bool, f: impl Fn(&mut S) + 'static) -> El {
    let knob = el().key(format!("{key}/knob")).size(18.0, 18.0).radius(9.0).fill(fg())
        .absolute(if on { 20.0 } else { 2.0 }, 2.0);
    el().key(key).role("switch").label(label).checked(on).focusable(true).focus_ring(2.0, 2.0, ion()).size(40.0, 22.0).radius(11.0)
        .fill(if on { ion_deep() } else { Color::srgba(0xffffff24) }).motion(motion::SNAPPY).on_press(f).child(knob)
}

pub fn fmt_bytes(n: f64) -> String {
    match n {
        n if n < 1024.0 => format!("{n:.0} B"),
        n if n < 1048576.0 => format!("{:.1} KB", n / 1024.0),
        n if n < 1073741824.0 => format!("{:.1} MB", n / 1048576.0),
        n => format!("{:.2} GB", n / 1073741824.0),
    }
}
