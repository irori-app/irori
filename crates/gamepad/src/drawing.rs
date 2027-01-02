//! A controller drawn as the family in hand: an Xbox Series pad (also used
//! for Steam Deck and other controllers), a PS5 DualSense pad, or a Nintendo
//! Switch Pro Controller, whose sticks, D-pad, and touchpad sit where theirs do.
//!
//! The static SVG includes font-independent legends. The interactive surfaces
//! share its geometry and add live feedback using the active theme.

mod front;

pub use front::live::{Sprite, live_controls_svg};

use super::input::{ControllerKind, PadButton};

/// Width of the front drawing, in its own units.
pub const WIDTH: f32 = 1000.0;
/// Height of the front drawing, in its own units (includes sculpted LT/RT triggers).
pub const HEIGHT: f32 = 674.0;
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

// The approved paths are in a 640-wide local frame. Preserve the public
// 1000 × 674 canvas and its headroom for trigger focus rings.
pub const ART_WIDTH: f32 = 640.0;
const SCALE: f32 = WIDTH / ART_WIDTH;
fn art_top(shape: Shape) -> f32 {
    if shape == Shape::Offset { 7. } else { 12. }
}

fn direction_centre(shape: Shape) -> (f32, f32) {
    match shape {
        Shape::PlayStation => (137., 159.),
        Shape::Offset => (223., 222.),
        Shape::SteamController => (165., 155.),
        Shape::Nintendo => (225., 222.),
    }
}

fn art_centre(shape: Shape, part: Part) -> (f32, f32) {
    use PadButton::*;
    let dual = shape == Shape::PlayStation;
    let steam = shape == Shape::SteamController;
    let offset = shape == Shape::Offset;
    let pitch = if offset { 49. } else { 46. };
    let (fx, fy) = if offset {
        (505., 149.)
    } else if steam {
        (394., 258.)
    } else if dual {
        (503., 159.)
    } else {
        (505., 151.)
    };
    let (dx, dy) = direction_centre(shape);
    let button = match part {
        Part::LeftStick => LeftStickClick,
        Part::RightStick => RightStickClick,
        Part::Button(b) => b,
    };
    match button {
        Select if offset => (261., 148.),
        Start if offset => (379., 148.),
        Guide if offset => (320., 98.),
        LeftStickClick if offset => (133., 149.),
        RightStickClick if offset => (417., 222.),
        LeftShoulder if offset => (144., 44.),
        RightShoulder if offset => (496., 44.),
        LeftTrigger if offset => (148., 17.),
        RightTrigger if offset => (492., 17.),
        Select if steam => (268., 138.),
        Start if steam => (372., 138.),
        Guide if steam => (320., 130.),
        LeftStickClick if steam => (241., 254.),
        RightStickClick if steam => (475., 155.),
        South => (fx, fy + pitch),
        East => (fx + pitch, fy),
        West => (fx - pitch, fy),
        North => (fx, fy - pitch),
        LeftShoulder if !steam => (144., 46.),
        RightShoulder if !steam => (496., 46.),
        LeftShoulder => (144., 53.),
        RightShoulder => (496., 53.),
        LeftTrigger => (144., 17.),
        RightTrigger => (496., 17.),
        Select => {
            if dual {
                (185., 99.)
            } else {
                (263., 137.)
            }
        }
        Start => {
            if dual {
                (455., 99.)
            } else {
                (377., 137.)
            }
        }
        Guide => {
            if dual {
                (320., 228.)
            } else {
                (320., 105.)
            }
        }
        DPadUp => (dx, dy - 33.),
        DPadDown => (dx, dy + 33.),
        DPadLeft => (dx - 33., dy),
        DPadRight => (dx + 33., dy),
        LeftStickClick => {
            if dual {
                (228., 246.)
            } else {
                (134., 148.)
            }
        }
        RightStickClick => {
            if dual {
                (412., 246.)
            } else {
                (415., dy)
            }
        }
    }
}

fn art_size(shape: Shape, button: PadButton) -> (f32, f32) {
    use PadButton::*;
    match button {
        LeftTrigger | RightTrigger if shape == Shape::Offset => (88., 24.),
        LeftShoulder | RightShoulder if shape == Shape::Offset => (132., 30.),
        LeftStickClick | RightStickClick if shape == Shape::Offset => (102., 102.),
        Select | Start if shape == Shape::Offset => (38., 38.),
        Guide if shape == Shape::Offset => (58., 58.),
        DPadUp | DPadDown | DPadLeft | DPadRight if shape == Shape::Offset => (34., 34.),
        LeftTrigger | RightTrigger if shape == Shape::PlayStation => (78., 26.),
        LeftTrigger | RightTrigger if shape == Shape::Nintendo => (86., 26.),
        LeftShoulder | RightShoulder if shape == Shape::PlayStation => (108., 29.),
        LeftShoulder | RightShoulder if shape == Shape::Nintendo => (122., 29.),
        LeftTrigger | RightTrigger => (88., 34.),
        LeftShoulder | RightShoulder => (123., 35.),
        LeftStickClick | RightStickClick => (80., 80.),
        Select | Start if shape == Shape::PlayStation => (33., 53.),
        Select | Start => (46., 45.),
        Guide => (53., 53.),
        DPadUp | DPadDown | DPadLeft | DPadRight => (42., 42.),
        South | East | West | North => (53., 53.),
    }
}

/// Shared hitbox and highlight size, as fractions of the diagram's width and height.
pub fn button_size_fraction(shape: Shape, button: PadButton) -> (f32, f32) {
    let (w, h) = art_size(shape, button);
    (w * SCALE / WIDTH, h * SCALE / HEIGHT)
}

/// The middle of `part`, in the drawing's units.
pub fn centre(shape: Shape, part: Part) -> (f32, f32) {
    let (x, y) = art_centre(shape, part);
    (x * SCALE, (y + art_top(shape)) * SCALE)
}

/// Where `part` sits, as fractions of the drawing's width and height.
pub fn spot(shape: Shape, part: Part) -> (f32, f32) {
    let (x, y) = centre(shape, part);
    (x / WIDTH, y / HEIGHT)
}

/// Legends now sit directly on their keycaps, including the system buttons.
pub fn label_spot(shape: Shape, part: Part) -> (f32, f32) {
    spot(shape, part)
}

/// Colours of the drawing, `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Colours {
    /// Use the white offset shell for the light UI theme.
    pub light: bool,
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
    (53. * SCALE / WIDTH, 53. * SCALE / HEIGHT)
}

/// Static base front-view controller SVG without dynamic highlights baked in,
/// suitable for caching once per `(Shape, Colours)` while rendering active
/// button halos, live trigger fills, and live sticks as GPU-composited overlays.
pub fn svg_base(shape: Shape, colours: &Colours) -> String {
    front::render(shape, colours, &[], &[], false, false)
}

/// The tester composites its thumbsticks separately so the shell stays fixed.
pub fn live_base_svg(shape: Shape, colours: &Colours) -> String {
    front::render(shape, colours, &[], &[], false, true)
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
    front::render(shape, colours, lit, active, chord_guide, false)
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
            light: false,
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
    fn offset_front_aligns_the_irori_guide_and_controls_with_the_shell() {
        use PadButton::*;
        let svg = svg_base(Shape::Offset, &sample_colours());
        assert!(svg.contains("<title>Irori</title>"));
        for (button, x, y) in [
            (Guide, 320., 105.),
            (LeftStickClick, 133., 156.),
            (RightStickClick, 417., 229.),
            (South, 505., 205.),
            (DPadRight, 256., 229.),
            (LeftTrigger, 148., 24.),
            (RightShoulder, 496., 51.),
        ] {
            assert_eq!(
                centre(Shape::Offset, Part::Button(button)),
                (x * SCALE, y * SCALE)
            );
        }
    }

    #[test]
    fn live_front_uses_empty_wells_and_separate_keys_in_both_themes() {
        let dark = sample_colours();
        let light = Colours {
            light: true,
            ..dark.clone()
        };
        let shape = Shape::Offset;
        let shell = live_base_svg(shape, &dark);
        assert_ne!(shell, live_base_svg(shape, &light));
        assert_eq!(shell.matches("<image ").count(), 1);
        assert_eq!(svg_base(shape, &dark).matches("<image ").count(), 3);
        for shape in [
            shape,
            Shape::Nintendo,
            Shape::PlayStation,
            Shape::SteamController,
        ] {
            let sheet = live_controls_svg(shape, "#55aa77", "#111111");
            assert_eq!(sheet.matches("<image ").count(), 2);
            assert!(sheet.contains("<title>Irori</title>"));
            assert_eq!(sheet.matches("fill=\"#55aa77\"").count(), 15);
            let (w, h) = Sprite::SHEET;
            for button in CALIBRATION_ORDER {
                let sprite = Sprite::for_button(shape, button);
                let (x, y) = sprite.source;
                let (bw, bh) = sprite.size;
                assert!(x >= 0. && y >= 0. && x + bw <= w as f32 && y + bh <= h as f32);
                for other in CALIBRATION_ORDER {
                    if other == button {
                        continue;
                    }
                    let b = Sprite::for_button(shape, other);
                    let (u, v) = b.source;
                    assert!(
                        x + bw <= u || y + bh <= v || u + b.size.0 <= x || v + b.size.1 <= y,
                        "{button:?} bleeds into {other:?}"
                    );
                }
            }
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
        assert!(lit_svg.contains(r#"id="touchpad""#), "PlayStation touchpad");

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
            for (trigger, shoulder) in [
                (PadButton::LeftTrigger, PadButton::LeftShoulder),
                (PadButton::RightTrigger, PadButton::RightShoulder),
            ] {
                let bottom = spot(shape, Part::Button(trigger)).1
                    + button_size_fraction(shape, trigger).1 / 2.;
                let top = spot(shape, Part::Button(shoulder)).1
                    - button_size_fraction(shape, shoulder).1 / 2.;
                assert!(
                    bottom <= top + f32::EPSILON,
                    "{shape:?}: {trigger:?} overlaps {shoulder:?}"
                );
            }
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

    use crate::bindings::CALIBRATION_ORDER;

    #[test]
    fn keycaps_and_hit_areas_share_the_same_centres() {
        let palette = sample_colours();
        for shape in [
            Shape::Offset,
            Shape::PlayStation,
            Shape::Nintendo,
            Shape::SteamController,
        ] {
            let svg = svg_base(shape, &palette);
            assert!(!svg.contains("<text") && !svg.contains("d=\"\""));
            assert_eq!(svg.matches("id=\"key-").count(), 17);
            for button in CALIBRATION_ORDER {
                let part = Part::Button(button);
                let (x, y) = art_centre(shape, part);
                let mark = format!("id=\"key-{}\" transform=\"translate({x} {y})", button.id());
                assert!(svg.contains(&mark), "{shape:?} {button:?}");
                let (u, v) = spot(shape, part);
                let (w, h) = button_size_fraction(shape, button);
                assert!(u >= w / 2. && u + w / 2. <= 1. && v >= h / 2. && v + h / 2. <= 1.);
                for other in CALIBRATION_ORDER {
                    if other == button {
                        continue;
                    }
                    let (a, b) = spot(shape, Part::Button(other));
                    assert!(
                        (a - u).abs() > w / 2. || (b - v).abs() > h / 2.,
                        "{button:?} blocks {other:?}"
                    );
                }
            }
        }
    }
}
