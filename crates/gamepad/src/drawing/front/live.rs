//! One transparent sprite sheet per family and theme. Only the clipped
//! rectangle and position of each sprite change with a telemetry sample.

use super::{Shape, angle, engrave, outline, thumb};
use crate::{
    bindings::CALIBRATION_ORDER,
    input::PadButton::{self, *},
    telemetry::button_bit,
};
use std::fmt::{self, Write as _};

const CELL: (u32, u32) = (160, 96);
const COLS: u32 = 5;
const ROWS: u32 = (CALIBRATION_ORDER.len() as u32).div_ceil(COLS);

/// A single control's source rectangle in the sheet and destination relative
/// to the control centre. All values use the 640-unit front artwork grid.
#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub source: (f32, f32),
    pub offset: (f32, f32),
    pub size: (f32, f32),
}

impl Sprite {
    pub const SHEET: (u32, u32) = (COLS * CELL.0, ROWS * CELL.1);

    fn centre(button: PadButton) -> (u32, u32) {
        let i = button_bit(button).trailing_zeros();
        (
            (i % COLS) * CELL.0 + CELL.0 / 2,
            (i / COLS) * CELL.1 + CELL.1 / 2,
        )
    }

    pub fn for_button(shape: Shape, button: PadButton) -> Self {
        let (x, y) = Self::centre(button);
        let (left, top, w, h) = match button {
            LeftTrigger | RightTrigger if shape == Shape::Offset => (-44., -14., 89., 31.),
            LeftTrigger | RightTrigger if shape == Shape::PlayStation => (-42., -15., 84., 36.),
            LeftTrigger | RightTrigger if shape == Shape::Nintendo => (-48., -15., 96., 38.),
            LeftTrigger | RightTrigger => (-45., -18., 90., 33.),
            LeftShoulder | RightShoulder => (-78., -24., 156., 56.),
            LeftStickClick | RightStickClick => (-44., -44., 88., 88.),
            _ => (-32., -32., 64., 64.),
        };
        Self {
            source: (x as f32 + left, y as f32 + top),
            offset: (left, top),
            size: (w, h),
        }
    }
}

/// Pressed keycaps and movable thumbsticks. The sheet is independent of
/// button state, including simultaneous presses and both trigger levels.
pub fn live_controls_svg(shape: Shape, fill: &str, ink: &str) -> String {
    let (w, h) = Sprite::SHEET;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#
    );
    if let Err(error) = controls(&mut out, shape, fill, ink) {
        tracing::warn!(%error, "could not draw controller inputs");
    }
    out.push_str("</svg>");
    out
}

fn controls(out: &mut String, shape: Shape, fill: &str, ink: &str) -> fmt::Result {
    for button in CALIBRATION_ORDER {
        let (x, y) = Sprite::centre(button);
        let angle = angle(button);
        write!(out, r#"<g transform="translate({x} {y}) rotate({angle})">"#)?;
        if matches!(button, LeftStickClick | RightStickClick) {
            thumb(out);
        } else if matches!(
            button,
            LeftTrigger | RightTrigger | LeftShoulder | RightShoulder
        ) {
            // A translucent face and a brighter rim preserve the engraving
            // underneath, even with the trigger held at half travel.
            write!(
                out,
                r#"<g fill="{fill}" fill-opacity=".38" stroke="{fill}" stroke-width="3.5" stroke-linejoin="round">"#
            )?;
            outline(out, shape, button)?;
            out.push_str("</g>");
        } else {
            write!(
                out,
                r#"<g fill="{fill}" fill-opacity=".91" stroke="{fill}" stroke-width="2" stroke-linejoin="round">"#
            )?;
            outline(out, shape, button)?;
            out.push_str("</g>");
            engrave(out, shape, button, Some(ink))?;
        }
        out.push_str("</g>");
    }
    Ok(())
}
