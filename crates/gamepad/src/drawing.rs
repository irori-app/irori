//! A controller drawn as the family in hand: an Xbox Series pad (also used
//! for Steam Deck and other controllers), a PS5 DualSense pad, or a Nintendo
//! Switch Pro Controller, whose sticks, D-pad, and touchpad sit where theirs do.
//!
//! The drawing is a studio-lit SVG made from the theme's colours, with the parts
//! a screen uses softly lit and the hovered or active part(s) highlighted and
//! ringed. GPUI rasterizes it at its intrinsic size. It holds no text, so no
//! fonts are loaded for it: labels go over it at [`spot`] (or [`label_spot`]
//! for compact pills), as fractions of the drawing's size.

mod front;

use super::input::{ControllerKind, PadButton};

/// Width of the front drawing, in its own units.
pub const WIDTH: f32 = 1000.0;
/// Height of the front drawing, in its own units (includes sculpted LT/RT triggers).
pub const HEIGHT: f32 = 674.0;
/// Vertical shift applied to the body and bumpers to make room for sculpted LT/RT triggers above LB/RB.
pub(super) const BODY_Y_SHIFT: f32 = 34.0;
/// Size GPUI rasterizes the front drawing at, in pixels: crisp at 2x HiDPI while
/// keeping software SVG rasterization fast.
pub(super) const RASTER: (u32, u32) = (640, 431);

/// Where the parts of a family's controllers sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Left stick above the D-pad (Xbox Series, Steam Deck, most others).
    Offset,
    /// D-pad and face buttons above symmetrical sticks, a DualSense touchpad between.
    PlayStation,
    /// Nintendo Switch Pro Controller layout with parted matte grips and Home/Capture cluster.
    Nintendo,
    /// Valve Steam Controller layout with dual upper circular touchpads, lower-left stick, and lower-right ABXY cluster.
    SteamController,
}

impl Shape {
    pub fn of(kind: ControllerKind) -> Shape {
        match kind {
            ControllerKind::PlayStation4 | ControllerKind::PlayStation5 => Shape::PlayStation,
            ControllerKind::Nintendo => Shape::Nintendo,
            ControllerKind::SteamController => Shape::SteamController,
            _ => Shape::Offset,
        }
    }
}

/// A part of the drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Button(PadButton),
    LeftStick,
    RightStick,
}

/// Distance of each face button from the middle of the four.
const FACE: f32 = 62.0;
pub(super) const FACE_R: f32 = 34.0;
pub(super) const STICK_R: f32 = 50.0;

pub(super) fn centres(shape: Shape) -> Centres {
    let shift = BODY_Y_SHIFT;
    match shape {
        Shape::PlayStation => Centres {
            dpad: (268.0, 252.0 + shift),
            face: (732.0, 252.0 + shift),
            left_stick: (382.0, 386.0 + shift),
            right_stick: (618.0, 386.0 + shift),
            select: (332.0, 168.0 + shift),
            start: (668.0, 168.0 + shift),
            guide: (500.0, 368.0 + shift),
        },
        Shape::Nintendo => Centres {
            dpad: (384.0, 378.0 + shift),
            face: (722.0, 244.0 + shift),
            left_stick: (278.0, 244.0 + shift),
            right_stick: (616.0, 378.0 + shift),
            select: (418.0, 188.0 + shift),
            start: (582.0, 188.0 + shift),
            guide: (556.0, 258.0 + shift),
        },
        Shape::Offset => Centres {
            dpad: (384.0, 384.0 + shift),
            face: (722.0, 250.0 + shift),
            left_stick: (278.0, 250.0 + shift),
            right_stick: (616.0, 384.0 + shift),
            select: (418.0, 258.0 + shift),
            start: (582.0, 258.0 + shift),
            guide: (500.0, 178.0 + shift),
        },
        Shape::SteamController => Centres {
            dpad: (266.0, 248.0 + shift),
            face: (622.0, 412.0 + shift),
            left_stick: (378.0, 398.0 + shift),
            right_stick: (734.0, 248.0 + shift),
            select: (424.0, 224.0 + shift),
            start: (576.0, 224.0 + shift),
            guide: (500.0, 224.0 + shift),
        },
    }
}

pub(super) struct Centres {
    pub dpad: (f32, f32),
    pub face: (f32, f32),
    pub left_stick: (f32, f32),
    pub right_stick: (f32, f32),
    pub select: (f32, f32),
    pub start: (f32, f32),
    pub guide: (f32, f32),
}

/// The middle of `part`, in the drawing's units.
pub fn centre(shape: Shape, part: Part) -> (f32, f32) {
    let c = centres(shape);
    let (fx, fy) = c.face;
    let (dx, dy) = c.dpad;
    match part {
        Part::LeftStick => c.left_stick,
        Part::RightStick => c.right_stick,
        Part::Button(button) => match button {
            PadButton::South => (fx, fy + FACE),
            PadButton::East => (fx + FACE, fy),
            PadButton::West => (fx - FACE, fy),
            PadButton::North => (fx, fy - FACE),
            PadButton::LeftShoulder => (260.0, 120.0),
            PadButton::RightShoulder => (740.0, 120.0),
            PadButton::LeftTrigger => (262.0, 62.0),
            PadButton::RightTrigger => (738.0, 62.0),
            PadButton::LeftStickClick => c.left_stick,
            PadButton::RightStickClick => c.right_stick,
            PadButton::Select => c.select,
            PadButton::Start => c.start,
            PadButton::Guide => c.guide,
            PadButton::DPadUp => (dx, dy - 42.0),
            PadButton::DPadDown => (dx, dy + 42.0),
            PadButton::DPadLeft => (dx - 42.0, dy),
            PadButton::DPadRight => (dx + 42.0, dy),
        },
    }
}

/// Where `part` sits, as fractions of the drawing's width and height.
pub fn spot(shape: Shape, part: Part) -> (f32, f32) {
    let (x, y) = centre(shape, part);
    (x / WIDTH, y / HEIGHT)
}

/// Where a text label for `part` goes, as fractions of the drawing's width and
/// height. Compact system pills (`Select`, `Start`, `Guide`) place their text
/// neatly underneath so names like "Options" or "View" never overflow the pill.
pub fn label_spot(shape: Shape, part: Part) -> (f32, f32) {
    let (mut x, mut y) = centre(shape, part);
    match (shape, part) {
        (Shape::PlayStation, Part::Button(PadButton::Select)) => {
            x += 26.0;
            y += 26.0;
        }
        (Shape::PlayStation, Part::Button(PadButton::Start)) => {
            x -= 26.0;
            y += 26.0;
        }
        (Shape::Nintendo, Part::Button(PadButton::Select | PadButton::Start)) => y += 36.0,
        (_, Part::Button(PadButton::Select | PadButton::Start)) => y += 38.0,
        (Shape::Nintendo, Part::Button(PadButton::Guide)) => y += 44.0,
        (_, Part::Button(PadButton::Guide)) => y += 48.0,
        _ => {}
    }
    (x / WIDTH, y / HEIGHT)
}

/// Colours of the drawing, `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Colours {
    pub body: String,
    pub outline: String,
    pub part: String,
    /// Soft tint for mapped parts at rest.
    pub lit: String,
    /// Accent border for mapped parts at rest.
    pub lit_stroke: String,
    /// Vivid fill for hovered, selected, or held chord parts.
    pub active: String,
    /// Focus halo ring drawn around active parts.
    pub ring: String,
}

/// Thumbstick well radius as fractions of the front drawing's `(width, height)`.
pub fn stick_radius_fraction() -> (f32, f32) {
    (STICK_R / WIDTH, STICK_R / HEIGHT)
}

/// Static base front-view controller SVG without dynamic highlights baked in,
/// suitable for caching once per `(Shape, Colours)` while rendering active
/// button halos, live trigger fills, and live sticks as GPU-composited overlays.
pub fn svg_base(shape: Shape, colours: &Colours) -> String {
    front::render(shape, colours, &[], &[], false)
}

pub(super) fn is_dpad(part: Part) -> bool {
    matches!(
        part,
        Part::Button(
            PadButton::DPadUp | PadButton::DPadDown | PadButton::DPadLeft | PadButton::DPadRight
        )
    )
}

/// The drawing of a `shape` controller with `lit` parts softly highlighted,
/// `active` parts vividly highlighted with a halo ring, and an optional `+`
/// chord indicator on `Guide` when `chord_guide` is true.
pub fn svg(
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
) -> String {
    front::render(shape, colours, lit, active, chord_guide)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [Part; 17] = [
        Part::Button(PadButton::South),
        Part::Button(PadButton::East),
        Part::Button(PadButton::West),
        Part::Button(PadButton::North),
        Part::Button(PadButton::LeftShoulder),
        Part::Button(PadButton::RightShoulder),
        Part::Button(PadButton::LeftTrigger),
        Part::Button(PadButton::RightTrigger),
        Part::Button(PadButton::Start),
        Part::Button(PadButton::Select),
        Part::Button(PadButton::Guide),
        Part::Button(PadButton::DPadUp),
        Part::Button(PadButton::DPadDown),
        Part::Button(PadButton::DPadLeft),
        Part::Button(PadButton::DPadRight),
        Part::LeftStick,
        Part::RightStick,
    ];

    fn sample_colours() -> Colours {
        Colours {
            body: "#202020".into(),
            outline: "#404040".into(),
            part: "#303030".into(),
            lit: "#334466".into(),
            lit_stroke: "#6688cc".into(),
            active: "#3366ff".into(),
            ring: "#ffcc00".into(),
        }
    }

    #[test]
    fn labels_sit_inside_the_drawing_and_apart() {
        for shape in [
            Shape::Offset,
            Shape::PlayStation,
            Shape::Nintendo,
            Shape::SteamController,
        ] {
            for (i, a) in PARTS.iter().enumerate() {
                let (x, y) = spot(shape, *a);
                let (lx, ly) = label_spot(shape, *a);
                assert!(
                    (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y),
                    "{a:?}"
                );
                assert!(
                    (0.0..=1.0).contains(&lx) && (0.0..=1.0).contains(&ly),
                    "{a:?}"
                );
                for b in &PARTS[i + 1..] {
                    let (ax, ay) = centre(shape, *a);
                    let (bx, by) = centre(shape, *b);
                    let apart = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
                    assert!(apart >= 40.0, "{shape:?}: {a:?} and {b:?} overlap");
                }
            }
        }
    }

    #[test]
    fn the_drawing_lights_active_parts_left_stick_and_guide_chord() {
        let colours = sample_colours();
        let plain = svg(Shape::Offset, &colours, &[], &[], false);
        assert!(plain.starts_with("<svg") && plain.ends_with("</svg>"));
        assert!(
            !plain.contains("#334466") && !plain.contains("#3366ff") && !plain.contains("#ffcc00")
        );

        let lit_svg = svg(
            Shape::PlayStation,
            &colours,
            &[
                Part::Button(PadButton::South),
                Part::Button(PadButton::DPadUp),
                Part::LeftStick,
            ],
            &[Part::Button(PadButton::DPadUp), Part::LeftStick],
            false,
        );
        // South is softly lit; D-pad and LeftStick are active and both ringed.
        assert_eq!(lit_svg.matches("#334466").count(), 1, "only South at rest");
        assert_eq!(
            lit_svg.matches("#ffcc00").count(),
            2,
            "both D-pad and LeftStick get focus halos"
        );
        assert!(lit_svg.contains(r#"width="190""#), "PlayStation touchpad");

        let chord_svg = svg(
            Shape::Offset,
            &colours,
            &[
                Part::Button(PadButton::Guide),
                Part::Button(PadButton::West),
            ],
            &[],
            true,
        );
        assert!(
            chord_svg.contains("#3366ff"),
            "Guide highlighted in chord mode"
        );
        assert!(
            chord_svg.contains(r#"r="15""#),
            "plus badge shown next to Guide"
        );
    }

    #[test]
    fn families_get_their_shape() {
        assert_eq!(Shape::of(ControllerKind::PlayStation5), Shape::PlayStation);
        assert_eq!(Shape::of(ControllerKind::Nintendo), Shape::Nintendo);
        assert_eq!(
            Shape::of(ControllerKind::SteamController),
            Shape::SteamController
        );
        assert_eq!(Shape::of(ControllerKind::SteamDeck), Shape::Offset);
    }

    #[test]
    fn front_view_separates_shoulders_and_triggers_and_highlights_active_trigger() {
        let colours = sample_colours();
        for shape in [
            Shape::Offset,
            Shape::PlayStation,
            Shape::Nintendo,
            Shape::SteamController,
        ] {
            let (lsx, lsy) = centre(shape, Part::Button(PadButton::LeftShoulder));
            let (ltx, lty) = centre(shape, Part::Button(PadButton::LeftTrigger));
            let dist = ((lsx - ltx).powi(2) + (lsy - lty).powi(2)).sqrt();
            assert!(
                dist >= 55.0 && lty < lsy,
                "{shape:?}: trigger must sit cleanly above shoulder (dist={dist})"
            );
        }

        let ps = svg(
            Shape::PlayStation,
            &colours,
            &[
                Part::Button(PadButton::LeftShoulder),
                Part::Button(PadButton::LeftTrigger),
                Part::Button(PadButton::RightShoulder),
                Part::Button(PadButton::RightTrigger),
            ],
            &[Part::Button(PadButton::RightTrigger)],
            false,
        );
        assert!(ps.starts_with("<svg") && ps.ends_with("</svg>"));
        assert!(ps.contains("#3366ff"), "active trigger highlighted");
        assert_eq!(ps.matches("#ffcc00").count(), 1, "one active halo ring");
    }
}
