//! Pure timeline and GPUI renderer for Big Picture's full-screen game launch
//! splash.

pub mod motion;
pub mod render;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{Bounds, Pixels};

/// Where a logo was last laid out, in window coordinates: the game page notes
/// its header logo here so the splash can glide it from there.
pub type LogoSpot = Rc<Cell<Option<Bounds<Pixels>>>>;
