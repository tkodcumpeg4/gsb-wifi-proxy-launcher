//! gsb-panel: the desktop window. The Go control plane starts it
//! (control/panel_rune.go).
//!
//!   gsb-panel [--mini] [--api 127.0.0.1:8765]
//!
//! `--snap out.png --scene list` (Rune's own flags) renders without a window;
//! add `--phone` for the Android screens (`--scene phone`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

fn main() { gsb_panel::desktop() }
