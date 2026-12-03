//! Studio-lit front-view controller SVGs for Xbox Series, PS5 DualSense, and
//! Nintendo Switch Pro.
//!
//! All shading layers use translucent light/shadow gradients over the active
//! theme's [`Colours`] tokens so the drawings adapt cleanly across light and
//! dark themes without hardcoded surface colors or embedded fonts.

use std::fmt::Write as _;

use crate::gamepad::input::PadButton;

use super::{
    BODY_Y_SHIFT, Colours, FACE_R, HEIGHT, Part, RASTER, STICK_R, Shape, WIDTH, centre, centres,
    is_dpad,
};

/// Shared SVG `<defs>` studio lighting gradients (zero blur filters so software
/// `resvg` rasterization stays instant).
fn write_defs(out: &mut String, colours: &Colours) {
    let _ = write!(
        out,
        concat!(
            r##"<defs>"##,
            // Soft top-down studio light overlay for body shells.
            r##"<linearGradient id="shell-sheen" x1="50%" y1="0%" x2="50%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.19"/>"##,
            r##"<stop offset="28%" stop-color="#ffffff" stop-opacity="0.04"/>"##,
            r##"<stop offset="68%" stop-color="#000000" stop-opacity="0.10"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.34"/>"##,
            r##"</linearGradient>"##,
            // Rim light stroke along top silhouette.
            r##"<linearGradient id="shell-rim" x1="50%" y1="0%" x2="50%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.42"/>"##,
            r##"<stop offset="42%" stop-color="{outline}" stop-opacity="0.80"/>"##,
            r##"<stop offset="100%" stop-color="{outline}" stop-opacity="0.38"/>"##,
            r##"</linearGradient>"##,
            // Recessed rear trigger lighting (bright top lip, deepening shadow behind bumper).
            r##"<linearGradient id="trigger-grad" x1="50%" y1="0%" x2="50%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.24"/>"##,
            r##"<stop offset="32%" stop-color="#ffffff" stop-opacity="0.05"/>"##,
            r##"<stop offset="78%" stop-color="#000000" stop-opacity="0.18"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.48"/>"##,
            r##"</linearGradient>"##,
            // Contoured top-edge bumper sheen.
            r##"<linearGradient id="bumper-grad" x1="50%" y1="0%" x2="50%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.28"/>"##,
            r##"<stop offset="48%" stop-color="#ffffff" stop-opacity="0.04"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.26"/>"##,
            r##"</linearGradient>"##,
            // Lower grip shading overlay.
            r##"<linearGradient id="grip-shade" x1="0%" y1="0%" x2="100%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#000000" stop-opacity="0.14"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.42"/>"##,
            r##"</linearGradient>"##,
            // Glossy acrylic dome highlight for face buttons and Nexus jewel.
            r##"<radialGradient id="dome-hi" cx="32%" cy="22%" r="70%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.32"/>"##,
            r##"<stop offset="46%" stop-color="#ffffff" stop-opacity="0.05"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.26"/>"##,
            r##"</radialGradient>"##,
            // Recessed thumbstick well shading.
            r##"<radialGradient id="stick-well" cx="50%" cy="44%" r="56%">"##,
            r##"<stop offset="0%" stop-color="#000000" stop-opacity="0.56"/>"##,
            r##"<stop offset="74%" stop-color="#000000" stop-opacity="0.28"/>"##,
            r##"<stop offset="100%" stop-color="#ffffff" stop-opacity="0.07"/>"##,
            r##"</radialGradient>"##,
            // Concave thumbstick inner dish.
            r##"<radialGradient id="stick-dish" cx="58%" cy="62%" r="58%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.13"/>"##,
            r##"<stop offset="100%" stop-color="#000000" stop-opacity="0.34"/>"##,
            r##"</radialGradient>"##,
            // Metallic Switch Pro collar gradient.
            r##"<linearGradient id="metal-collar" x1="20%" y1="0%" x2="80%" y2="100%">"##,
            r##"<stop offset="0%" stop-color="#ffffff" stop-opacity="0.54"/>"##,
            r##"<stop offset="50%" stop-color="{outline}" stop-opacity="0.60"/>"##,
            r##"<stop offset="100%" stop-color="#ffffff" stop-opacity="0.38"/>"##,
            r##"</linearGradient>"##,
            r##"</defs>"##,
        ),
        outline = colours.outline
    );
}

fn write_rear_triggers<'a>(
    out: &mut String,
    shape: Shape,
    style_of: &impl Fn(Part) -> (&'a str, &'a str),
) {
    let (lt_fill, lt_stroke) = style_of(Part::Button(PadButton::LeftTrigger));
    let (rt_fill, rt_stroke) = style_of(Part::Button(PadButton::RightTrigger));
    // Sleek, low-profile curved rear triggers flowing naturally into each family's
    // shoulder contour; bases tuck cleanly behind the bumpers (y=122) with zero exposed seam.
    let (lt_path, rt_path, lt_hi, rt_hi) = match shape {
        Shape::PlayStation => (
            "M184 122C192 58 216 32 260 30C298 29 322 39 332 58L336 122Z",
            "M816 122C808 58 784 32 740 30C702 29 678 39 668 58L664 122Z",
            "M208 44C232 36 284 35 314 44",
            "M792 44C768 36 716 35 686 44",
        ),
        Shape::Nintendo => (
            "M176 122C186 56 214 30 264 29C308 28 334 38 344 58L348 122Z",
            "M824 122C814 56 786 30 736 29C692 28 666 38 656 58L652 122Z",
            "M204 43C232 35 290 35 324 43",
            "M796 43C768 35 710 35 676 43",
        ),
        Shape::Offset => (
            "M174 122C184 56 212 30 264 28C304 27 330 38 340 58L344 122Z",
            "M826 122C816 56 788 30 736 28C696 27 670 38 660 58L656 122Z",
            "M204 44C228 35 286 34 322 43",
            "M796 44C772 35 714 34 678 43",
        ),
    };
    for (path, hi, fill, stroke) in [
        (lt_path, lt_hi, lt_fill, lt_stroke),
        (rt_path, rt_hi, rt_fill, rt_stroke),
    ] {
        let _ = write!(
            out,
            r##"<path d="{path}" fill="{fill}" stroke="{stroke}" stroke-width="3.2" stroke-linejoin="round"/><path d="{path}" fill="url(#trigger-grad)"/><path d="{hi}" fill="none" stroke="#ffffff" stroke-opacity="0.34" stroke-width="2.4" stroke-linecap="round"/>"##,
        );
    }
}

fn write_bumpers<'a>(
    out: &mut String,
    shape: Shape,
    style_of: &impl Fn(Part) -> (&'a str, &'a str),
) {
    // Bumpers sit in the +44 shifted group: top crest around y=56..112 (world y=100..156),
    // cleanly overlapping the lower edge of the rear triggers with a cast shadow seam.
    let (lb_path, rb_path, lb_hi, rb_hi) = match shape {
        Shape::PlayStation => (
            "M158 114C178 68 242 54 344 66C356 68 360 78 354 90L344 112C276 102 218 110 178 132C162 138 152 128 158 114Z",
            "M842 114C822 68 758 54 656 66C644 68 640 78 646 90L656 112C724 102 782 110 822 132C838 138 848 128 842 114Z",
            "M184 94C214 68 274 62 336 72",
            "M816 94C786 68 726 62 664 72",
        ),
        Shape::Nintendo => (
            "M152 116C174 68 254 56 354 66C366 68 370 78 364 90L352 114C280 104 218 112 174 134C158 140 146 130 152 116Z",
            "M848 116C826 68 746 56 646 66C634 68 630 78 636 90L648 114C720 104 782 112 826 134C842 140 854 130 848 116Z",
            "M180 94C216 68 282 62 346 72",
            "M820 94C784 68 718 62 654 72",
        ),
        Shape::Offset => (
            "M150 116C172 68 252 54 356 68C368 70 372 82 366 94L352 116C278 104 216 112 172 134C156 140 144 130 150 116Z",
            "M850 116C828 68 748 54 644 68C632 70 628 82 634 94L648 116C722 104 784 112 828 134C844 140 856 130 850 116Z",
            "M178 96C214 68 280 62 346 74",
            "M822 96C786 68 720 62 654 74",
        ),
    };
    let (lb_fill, lb_stroke) = style_of(Part::Button(PadButton::LeftShoulder));
    let (rb_fill, rb_stroke) = style_of(Part::Button(PadButton::RightShoulder));
    for (path, hi, fill, stroke) in [
        (lb_path, lb_hi, lb_fill, lb_stroke),
        (rb_path, rb_hi, rb_fill, rb_stroke),
    ] {
        let _ = write!(
            out,
            r##"<path d="{path}" transform="translate(0 -5)" fill="#000000" opacity="0.38"/><path d="{path}" fill="{fill}" stroke="{stroke}" stroke-width="3.2" stroke-linejoin="round"/><path d="{path}" fill="url(#bumper-grad)"/><path d="{hi}" fill="none" stroke="#ffffff" stroke-opacity="0.34" stroke-width="2.2" stroke-linecap="round"/>"##,
        );
    }
}

fn write_body_shell(out: &mut String, shape: Shape, colours: &Colours) {
    let body = colours.body.as_str();
    let outline = colours.outline.as_str();
    match shape {
        Shape::PlayStation => {
            // Iconic PS5 DualSense silhouette: sculpted tapered handles + obsidian lower chin.
            let shell = "M336 102L664 102C738 102 812 128 848 198C884 270 920 434 924 532C926 588 892 622 854 618C814 614 784 574 738 492C712 444 672 432 618 434L382 434C328 432 288 444 262 492C216 574 186 614 146 618C108 622 74 588 76 532C80 434 116 270 152 198C188 128 262 102 336 102Z";
            // Soft layered grounded shadow (two translucent passes, zero blur cost).
            let _ = write!(
                out,
                r##"<path d="{shell}" transform="translate(0 20)" fill="#000000" opacity="0.16"/><path d="{shell}" transform="translate(0 11)" fill="#000000" opacity="0.24"/>"##,
            );
            // Primary two-tone outer shell (slightly brighter titanium sheen over theme body).
            let _ = write!(
                out,
                r##"<path d="{shell}" fill="{body}" stroke="url(#shell-rim)" stroke-width="4"/><path d="{shell}" fill="url(#shell-sheen)"/><path d="{shell}" fill="#ffffff" opacity="0.06"/>"##,
            );
            // Subtle lower grip shading regions.
            let _ = write!(
                out,
                r##"<path d="M128 380C106 446 92 498 92 534C94 578 120 606 148 604C178 602 200 576 228 524C190 470 156 420 128 380Z" fill="url(#grip-shade)" opacity="0.55"/>"##,
            );
            let _ = write!(
                out,
                r##"<path d="M872 380C894 446 908 498 908 534C906 578 880 606 852 604C822 602 800 576 772 524C810 470 844 420 872 380Z" fill="url(#grip-shade)" opacity="0.55"/>"##,
            );
            // Iconic DualSense dark lower center bezel & inner handle sweep.
            let _ = write!(
                out,
                r##"<path d="M204 472C246 384 294 318 364 308L636 308C706 318 754 384 796 472C772 498 754 508 738 492C712 444 672 432 618 434L382 434C328 432 288 444 262 492C246 508 228 498 204 472Z" fill="{body}" stroke="{outline}" stroke-width="2.5"/><path d="M204 472C246 384 294 318 364 308L636 308C706 318 754 384 796 472C772 498 754 508 738 492C712 444 672 432 618 434L382 434C328 432 288 444 262 492C246 508 228 498 204 472Z" fill="#000000" opacity="0.36"/>"##,
            );
            // Sculpted DualSense wing bevel lines.
            let _ = write!(
                out,
                r##"<path d="M152 276C194 308 234 346 258 402M848 276C806 308 766 346 742 402" fill="none" stroke="#ffffff" stroke-width="2.6" stroke-linecap="round" opacity="0.16"/>"##,
            );
            // Floating DualSense touchpad (width="190" preserved) with flanking LED lightbar accents.
            let _ = write!(
                out,
                r##"<path d="M396 130L410 246M604 130L590 246" stroke="{outline}" stroke-width="7" stroke-linecap="round" opacity="0.55"/><path d="M396 130L410 246M604 130L590 246" stroke="#ffffff" stroke-width="2.5" stroke-linecap="round" opacity="0.45"/><rect x="405" y="128" width="190" height="126" rx="18" fill="{part}" stroke="{outline}" stroke-width="3"/><rect x="405" y="128" width="190" height="126" rx="18" fill="url(#shell-sheen)"/><path d="M424 138L576 138" stroke="#ffffff" stroke-width="2" stroke-linecap="round" opacity="0.2"/>"##,
                part = colours.part
            );
            // Speaker grille dots + mic mute pill below PS button.
            let _ = write!(
                out,
                r##"<g fill="{outline}" opacity="0.7"><circle cx="480" cy="284" r="2.6"/><circle cx="493" cy="284" r="2.6"/><circle cx="507" cy="284" r="2.6"/><circle cx="520" cy="284" r="2.6"/><circle cx="487" cy="295" r="2.6"/><circle cx="500" cy="295" r="2.6"/><circle cx="513" cy="295" r="2.6"/></g><rect x="482" y="408" width="36" height="10" rx="5" fill="{part}" stroke="{outline}" stroke-width="2"/>"##,
                part = colours.part
            );
        }
        Shape::Nintendo => {
            // Switch Pro silhouette: smoky translucent center shell + diagonal parted matte handles.
            let shell = "M320 104L680 104C756 104 824 132 856 204C886 270 916 404 912 508C910 572 868 608 822 606C772 604 742 560 710 492C690 448 658 428 604 428L396 428C342 428 310 448 290 492C258 560 228 604 178 606C132 608 90 572 88 508C84 404 114 270 144 204C176 132 244 104 320 104Z";
            let _ = write!(
                out,
                r##"<path d="{shell}" transform="translate(0 20)" fill="#000000" opacity="0.16"/><path d="{shell}" transform="translate(0 11)" fill="#000000" opacity="0.24"/>"##,
            );
            let _ = write!(
                out,
                r##"<path d="{shell}" fill="{body}" stroke="url(#shell-rim)" stroke-width="4"/><path d="{shell}" fill="url(#shell-sheen)"/>"##,
            );
            // Subtle smoky translucent center rib hints.
            let _ = write!(
                out,
                r##"<rect x="366" y="122" width="268" height="278" rx="40" fill="#ffffff" opacity="0.025" stroke="#ffffff" stroke-opacity="0.06" stroke-width="2"/><path d="M408 148H592M432 322H568M500 148V302" stroke="#ffffff" stroke-opacity="0.045" stroke-width="2"/>"##,
            );
            // Parted matte angled side grips with crisp seam strokes.
            let left_grip = "M172 234C140 308 104 414 102 506C102 562 136 594 178 592C222 590 248 552 280 484C256 404 224 308 172 234Z";
            let right_grip = "M828 234C860 308 896 414 898 506C898 562 864 594 822 592C778 590 752 552 720 484C744 404 776 308 828 234Z";
            for grip in [left_grip, right_grip] {
                let _ = write!(
                    out,
                    r##"<path d="{grip}" fill="url(#grip-shade)" stroke="{outline}" stroke-width="2.2"/>"##,
                );
            }
            // Capture button (square with inner ring) symmetrically opposite Home.
            let _ = write!(
                out,
                r##"<rect x="424" y="238" width="40" height="40" rx="9" fill="{part}" stroke="{outline}" stroke-width="3"/><circle cx="444" cy="258" r="10" fill="{body}" stroke="{outline}" stroke-width="2.5"/>"##,
                part = colours.part
            );
            // Bottom-rim player 1-4 LED strip.
            let _ = write!(
                out,
                r##"<rect x="454" y="404" width="15" height="7" rx="3.5" fill="#ffffff" opacity="0.55"/><rect x="480" y="404" width="15" height="7" rx="3.5" fill="{outline}" opacity="0.6"/><rect x="506" y="404" width="15" height="7" rx="3.5" fill="{outline}" opacity="0.6"/><rect x="532" y="404" width="15" height="7" rx="3.5" fill="{outline}" opacity="0.6"/>"##,
            );
        }
        Shape::Offset => {
            // Xbox Series X|S ergonomic sculpted shell with lower textured rubber grips.
            let shell = "M352 104C414 110 586 110 648 104C734 96 816 120 852 198C888 274 914 408 906 518C902 580 862 616 816 614C768 612 740 570 706 506C682 460 648 438 594 438L406 438C352 438 318 460 294 506C260 570 232 612 184 614C138 616 98 580 94 518C86 408 112 274 148 198C184 120 266 96 352 104Z";
            let _ = write!(
                out,
                r##"<path d="{shell}" transform="translate(0 20)" fill="#000000" opacity="0.16"/><path d="{shell}" transform="translate(0 11)" fill="#000000" opacity="0.24"/>"##,
            );
            let _ = write!(
                out,
                r##"<path d="{shell}" fill="{body}" stroke="url(#shell-rim)" stroke-width="4"/><path d="{shell}" fill="url(#shell-sheen)"/>"##,
            );
            // Textured rubber lower grip zones.
            let left_grip = "M128 338C106 408 98 478 102 520C106 574 140 602 182 602C222 600 248 564 278 508C250 446 194 382 128 338Z";
            let right_grip = "M872 338C894 408 902 478 898 520C894 574 860 602 818 602C778 600 752 564 722 508C750 446 806 382 872 338Z";
            for grip in [left_grip, right_grip] {
                let _ = write!(out, r##"<path d="{grip}" fill="url(#grip-shade)"/>"##,);
            }
            // Ergonomic cheek contour sheen lines & center Share pill.
            let _ = write!(
                out,
                r##"<path d="M210 168C258 142 324 134 374 142M790 168C742 142 676 134 626 142M392 120C444 126 556 126 608 120" fill="none" stroke="#ffffff" stroke-width="2.6" stroke-linecap="round" opacity="0.16"/><rect x="478" y="294" width="44" height="20" rx="10" fill="{part}" stroke="{outline}" stroke-width="2.5"/>"##,
                part = colours.part
            );
        }
    }
}

fn write_sticks(out: &mut String, shape: Shape, colours: &Colours, lit: &[Part], active: &[Part]) {
    let metallic = shape == Shape::Nintendo;
    for (stick, click) in [
        (Part::LeftStick, Part::Button(PadButton::LeftStickClick)),
        (Part::RightStick, Part::Button(PadButton::RightStickClick)),
    ] {
        let (x, y) = centre(shape, stick);
        let is_active = active.contains(&stick) || active.contains(&click);
        let is_lit = lit.contains(&stick) || lit.contains(&click);
        let (fill, stroke) = if is_active {
            (colours.active.as_str(), colours.active.as_str())
        } else if is_lit {
            (colours.lit.as_str(), colours.lit_stroke.as_str())
        } else {
            (colours.part.as_str(), colours.outline.as_str())
        };
        let well_stroke = if metallic {
            "url(#metal-collar)"
        } else {
            colours.outline.as_str()
        };
        let well_r = STICK_R + 14.0;
        let inner_stroke = if is_active || is_lit {
            colours.body.as_str()
        } else {
            colours.outline.as_str()
        };
        let _ = write!(
            out,
            r##"<circle cx="{x}" cy="{y}" r="{well_r}" fill="{body}" stroke="{well_stroke}" stroke-width="{well_w}"/><circle cx="{x}" cy="{y}" r="{well_r}" fill="url(#stick-well)"/><circle cx="{x}" cy="{y}" r="{STICK_R}" fill="{fill}" stroke="{stroke}" stroke-width="4"/><circle cx="{x}" cy="{y}" r="{STICK_R}" fill="url(#dome-hi)" opacity="0.55"/><circle cx="{x}" cy="{y}" r="43" fill="none" stroke="{inner_stroke}" stroke-width="2.5" stroke-dasharray="4 6" opacity="0.5"/><circle cx="{x}" cy="{y}" r="33" fill="url(#stick-dish)" stroke="{inner_stroke}" stroke-width="2.5" opacity="0.72"/>"##,
            body = colours.body,
            well_w = if metallic { "4" } else { "2.5" }
        );
        if active.contains(&click) {
            let _ = write!(
                out,
                r##"<circle cx="{x}" cy="{y}" r="14" fill="none" stroke="{}" stroke-width="3.5" opacity="0.9"/>"##,
                colours.body
            );
        }
    }
}

fn write_dpad(out: &mut String, shape: Shape, colours: &Colours, lit: &[Part], active: &[Part]) {
    let (dx, dy) = centres(shape).dpad;
    let active_dpads: Vec<PadButton> = active
        .iter()
        .filter_map(|p| match *p {
            Part::Button(
                b @ (PadButton::DPadUp
                | PadButton::DPadDown
                | PadButton::DPadLeft
                | PadButton::DPadRight),
            ) => Some(b),
            _ => None,
        })
        .collect();
    let single_dpad = match active_dpads.as_slice() {
        [only] => Some(*only),
        _ => None,
    };
    let dpad_lit = lit.iter().copied().any(is_dpad);
    let all_active = !active_dpads.is_empty() && single_dpad.is_none();
    let (base_fill, base_stroke) = if all_active {
        (colours.active.as_str(), colours.active.as_str())
    } else if single_dpad.is_none() && dpad_lit {
        (colours.lit.as_str(), colours.lit_stroke.as_str())
    } else {
        (colours.part.as_str(), colours.outline.as_str())
    };

    // Recessed circular D-pad socket.
    let _ = write!(
        out,
        r##"<circle cx="{dx}" cy="{dy}" r="68" fill="{}" stroke="{}" stroke-width="2.5"/><circle cx="{dx}" cy="{dy}" r="68" fill="url(#stick-well)" opacity="0.75"/>"##,
        colours.body, colours.outline
    );

    match shape {
        Shape::PlayStation => {
            // 4 sculpted PlayStation arrow petals pointing inward.
            let petals = [
                (
                    PadButton::DPadUp,
                    format!(
                        "M{} {}H{}V{}L{} {}L{} {}Z",
                        dx - 16.0,
                        dy - 60.0,
                        dx + 16.0,
                        dy - 26.0,
                        dx,
                        dy - 10.0,
                        dx - 16.0,
                        dy - 26.0
                    ),
                ),
                (
                    PadButton::DPadDown,
                    format!(
                        "M{} {}H{}V{}L{} {}L{} {}Z",
                        dx - 16.0,
                        dy + 60.0,
                        dx + 16.0,
                        dy + 26.0,
                        dx,
                        dy + 10.0,
                        dx - 16.0,
                        dy + 26.0
                    ),
                ),
                (
                    PadButton::DPadLeft,
                    format!(
                        "M{} {}V{}H{}L{} {}L{} {}Z",
                        dx - 60.0,
                        dy - 16.0,
                        dy + 16.0,
                        dx - 26.0,
                        dx - 10.0,
                        dy,
                        dx - 26.0,
                        dy - 16.0
                    ),
                ),
                (
                    PadButton::DPadRight,
                    format!(
                        "M{} {}V{}H{}L{} {}L{} {}Z",
                        dx + 60.0,
                        dy - 16.0,
                        dy + 16.0,
                        dx + 26.0,
                        dx + 10.0,
                        dy,
                        dx + 26.0,
                        dy - 16.0
                    ),
                ),
            ];
            for (btn, path) in petals {
                let is_arm_active = all_active || single_dpad == Some(btn);
                let (fill, stroke) = if is_arm_active {
                    (colours.active.as_str(), colours.active.as_str())
                } else {
                    (base_fill, base_stroke)
                };
                let _ = write!(
                    out,
                    r##"<path d="{path}" fill="{fill}" stroke="{stroke}" stroke-width="3.5" stroke-linejoin="round"/><path d="{path}" fill="url(#dome-hi)" opacity="0.45"/>"##,
                );
            }
        }
        Shape::Offset => {
            // Xbox Series 8-faceted hybrid circular dish + raised cross ridge.
            let oct = format!(
                "{},{} {},{} {},{} {},{} {},{} {},{} {},{} {},{}",
                dx,
                dy - 58.0,
                dx + 41.0,
                dy - 41.0,
                dx + 58.0,
                dy,
                dx + 41.0,
                dy + 41.0,
                dx,
                dy + 58.0,
                dx - 41.0,
                dy + 41.0,
                dx - 58.0,
                dy,
                dx - 41.0,
                dy - 41.0
            );
            let _ = write!(
                out,
                r##"<polygon points="{oct}" fill="{}" stroke="{}" stroke-width="3"/><polygon points="{dx},{dy} {},{} {},{}" fill="#ffffff" opacity="0.08"/><polygon points="{dx},{dy} {},{} {},{}" fill="#000000" opacity="0.22"/>"##,
                colours.part,
                colours.outline,
                dx - 41.0,
                dy - 41.0,
                dx + 41.0,
                dy - 41.0,
                dx - 41.0,
                dy + 41.0,
                dx + 41.0,
                dy + 41.0,
            );
            let _ = write!(
                out,
                r##"<path d="M{} {}h38v40h40v38h-40v40h-38v-40h-40v-38h40Z" fill="{base_fill}" stroke="{base_stroke}" stroke-width="3.5" stroke-linejoin="round"/><circle cx="{dx}" cy="{dy}" r="11" fill="{}" opacity="0.7"/>"##,
                dx - 19.0,
                dy - 59.0,
                colours.body
            );
            if let Some(arm) = single_dpad {
                write_single_dpad_arm(out, dx, dy, arm, colours);
            }
        }
        Shape::Nintendo => {
            // Classic Nintendo sculpted cross with directional chamfer grooves.
            let _ = write!(
                out,
                r##"<path d="M{} {}h42v38h38v42h-38v38h-42v-38h-38v-42h38Z" fill="{base_fill}" stroke="{base_stroke}" stroke-width="3.8" stroke-linejoin="round"/><path d="M{dx} {}V{}M{dx} {}V{}M{} {dy}H{}M{} {dy}H{}" stroke="#ffffff" stroke-opacity="0.2" stroke-width="3" stroke-linecap="round"/><circle cx="{dx}" cy="{dy}" r="11" fill="{}" stroke="{}" stroke-width="2"/>"##,
                dx - 21.0,
                dy - 59.0,
                dy - 48.0,
                dy - 30.0,
                dy + 30.0,
                dy + 48.0,
                dx - 48.0,
                dx - 30.0,
                dx + 30.0,
                dx + 48.0,
                colours.body,
                colours.outline
            );
            if let Some(arm) = single_dpad {
                write_single_dpad_arm(out, dx, dy, arm, colours);
            }
        }
    }
}

fn write_single_dpad_arm(out: &mut String, dx: f32, dy: f32, arm: PadButton, colours: &Colours) {
    let (rx, ry, rw, rh, arrow) = match arm {
        PadButton::DPadUp => (
            dx - 20.0,
            dy - 58.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 9.0,
                dy - 34.0,
                dx,
                dy - 46.0,
                dx + 9.0,
                dy - 34.0
            ),
        ),
        PadButton::DPadDown => (
            dx - 20.0,
            dy + 18.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 9.0,
                dy + 34.0,
                dx,
                dy + 46.0,
                dx + 9.0,
                dy + 34.0
            ),
        ),
        PadButton::DPadLeft => (
            dx - 58.0,
            dy - 20.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx - 34.0,
                dy - 9.0,
                dx - 46.0,
                dy,
                dx - 34.0,
                dy + 9.0
            ),
        ),
        _ => (
            dx + 18.0,
            dy - 20.0,
            40.0,
            40.0,
            format!(
                "M{} {}L{} {}L{} {}",
                dx + 34.0,
                dy - 9.0,
                dx + 46.0,
                dy,
                dx + 34.0,
                dy + 9.0
            ),
        ),
    };
    let _ = write!(
        out,
        r##"<rect x="{rx}" y="{ry}" width="{rw}" height="{rh}" rx="9" fill="{}" stroke="{}" stroke-width="3"/><path d="{arrow}" fill="none" stroke="{}" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>"##,
        colours.active, colours.active, colours.body
    );
}

fn write_face_buttons<'a>(
    out: &mut String,
    shape: Shape,
    style_of: &impl Fn(Part) -> (&'a str, &'a str),
) {
    let radius = if shape == Shape::Nintendo {
        FACE_R + 2.0
    } else {
        FACE_R
    };
    for button in [
        PadButton::South,
        PadButton::East,
        PadButton::West,
        PadButton::North,
    ] {
        let part = Part::Button(button);
        let (x, y) = centre(shape, part);
        let (fill, stroke) = style_of(part);
        let hi_x1 = x - radius * 0.52;
        let hi_y1 = y - radius * 0.52;
        let hi_x2 = x + radius * 0.45;
        let hi_y2 = y - radius * 0.56;
        let arc_r = radius * 0.72;
        let _ = write!(
            out,
            r##"<circle cx="{x}" cy="{sy}" r="{sr}" fill="#000000" opacity="0.32"/><circle cx="{x}" cy="{y}" r="{radius}" fill="{fill}" stroke="{stroke}" stroke-width="3.8"/><circle cx="{x}" cy="{y}" r="{ir}" fill="url(#dome-hi)" opacity="0.65"/><path d="M{hi_x1} {hi_y1}A{arc_r} {arc_r} 0 0 1 {hi_x2} {hi_y2}" fill="none" stroke="#ffffff" stroke-opacity="0.32" stroke-width="2.4" stroke-linecap="round"/>"##,
            sy = y + 3.0,
            sr = radius + 2.5,
            ir = radius - 2.0,
        );
    }
}

fn write_system_buttons<'a>(
    out: &mut String,
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
    style_of: &impl Fn(Part) -> (&'a str, &'a str),
) {
    // Guide / PS / Home button with family emblem and optional '+' chord badge.
    {
        let part = Part::Button(PadButton::Guide);
        let (x, y) = centre(shape, part);
        let (fill, stroke) = style_of(part);
        let emblem = if active.contains(&part) || chord_guide {
            colours.body.as_str()
        } else if lit.contains(&part) {
            colours.lit_stroke.as_str()
        } else {
            colours.outline.as_str()
        };
        let r = match shape {
            Shape::Offset => 32.0,
            Shape::Nintendo => 26.0,
            Shape::PlayStation => 28.0,
        };
        let _ = write!(
            out,
            r##"<circle cx="{x}" cy="{y}" r="{sr}" fill="{body}" stroke="{ring_s}" stroke-width="2.5"/><circle cx="{x}" cy="{y}" r="{r}" fill="{fill}" stroke="{stroke}" stroke-width="3.8"/><circle cx="{x}" cy="{y}" r="{ir}" fill="url(#dome-hi)" opacity="0.65"/>"##,
            sr = r + 6.0,
            body = colours.body,
            ring_s = if shape == Shape::Nintendo {
                "url(#metal-collar)"
            } else {
                colours.outline.as_str()
            },
            ir = r - 2.0
        );
        match shape {
            Shape::Offset => {
                // Stylized Xbox Nexus curved X cuts.
                let _ = write!(
                    out,
                    r##"<path d="M{} {}C{} {} {} {} {} {}M{} {}C{} {} {} {} {} {}" fill="none" stroke="{emblem}" stroke-width="4" stroke-linecap="round"/>"##,
                    x - 14.0,
                    y - 14.0,
                    x - 3.0,
                    y - 5.0,
                    x + 3.0,
                    y + 5.0,
                    x + 14.0,
                    y + 14.0,
                    x + 14.0,
                    y - 14.0,
                    x + 3.0,
                    y - 5.0,
                    x - 3.0,
                    y + 5.0,
                    x - 14.0,
                    y + 14.0
                );
            }
            Shape::Nintendo => {
                // Clean Home house emblem.
                let _ = write!(
                    out,
                    r##"<path d="M{} {}L{x} {}L{} {}M{} {}V{}H{}V{}" fill="none" stroke="{emblem}" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>"##,
                    x - 10.0,
                    y,
                    y - 10.0,
                    x + 10.0,
                    y,
                    x - 7.0,
                    y - 1.0,
                    y + 9.0,
                    x + 7.0,
                    y - 1.0
                );
            }
            Shape::PlayStation => {
                let _ = write!(
                    out,
                    r##"<circle cx="{x}" cy="{y}" r="11" fill="none" stroke="{emblem}" stroke-width="3.2"/><circle cx="{x}" cy="{y}" r="3.5" fill="{emblem}"/>"##,
                );
            }
        }
        if chord_guide {
            let bx = x + 28.0;
            let by = y - 24.0;
            let _ = write!(
                out,
                r##"<circle cx="{bx}" cy="{by}" r="15" fill="{}" stroke="{}" stroke-width="3"/><path d="M{} {by}h12M{bx} {}v12" stroke="{}" stroke-width="3.5" stroke-linecap="round"/>"##,
                colours.body,
                colours.active,
                bx - 6.0,
                by - 6.0,
                colours.active
            );
        }
    }

    // Select (View / Create / -) and Start (Menu / Options / +).
    for button in [PadButton::Select, PadButton::Start] {
        let part = Part::Button(button);
        let (x, y) = centre(shape, part);
        let (fill, stroke) = style_of(part);
        let glyph_color = if active.contains(&part) {
            colours.body.as_str()
        } else {
            colours.outline.as_str()
        };
        match shape {
            Shape::PlayStation => {
                // Angled sleek Create / Options vertical pills flanking touchpad.
                let rot = if button == PadButton::Select { -11 } else { 11 };
                let _ = write!(
                    out,
                    r##"<rect x="{}" y="{}" width="22" height="44" rx="11" transform="rotate({rot} {x} {y})" fill="{fill}" stroke="{stroke}" stroke-width="3.5"/>"##,
                    x - 11.0,
                    y - 22.0
                );
            }
            Shape::Nintendo => {
                // Round Minus (-) and Plus (+) buttons.
                let _ = write!(
                    out,
                    r##"<circle cx="{x}" cy="{y}" r="22" fill="{fill}" stroke="{stroke}" stroke-width="3.5"/>"##,
                );
                if button == PadButton::Select {
                    let _ = write!(
                        out,
                        r##"<line x1="{}" y1="{y}" x2="{}" y2="{y}" stroke="{glyph_color}" stroke-width="3.8" stroke-linecap="round"/>"##,
                        x - 9.0,
                        x + 9.0
                    );
                } else {
                    let _ = write!(
                        out,
                        r##"<path d="M{} {y}H{}M{x} {}V{}" stroke="{glyph_color}" stroke-width="3.8" stroke-linecap="round"/>"##,
                        x - 9.0,
                        x + 9.0,
                        y - 9.0,
                        y + 9.0
                    );
                }
            }
            Shape::Offset => {
                // Round Xbox View & Menu buttons with clean hardware icons.
                let _ = write!(
                    out,
                    r##"<circle cx="{x}" cy="{y}" r="22" fill="{fill}" stroke="{stroke}" stroke-width="3.5"/>"##,
                );
                if button == PadButton::Select {
                    let _ = write!(
                        out,
                        r##"<rect x="{}" y="{}" width="13" height="10" rx="2" fill="none" stroke="{glyph_color}" stroke-width="2.4"/><rect x="{}" y="{}" width="13" height="10" rx="2" fill="{fill}" stroke="{glyph_color}" stroke-width="2.4"/>"##,
                        x - 10.0,
                        y - 8.0,
                        x - 3.0,
                        y - 2.0
                    );
                } else {
                    let _ = write!(
                        out,
                        r##"<path d="M{} {}H{}M{} {y}H{}M{} {}H{}" stroke="{glyph_color}" stroke-width="2.8" stroke-linecap="round"/>"##,
                        x - 9.0,
                        y - 6.5,
                        x + 9.0,
                        x - 9.0,
                        x + 9.0,
                        x - 9.0,
                        y + 6.5,
                        x + 9.0
                    );
                }
            }
        }
    }
}

fn write_active_halos(out: &mut String, shape: Shape, colours: &Colours, active: &[Part]) {
    let (dx, dy) = centres(shape).dpad;
    let active_dpads: Vec<PadButton> = active
        .iter()
        .filter_map(|p| match *p {
            Part::Button(
                b @ (PadButton::DPadUp
                | PadButton::DPadDown
                | PadButton::DPadLeft
                | PadButton::DPadRight),
            ) => Some(b),
            _ => None,
        })
        .collect();
    let single_dpad = match active_dpads.as_slice() {
        [only] => Some(*only),
        _ => None,
    };

    let mut ringed_dpad = false;
    for &part in active {
        if is_dpad(part) {
            if !ringed_dpad {
                ringed_dpad = true;
                if let Some(arm) = single_dpad {
                    let (ax, ay) = centre(shape, Part::Button(arm));
                    let _ = write!(
                        out,
                        r##"<circle cx="{ax}" cy="{ay}" r="34" fill="none" stroke="{}" stroke-width="15" opacity="0.22"/><circle cx="{ax}" cy="{ay}" r="34" fill="none" stroke="{}" stroke-width="7"/>"##,
                        colours.active, colours.ring
                    );
                } else {
                    let _ = write!(
                        out,
                        r##"<circle cx="{dx}" cy="{dy}" r="76" fill="none" stroke="{}" stroke-width="16" opacity="0.22"/><circle cx="{dx}" cy="{dy}" r="76" fill="none" stroke="{}" stroke-width="7"/>"##,
                        colours.active, colours.ring
                    );
                }
            }
            continue;
        }
        let (x, y) = centre(shape, part);
        let glow = colours.active.as_str();
        let ring = colours.ring.as_str();
        let _ = match part {
            Part::LeftStick
            | Part::RightStick
            | Part::Button(PadButton::LeftStickClick | PadButton::RightStickClick) => write!(
                out,
                r##"<circle cx="{x}" cy="{y}" r="{r}" fill="none" stroke="{glow}" stroke-width="16" opacity="0.22"/><circle cx="{x}" cy="{y}" r="{r}" fill="none" stroke="{ring}" stroke-width="7"/>"##,
                r = STICK_R + 14.0
            ),
            Part::Button(PadButton::LeftTrigger | PadButton::RightTrigger) => write!(
                out,
                r##"<rect x="{rx}" y="{ry}" width="150" height="72" rx="22" fill="none" stroke="{glow}" stroke-width="14" opacity="0.22"/><rect x="{rx}" y="{ry}" width="150" height="72" rx="22" fill="none" stroke="{ring}" stroke-width="6"/>"##,
                rx = x - 75.0,
                ry = y - 36.0
            ),
            Part::Button(PadButton::LeftShoulder | PadButton::RightShoulder) => write!(
                out,
                r##"<rect x="{rx}" y="{ry}" width="204" height="68" rx="34" fill="none" stroke="{glow}" stroke-width="14" opacity="0.22"/><rect x="{rx}" y="{ry}" width="204" height="68" rx="34" fill="none" stroke="{ring}" stroke-width="6"/>"##,
                rx = x - 102.0,
                ry = y - 34.0
            ),
            Part::Button(PadButton::Select | PadButton::Start) => write!(
                out,
                r##"<circle cx="{x}" cy="{y}" r="34" fill="none" stroke="{glow}" stroke-width="14" opacity="0.22"/><circle cx="{x}" cy="{y}" r="34" fill="none" stroke="{ring}" stroke-width="6"/>"##
            ),
            Part::Button(_) => write!(
                out,
                r##"<circle cx="{x}" cy="{y}" r="48" fill="none" stroke="{glow}" stroke-width="16" opacity="0.22"/><circle cx="{x}" cy="{y}" r="48" fill="none" stroke="{ring}" stroke-width="7"/>"##
            ),
        };
    }
}

/// Build the front-view controller SVG for `shape`.
pub(super) fn render(
    shape: Shape,
    colours: &Colours,
    lit: &[Part],
    active: &[Part],
    chord_guide: bool,
) -> String {
    let style_of = |part: Part| -> (&str, &str) {
        let is_active =
            active.contains(&part) || (chord_guide && part == Part::Button(PadButton::Guide));
        if is_active {
            (colours.active.as_str(), colours.active.as_str())
        } else if lit.contains(&part) {
            (colours.lit.as_str(), colours.lit_stroke.as_str())
        } else {
            (colours.part.as_str(), colours.outline.as_str())
        }
    };

    let (w, h) = RASTER;
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {WIDTH} {HEIGHT}">"##
    );

    write_defs(&mut out, colours);
    write_rear_triggers(&mut out, shape, &style_of);
    let _ = write!(out, r##"<g transform="translate(0 {BODY_Y_SHIFT})">"##);
    write_bumpers(&mut out, shape, &style_of);
    write_body_shell(&mut out, shape, colours);
    out.push_str("</g>");
    write_sticks(&mut out, shape, colours, lit, active);
    write_dpad(&mut out, shape, colours, lit, active);
    write_face_buttons(&mut out, shape, &style_of);
    write_system_buttons(
        &mut out,
        shape,
        colours,
        lit,
        active,
        chord_guide,
        &style_of,
    );
    write_active_halos(&mut out, shape, colours, active);

    out.push_str("</svg>");
    out
}
