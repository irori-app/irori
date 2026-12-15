//! Studio controller chord preview card for `Settings -> Controller -> Shortcuts`:
//! renders the active controller family with studio lighting and highlights the
//! exact button or `Guide + button` chord when hovering any shortcut row.

use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, img, rems,
};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_bigpicture::overlay::support::Os;
use irori_core::settings::{HoldButton, OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::appearance::hex;
use crate::controller_map::overlay_shortcuts::chord_action_label;
use crate::controller_map::{guide_label, layout_family_name, render_text_keycap};
use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::{OverlayPanel, shows_replay_shortcut_row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HoveredShortcutRow {
    OpenWith,
    Switch,
    Screenshot,
    Moment,
    Volume,
    Replay,
}

fn push_unique(out: &mut Vec<Part>, part: Part) {
    if !out.contains(&part) {
        out.push(part);
    }
}

fn chord_parts(btn_id: Option<&str>, out: &mut Vec<Part>) {
    if let Some(btn) = btn_id.and_then(PadButton::from_any_id) {
        push_unique(out, Part::Button(PadButton::Guide));
        push_unique(out, Part::Button(btn));
    }
}

fn parts_for_row(row: HoveredShortcutRow, hold: HoldButton, overlay: &OverlayPrefs) -> Vec<Part> {
    let mut parts = Vec::with_capacity(4);
    match row {
        HoveredShortcutRow::OpenWith => match hold {
            HoldButton::Start => push_unique(&mut parts, Part::Button(PadButton::Start)),
            HoldButton::Select => push_unique(&mut parts, Part::Button(PadButton::Select)),
            HoldButton::Guide => push_unique(&mut parts, Part::Button(PadButton::Guide)),
            HoldButton::Off => {}
        },
        HoveredShortcutRow::Switch => {
            push_unique(&mut parts, Part::Button(PadButton::Select));
            push_unique(&mut parts, Part::Button(PadButton::Start));
        }
        HoveredShortcutRow::Screenshot => {
            chord_parts(
                overlay.chord_button(OverlayChordAction::Screenshot),
                &mut parts,
            );
        }
        HoveredShortcutRow::Moment => {
            chord_parts(overlay.chord_button(OverlayChordAction::Moment), &mut parts);
        }
        HoveredShortcutRow::Volume => {
            if let Some(mode) = overlay.volume_chord_mode() {
                push_unique(&mut parts, Part::Button(PadButton::Guide));
                match mode {
                    VolumeChordMode::DPadVertical => {
                        push_unique(&mut parts, Part::Button(PadButton::DPadUp));
                        push_unique(&mut parts, Part::Button(PadButton::DPadDown));
                    }
                    VolumeChordMode::DPadHorizontal => {
                        push_unique(&mut parts, Part::Button(PadButton::DPadLeft));
                        push_unique(&mut parts, Part::Button(PadButton::DPadRight));
                    }
                    VolumeChordMode::Shoulders => {
                        push_unique(&mut parts, Part::Button(PadButton::LeftShoulder));
                        push_unique(&mut parts, Part::Button(PadButton::RightShoulder));
                    }
                }
            }
        }
        HoveredShortcutRow::Replay => {
            chord_parts(overlay.chord_button(OverlayChordAction::Clip), &mut parts);
        }
    }
    parts
}

fn all_shortcut_parts(hold: HoldButton, overlay: &OverlayPrefs, include_replay: bool) -> Vec<Part> {
    let mut parts = Vec::with_capacity(10);
    let rows = [
        HoveredShortcutRow::OpenWith,
        HoveredShortcutRow::Switch,
        HoveredShortcutRow::Screenshot,
        HoveredShortcutRow::Moment,
        HoveredShortcutRow::Volume,
    ];
    for row in rows {
        for p in parts_for_row(row, hold, overlay) {
            push_unique(&mut parts, p);
        }
    }
    if include_replay {
        for p in parts_for_row(HoveredShortcutRow::Replay, hold, overlay) {
            push_unique(&mut parts, p);
        }
    }
    parts
}

fn hovered_caption(
    row: HoveredShortcutRow,
    hold: HoldButton,
    overlay: &OverlayPrefs,
    shown: ControllerKind,
) -> (SharedString, SharedString) {
    let guide = guide_label(shown);
    match row {
        HoveredShortcutRow::OpenWith => {
            let combo: SharedString = match hold {
                HoldButton::Start => format!(
                    "{} {}",
                    t("settings.overlay.trigger_hold"),
                    shown.button_label(PadButton::Start)
                )
                .into(),
                HoldButton::Select => format!(
                    "{} {}",
                    t("settings.overlay.trigger_hold"),
                    shown.button_label(PadButton::Select)
                )
                .into(),
                HoldButton::Guide => {
                    format!("{} {guide}", t("settings.overlay.trigger_press")).into()
                }
                HoldButton::Off => t("settings.controller_map.overview.off"),
            };
            (combo, t("settings.overlay.open_with"))
        }
        HoveredShortcutRow::Switch => (
            format!(
                "{} + {}",
                shown.button_label(PadButton::Select),
                shown.button_label(PadButton::Start)
            )
            .into(),
            t("settings.overlay.switch_game_bp"),
        ),
        HoveredShortcutRow::Screenshot => {
            let combo = overlay
                .chord_button(OverlayChordAction::Screenshot)
                .and_then(PadButton::from_any_id)
                .map_or_else(
                    || t("settings.controller_map.overview.off"),
                    |b| format!("{guide} + {}", shown.button_label(b)).into(),
                );
            (combo, chord_action_label(OverlayChordAction::Screenshot))
        }
        HoveredShortcutRow::Moment => {
            let combo = overlay
                .chord_button(OverlayChordAction::Moment)
                .and_then(PadButton::from_any_id)
                .map_or_else(
                    || t("settings.controller_map.overview.off"),
                    |b| format!("{guide} + {}", shown.button_label(b)).into(),
                );
            (combo, chord_action_label(OverlayChordAction::Moment))
        }
        HoveredShortcutRow::Volume => {
            let combo: SharedString = match overlay.volume_chord_mode() {
                Some(VolumeChordMode::DPadVertical) => format!("{guide} + ↑ / ↓").into(),
                Some(VolumeChordMode::DPadHorizontal) => format!("{guide} + ← / →").into(),
                Some(VolumeChordMode::Shoulders) => format!(
                    "{guide} + {} / {}",
                    shown.button_label(PadButton::LeftShoulder),
                    shown.button_label(PadButton::RightShoulder)
                )
                .into(),
                None => t("settings.controller_map.overview.off"),
            };
            (combo, t("settings.controller_map.overview.action_volume"))
        }
        HoveredShortcutRow::Replay => {
            let combo = overlay
                .chord_button(OverlayChordAction::Clip)
                .and_then(PadButton::from_any_id)
                .map_or_else(
                    || t("settings.controller_map.overview.off"),
                    |b| format!("{guide} + {}", shown.button_label(b)).into(),
                );
            (combo, chord_action_label(OverlayChordAction::Clip))
        }
    }
}

impl OverlayPanel {
    /// Cached static base SVG rasterized at most once per `(Shape, Colours)`.
    fn base_svg_image(&mut self, shape: Shape, colours: &Colours, cx: &mut App) -> Arc<Image> {
        let key = (shape, colours.clone());
        if let Some(existing) = self.base_svgs.get(&key) {
            return Arc::clone(existing);
        }
        let svg = drawing::svg_base(shape, colours);
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        if self.base_svgs.len() >= 12 {
            let window_handle = self.window_handle;
            let evicted: Vec<Arc<Image>> = self.base_svgs.drain().map(|(_, old)| old).collect();
            if let Some(wh) = window_handle {
                cx.defer(move |cx| {
                    for old in evicted {
                        irori_ui::art::drop_image_asset_in(old, wh, cx);
                    }
                });
            }
        }
        self.base_svgs.insert(key, Arc::clone(&image));
        image
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_controller_preview_card(
        &mut self,
        shown: ControllerKind,
        hold: HoldButton,
        overlay: &OverlayPrefs,
        os: Os,
        svg_w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted_fg, primary, primary_fg, border, body, muted, ring) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.primary_foreground,
            theme.border,
            theme.secondary,
            theme.muted,
            theme.ring,
        );
        let hairline = hairline_color(cx);
        let shape = Shape::of(shown);
        let studio_body = body.blend(fg.opacity(0.095));
        let studio_outline = border.blend(fg.opacity(0.24));
        let studio_part = muted.blend(fg.opacity(0.055));
        let halo_outer = fg.opacity(0.026);
        let halo_inner = primary.opacity(0.045);

        let colours = Colours {
            body: hex(studio_body),
            outline: hex(studio_outline),
            part: hex(studio_part),
            lit: hex(studio_body.blend(primary.opacity(0.26))),
            lit_stroke: hex(studio_body.blend(primary.opacity(0.74))),
            active: hex(primary),
            ring: hex(ring),
        };
        let cur_image = self.base_svg_image(shape, &colours, cx);
        let svg_h = svg_w * drawing::HEIGHT / drawing::WIDTH;

        let include_replay = shows_replay_shortcut_row(os);
        let lit_parts = all_shortcut_parts(hold, overlay, include_replay);
        let active_parts = self
            .hovered_row
            .map(|r| parts_for_row(r, hold, overlay))
            .unwrap_or_default();
        let has_focus = self.hovered_row.is_some();

        // Find the most specific shortcut row owned by a button for 2-way hover.
        let row_for_part = |part: Part| -> Option<HoveredShortcutRow> {
            if part == Part::Button(PadButton::Guide) {
                return (hold == HoldButton::Guide).then_some(HoveredShortcutRow::OpenWith);
            }
            let candidates = [
                HoveredShortcutRow::Screenshot,
                HoveredShortcutRow::Moment,
                HoveredShortcutRow::Volume,
                HoveredShortcutRow::Replay,
                HoveredShortcutRow::Switch,
                HoveredShortcutRow::OpenWith,
            ];
            candidates.into_iter().find(|&row| {
                (row != HoveredShortcutRow::Replay || include_replay)
                    && parts_for_row(row, hold, overlay).contains(&part)
            })
        };

        let mut markers: Vec<AnyElement> = Vec::with_capacity(lit_parts.len() * 3);
        for (idx, part) in lit_parts.iter().enumerate() {
            let Part::Button(button) = *part else {
                continue;
            };
            let (sx, sy) = drawing::spot(shape, *part);
            let is_active = active_parts.contains(part);
            let (mw, mh) = match button {
                PadButton::LeftTrigger | PadButton::RightTrigger => (svg_w * 0.145, svg_h * 0.082),
                PadButton::LeftShoulder | PadButton::RightShoulder => {
                    (svg_w * 0.168, svg_h * 0.068)
                }
                PadButton::Guide => (svg_w * 0.064, svg_w * 0.064),
                PadButton::Select | PadButton::Start => (svg_w * 0.054, svg_w * 0.054),
                PadButton::DPadUp
                | PadButton::DPadDown
                | PadButton::DPadLeft
                | PadButton::DPadRight => (svg_w * 0.052, svg_w * 0.052),
                _ => (svg_w * 0.070, svg_w * 0.070),
            };
            let is_under = matches!(
                button,
                PadButton::Select | PadButton::Start | PadButton::Guide
            );
            let is_dpad = matches!(
                button,
                PadButton::DPadUp
                    | PadButton::DPadDown
                    | PadButton::DPadLeft
                    | PadButton::DPadRight
            );
            let label = shown.button_label(button);
            let top_y = if matches!(button, PadButton::LeftTrigger | PadButton::RightTrigger) {
                svg_h * (sy + 0.008) - mh * 0.5
            } else {
                svg_h * sy - mh * 0.5
            };

            if is_active {
                let pad = 0.28;
                markers.push(
                    div()
                        .absolute()
                        .left(rems(svg_w * sx - mw * 0.5 - pad))
                        .top(rems(top_y - pad))
                        .w(rems(mw + pad * 2.0))
                        .h(rems(mh + pad * 2.0))
                        .rounded_full()
                        .bg(primary.opacity(0.28))
                        .border_1()
                        .border_color(primary.opacity(0.75))
                        .into_any_element(),
                );
            }

            let target_row = row_for_part(*part);
            let mut dot = div()
                .id(ElementId::Name(format!("overlay-preview-btn-{idx}").into()))
                .absolute()
                .left(rems(svg_w * sx - mw * 0.5))
                .top(rems(top_y))
                .w(rems(mw))
                .h(rems(mh))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .when(is_active, |el| {
                    el.bg(primary)
                        .border_2()
                        .border_color(ring)
                        .text_color(primary_fg)
                })
                .when(!is_active && !has_focus, |el| {
                    el.bg(primary.opacity(0.14))
                        .border_1()
                        .border_color(primary.opacity(0.55))
                        .text_color(fg)
                })
                .when(!is_active && has_focus, |el| {
                    el.bg(body.opacity(0.25))
                        .border_1()
                        .border_color(border.opacity(0.35))
                        .text_color(muted_fg.opacity(0.35))
                })
                .when(!is_under && !is_dpad, |el| {
                    el.when(svg_w >= 28.0, |d| d.text_sm())
                        .when(svg_w < 28.0, |d| d.text_xs())
                        .font_bold()
                        .child(label)
                })
                .when(is_dpad, |el| {
                    let arrow = match button {
                        PadButton::DPadUp => "↑",
                        PadButton::DPadDown => "↓",
                        PadButton::DPadLeft => "←",
                        PadButton::DPadRight => "→",
                        _ => "",
                    };
                    el.text_xs().font_bold().child(arrow)
                });
            if let Some(row_kind) = target_row {
                dot = dot.on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                    if *is_hovered {
                        if this.hovered_row != Some(row_kind) {
                            this.hovered_row = Some(row_kind);
                            cx.notify();
                        }
                    } else if this.hovered_row == Some(row_kind) {
                        this.hovered_row = None;
                        cx.notify();
                    }
                }));
            }
            markers.push(dot.into_any_element());

            if is_under {
                let (lx, ly) = drawing::label_spot(shape, *part);
                markers.push(
                    div()
                        .absolute()
                        .left(rems(svg_w * lx - 2.2))
                        .top(rems(svg_h * ly - 0.55))
                        .w(rems(4.4))
                        .h(rems(1.1))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .when(is_active, |d| d.font_bold().text_color(primary))
                        .when(!is_active && !has_focus, |d| d.text_color(muted_fg))
                        .when(!is_active && has_focus, |d| {
                            d.text_color(muted_fg.opacity(0.35))
                        })
                        .child(label)
                        .into_any_element(),
                );
            }
        }

        let diagram = div()
            .image_cache(self.images.clone())
            .relative()
            .w(rems(svg_w))
            .h(rems(svg_h))
            .child(
                div()
                    .absolute()
                    .left(rems(-svg_w * 0.08))
                    .top(rems(svg_h * 0.04))
                    .w(rems(svg_w * 1.16))
                    .h(rems(svg_h * 0.88))
                    .rounded_full()
                    .bg(halo_outer),
            )
            .child(
                div()
                    .absolute()
                    .left(rems(svg_w * 0.08))
                    .top(rems(svg_h * 0.14))
                    .w(rems(svg_w * 0.84))
                    .h(rems(svg_h * 0.66))
                    .rounded_full()
                    .bg(halo_inner),
            )
            .child(img(cur_image).size_full())
            .children(markers);

        let footer_content = if let Some(row) = self.hovered_row {
            let (combo, label) = hovered_caption(row, hold, overlay, shown);
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap_2p5()
                .child(render_text_keycap(combo, cx))
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(fg)
                        .truncate()
                        .child(label),
                )
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .truncate()
                        .child(t("settings.group.overlay")),
                )
        };

        group_panel(cx)
            .debug_selector(|| "overlay-controller-preview".into())
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(has_focus, |d| d.border_color(primary.opacity(0.45)))
            .child(
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(hairline)
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg)
                            .child(layout_family_name(shown)),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(CAPSULE_RADIUS)
                            .bg(primary.opacity(0.12))
                            .text_xs()
                            .font_medium()
                            .text_color(primary)
                            .child(guide_label(shown)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .px_4()
                    .py_5()
                    .child(diagram),
            )
            .child(
                div()
                    .w_full()
                    .px_3p5()
                    .py_2p5()
                    .border_t_1()
                    .border_color(hairline)
                    .when(has_focus, |d| d.bg(primary.opacity(0.08)))
                    .child(footer_content),
            )
            .into_any_element()
    }
}
