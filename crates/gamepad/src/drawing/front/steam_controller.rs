//! Dedicated studio-lit front-view SVG geometry for the Valve Steam Controller
//! (`Shape::SteamController`): swept inverted ergonomic handles, dual large
//! recessed circular touchpads (left indented cross + right smooth pad),
//! lower-left analog stick, lower-right ABXY cluster, center Steam jewel
//! flanked by Back (`<`) and Start (`>`) chevrons, and subtle rear grip
//! paddle indicators.

use std::fmt::{Arguments, Write as _};

use crate::input::PadButton;

use super::super::{Colours, Part, STICK_R, centre, centres};

pub(super) const SC_LT_PATH: &str = "M170 122C182 54 214 28 264 27C306 26 334 38 344 58L348 122Z";
pub(super) const SC_RT_PATH: &str = "M830 122C818 54 786 28 736 27C694 26 666 38 656 58L652 122Z";
pub(super) const SC_LT_HI: &str = "M202 42C228 34 288 33 324 42";
pub(super) const SC_RT_HI: &str = "M798 42C772 34 712 33 676 42";

pub(super) const SC_LB_PATH: &str = "M148 116C172 68 252 54 358 68C370 70 374 82 368 94L354 116C278 104 214 112 170 134C154 140 142 130 148 116Z";
pub(super) const SC_RB_PATH: &str = "M852 116C828 68 748 54 642 68C630 70 626 82 632 94L646 116C722 104 786 112 830 134C846 140 858 130 852 116Z";
pub(super) const SC_LB_HI: &str = "M176 96C214 68 282 62 348 74";
pub(super) const SC_RB_HI: &str = "M824 96C786 68 718 62 652 74";

fn emit(out: &mut String, args: Arguments<'_>) {
    if let Err(err) = out.write_fmt(args) {
        tracing::debug!("writing Steam Controller SVG fragment: {err}");
    }
}

/// Render the distinctive Valve Steam Controller swept shell, glossy center
/// bridge, and subtle rear-grip paddle callout wings.
pub(super) fn write_body_shell(out: &mut String, colours: &Colours) {
    let body = colours.body.as_str();
    let outline = colours.outline.as_str();
    let part = colours.part.as_str();

    // Swept forward-angled Steam Controller silhouette with wide upper touchpad wings.
    let shell = "M342 102C412 108 588 108 658 102C758 94 844 126 882 212C918 294 920 434 892 536C876 592 832 620 784 610C736 600 714 554 686 494C664 448 628 434 574 434L426 434C372 434 336 448 314 494C286 554 264 600 216 610C168 620 124 592 108 536C80 434 82 294 118 212C156 126 242 94 342 102Z";

    // Subtle rear-grip paddle silhouettes peeking along the inner lower curves.
    emit(
        out,
        format_args!(
            r##"<path d="M276 474C254 514 236 554 246 574C258 594 282 582 308 534L322 496Z" fill="{part}" stroke="{outline}" stroke-width="2.4" opacity="0.72"/><path d="M724 474C746 514 764 554 754 574C742 594 718 582 692 534L678 496Z" fill="{part}" stroke="{outline}" stroke-width="2.4" opacity="0.72"/>"##
        ),
    );

    // Layered grounded shadow.
    emit(
        out,
        format_args!(
            r##"<path d="{shell}" transform="translate(0 24)" fill="#000000" opacity="0.11"/><path d="{shell}" transform="translate(0 13)" fill="#000000" opacity="0.19"/><path d="{shell}" transform="translate(0 5)" fill="#000000" opacity="0.15"/>"##
        ),
    );

    // Primary shell + sheen.
    emit(
        out,
        format_args!(
            r##"<path d="{shell}" fill="{body}" stroke="url(#shell-rim)" stroke-width="4"/><path d="{shell}" fill="url(#shell-sheen)"/>"##
        ),
    );

    // Signature Steam Controller glossy center bridge panel.
    emit(
        out,
        format_args!(
            r##"<path d="M372 114H628C652 170 652 274 624 334H376C348 274 348 170 372 114Z" fill="#ffffff" opacity="0.045" stroke="{outline}" stroke-opacity="0.32" stroke-width="2"/>"##
        ),
    );

    // Sculpted lower handle shading.
    let left_grip = "M138 352C116 422 110 492 122 538C136 584 174 604 214 596C252 588 274 550 302 492C264 434 202 386 138 352Z";
    let right_grip = "M862 352C884 422 890 492 878 538C864 584 826 604 786 596C748 588 726 550 698 492C736 434 798 386 862 352Z";
    for grip in [left_grip, right_grip] {
        emit(
            out,
            format_args!(r##"<path d="{grip}" fill="url(#grip-shade)"/>"##),
        );
    }
}

/// Render the Steam Controller's lower-left physical thumbstick and large
/// upper-right circular capacitive touchpad (which represents `RightStick` in
/// the unified controller diagram).
pub(super) fn write_stick_and_right_pad(
    out: &mut String,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
) {
    let shape = super::super::Shape::SteamController;

    // 1. Lower-left physical analog stick.
    {
        let (x, y) = centre(shape, Part::LeftStick);
        let stick = Part::LeftStick;
        let click = Part::Button(PadButton::LeftStickClick);
        let is_active = active.contains(&stick) || active.contains(&click);
        let is_lit = lit.contains(&stick) || lit.contains(&click);
        let (fill, stroke) = if is_active {
            (colours.active.as_str(), colours.active.as_str())
        } else if is_lit {
            (colours.lit.as_str(), colours.lit_stroke.as_str())
        } else {
            (colours.part.as_str(), colours.outline.as_str())
        };
        let well_r = STICK_R + 12.0;
        emit(
            out,
            format_args!(
                r##"<circle cx="{x}" cy="{y}" r="{well_r}" fill="{body}" stroke="{outline}" stroke-width="2.5"/><circle cx="{x}" cy="{y}" r="{well_r}" fill="url(#stick-well)"/><circle cx="{x}" cy="{sy}" r="{STICK_R}" fill="#000000" opacity="0.28"/><circle cx="{x}" cy="{y}" r="{STICK_R}" fill="{fill}" stroke="{stroke}" stroke-width="4"/><circle cx="{x}" cy="{y}" r="{STICK_R}" fill="url(#dome-hi)" opacity="0.55"/><circle cx="{x}" cy="{y}" r="31" fill="url(#stick-dish)" stroke="{outline}" stroke-width="2.2" opacity="0.72"/>"##,
                body = colours.body,
                outline = colours.outline,
                sy = y + 4.0,
            ),
        );
    }

    // 2. Large recessed circular right touchpad (`RightStick` / `RightStickClick`).
    {
        let (x, y) = centre(shape, Part::RightStick);
        let pad = Part::RightStick;
        let click = Part::Button(PadButton::RightStickClick);
        let is_active = active.contains(&pad) || active.contains(&click);
        let is_lit = lit.contains(&pad) || lit.contains(&click);
        let (fill, stroke) = if is_active {
            (colours.active.as_str(), colours.active.as_str())
        } else if is_lit {
            (colours.lit.as_str(), colours.lit_stroke.as_str())
        } else {
            (colours.part.as_str(), colours.outline.as_str())
        };
        let outer_r = 84.0;
        let pad_r = 74.0;
        emit(
            out,
            format_args!(
                r##"<circle cx="{x}" cy="{y}" r="{outer_r}" fill="{body}" stroke="{outline}" stroke-width="3"/><circle cx="{x}" cy="{y}" r="{outer_r}" fill="url(#stick-well)" opacity="0.82"/><circle cx="{x}" cy="{y}" r="{pad_r}" fill="{fill}" stroke="{stroke}" stroke-width="3.6"/><circle cx="{x}" cy="{y}" r="{pad_r}" fill="url(#stick-dish)" opacity="0.75"/><circle cx="{x}" cy="{y}" r="42" fill="none" stroke="{outline}" stroke-width="1.6" stroke-dasharray="3 6" opacity="0.36"/>"##,
                body = colours.body,
                outline = colours.outline,
            ),
        );
    }
}

/// Render the Steam Controller's large circular recessed left touchpad with its
/// iconic subtly engraved cross indentation.
pub(super) fn write_left_touchpad(
    out: &mut String,
    colours: &Colours,
    base_fill: &str,
    base_stroke: &str,
    single_dpad: Option<PadButton>,
) {
    let (dx, dy) = centres(super::super::Shape::SteamController).dpad;
    let outer_r = 84.0;
    let pad_r = 74.0;
    emit(
        out,
        format_args!(
            r##"<circle cx="{dx}" cy="{dy}" r="{outer_r}" fill="{body}" stroke="{outline}" stroke-width="3"/><circle cx="{dx}" cy="{dy}" r="{outer_r}" fill="url(#stick-well)" opacity="0.82"/><circle cx="{dx}" cy="{dy}" r="{pad_r}" fill="{base_fill}" stroke="{base_stroke}" stroke-width="3.6"/><circle cx="{dx}" cy="{dy}" r="{pad_r}" fill="url(#stick-dish)" opacity="0.72"/><path d="M{dx} {y1}V{y2}M{x1} {dy}H{x2}" stroke="{outline}" stroke-width="6" stroke-linecap="round" opacity="0.45"/><path d="M{dx} {y1}V{y2}M{x1} {dy}H{x2}" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round" opacity="0.16"/>"##,
            body = colours.body,
            outline = colours.outline,
            x1 = dx - 54.0,
            x2 = dx + 54.0,
            y1 = dy - 54.0,
            y2 = dy + 54.0,
        ),
    );
    if let Some(arm) = single_dpad {
        let (ax, ay) = centre(super::super::Shape::SteamController, Part::Button(arm));
        emit(
            out,
            format_args!(
                r##"<circle cx="{ax}" cy="{ay}" r="22" fill="{}" stroke="{}" stroke-width="3"/>"##,
                colours.active, colours.ring
            ),
        );
    }
}

/// Render the Valve Steam Controller center Steam jewel icon and Back (`<`) /
/// Start (`>`) chevron buttons.
pub(super) fn write_steam_guide_emblem(out: &mut String, x: f32, y: f32, emblem: &str) {
    // Minimal geometric Steam piston/ring emblem (no text/fonts required).
    emit(
        out,
        format_args!(
            r##"<circle cx="{cx}" cy="{cy}" r="8.5" fill="none" stroke="{emblem}" stroke-width="3"/><circle cx="{bx}" cy="{by}" r="5.5" fill="none" stroke="{emblem}" stroke-width="2.6"/><line x1="{lx1}" y1="{ly1}" x2="{lx2}" y2="{ly2}" stroke="{emblem}" stroke-width="3.4" stroke-linecap="round"/>"##,
            cx = x + 4.5,
            cy = y - 4.0,
            bx = x - 6.5,
            by = y + 6.5,
            lx1 = x - 3.0,
            ly1 = y + 3.0,
            lx2 = x + 1.0,
            ly2 = y - 1.0,
        ),
    );
}

pub(super) fn write_chevron_button(
    out: &mut String,
    button: PadButton,
    x: f32,
    y: f32,
    fill: &str,
    stroke: &str,
    glyph_color: &str,
) {
    emit(
        out,
        format_args!(
            r##"<rect x="{rx}" y="{ry}" width="36" height="24" rx="12" fill="{fill}" stroke="{stroke}" stroke-width="3.2"/>"##,
            rx = x - 18.0,
            ry = y - 12.0,
        ),
    );
    if button == PadButton::Select {
        emit(
            out,
            format_args!(
                r##"<path d="M{x1} {y1}L{x2} {y}L{x1} {y2}" fill="none" stroke="{glyph_color}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>"##,
                x1 = x + 4.0,
                x2 = x - 5.0,
                y1 = y - 5.5,
                y2 = y + 5.5,
            ),
        );
    } else {
        emit(
            out,
            format_args!(
                r##"<path d="M{x1} {y1}L{x2} {y}L{x1} {y2}" fill="none" stroke="{glyph_color}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>"##,
                x1 = x - 4.0,
                x2 = x + 5.0,
                y1 = y - 5.5,
                y2 = y + 5.5,
            ),
        );
    }
}
