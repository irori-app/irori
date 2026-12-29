//! Timeline, focus handoff and renderer for Big Picture's game launch splash.

mod bonfire;
mod effects;
pub mod handoff;
pub mod motion;
mod progress;
pub mod render;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{Bounds, Pixels};

/// Where a logo was last laid out, in window coordinates: the game page notes
/// its header logo here so the splash can glide it from there.
pub type LogoSpot = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Match the game header's artwork bucket when carrying its logo into play.
pub const HEADER_LOGO_WIDTH: f32 = 26.0;
