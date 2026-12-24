//! Ludic visual card pickers for Big Picture Appearance (`Looks`, `Layout`,
//! `CoverShape`, `Theme`, and `Accent` swatches + continuous Hue slider)
//! rendered in a compact bottom translucent drawer so the live Home screen stays
//! visible behind.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, relative, rems,
};
use irori_ui::components::{
    bp_accent_swatch, bp_cover_shape_card, bp_layout_card, bp_look_card, bp_theme_card,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::hooks::BpHostAction;
use irori_ui_bigpicture::layout::{HomeLayout, Metrics};
use irori_ui_bigpicture::row_helpers::{bp_chip, bp_dot, bp_muted, bp_muted_xs, bp_title};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;
use irori_ui_bigpicture::theme::CoverShape;
use irori_ui_bigpicture::theme::looks::{
    LookPreset, accent_from_hue, accent_options, cover_shape_label,
};
use irori_ui_bigpicture::types::{EditorRow, PickerKind};

use crate::BpTuningView;

const HUE_SEGMENTS: u16 = 36;

/// Whether `kind` uses the ludic visual card drawer instead of a plain text list.
pub(super) fn is_visual_editor_picker(kind: &PickerKind) -> bool {
    matches!(
        kind,
        PickerKind::EditorChoice {
            row: EditorRow::Looks
                | EditorRow::Layout
                | EditorRow::CoverShape
                | EditorRow::Theme
                | EditorRow::Accent,
        }
    )
}

/// Column count for visual card grids, shared between explicit row rendering
/// and 2D gamepad/keyboard navigation (`Up`/`Down` step by `cols`).
pub(super) fn visual_picker_cols(row: EditorRow, m: Metrics) -> usize {
    let drawer_w = (m.width - 2.0 * m.gutter).min(56.0);
    let inner = (drawer_w - 2.5).max(12.0);
    let gap = 0.625_f32;
    let (card_w, max_cols) = match row {
        EditorRow::Looks => (11.4, 4.0_f32),
        EditorRow::Layout => (if m.compact { 7.6 } else { 8.6 }, 5.0),
        EditorRow::CoverShape => (if m.compact { 6.8 } else { 7.8 }, 4.0),
        EditorRow::Theme => (7.4, 6.0),
        _ => (2.0, 16.0),
    };
    ((inner + gap) / (card_w + gap))
        .floor()
        .clamp(1.0, max_cols) as usize
}

impl BpTuningView {
    pub(super) fn try_render_visual_picker(
        &self,
        state: &super::PickerState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let PickerKind::EditorChoice { row } = state.kind else {
            return None;
        };
        is_visual_editor_picker(&state.kind)
            .then(|| self.render_visual_editor_picker(row, state, c, m, cx))
    }

    pub(super) fn editor_apply_accent_hue(&mut self, hue_deg: u16, cx: &mut Context<Self>) {
        let deg = hue_deg % 360;
        if let Some(p) = self.picker.as_mut() {
            p.accent_hue_deg = deg;
        }
        self.host
            .run_app_action(BpHostAction::ApplyEditorAccentHue { hue_deg: deg }, cx);
        cx.notify();
    }

    fn visual_picker_cards(
        &self,
        row: EditorRow,
        state: &super::PickerState,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let kind = PickerKind::EditorChoice { row };
        let active_ix = state.ix;
        match row {
            EditorRow::Looks => LookPreset::ALL
                .into_iter()
                .enumerate()
                .map(|(ix, preset)| {
                    let k = kind.clone();
                    bp_look_card(
                        ("bp-vpick-look", ix),
                        preset.wireframe_id(),
                        preset.label(),
                        preset.description(),
                        (preset.tint_hsla(), preset.accent_hsla()),
                        ix == active_ix,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
                })
                .collect(),
            EditorRow::Layout => HomeLayout::VISIBLE
                .into_iter()
                .enumerate()
                .map(|(ix, layout)| {
                    let k = kind.clone();
                    bp_layout_card(
                        ("bp-vpick-layout", ix),
                        layout.id(),
                        layout.label(),
                        ix == active_ix,
                        m.compact,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
                })
                .collect(),
            EditorRow::CoverShape => CoverShape::ALL
                .into_iter()
                .enumerate()
                .map(|(ix, shape)| {
                    let k = kind.clone();
                    bp_cover_shape_card(
                        ("bp-vpick-shape", ix),
                        shape.id(),
                        cover_shape_label(shape),
                        ix == active_ix,
                        m.compact,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
                })
                .collect(),
            EditorRow::Theme => self
                .host
                .read_snapshot(cx)
                .editor_theme_choices
                .into_iter()
                .enumerate()
                .map(|(ix, choice)| {
                    let k = kind.clone();
                    bp_theme_card(
                        ("bp-vpick-theme", ix),
                        choice.label,
                        choice.bg,
                        choice.surface,
                        choice.accent,
                        ix == active_ix,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
                })
                .collect(),
            EditorRow::Accent => {
                let swatch_focus = !state.accent_hue_focus;
                let mut swatches = Vec::with_capacity(14);
                let k0 = kind.clone();
                swatches.push(
                    bp_accent_swatch(
                        "bp-vpick-acc-auto",
                        None,
                        true,
                        swatch_focus && active_ix == 0,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k0.clone(), 0, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element(),
                );
                for (i, rgb_opt) in accent_options().into_iter().enumerate() {
                    let ix = i + 1;
                    let k = kind.clone();
                    swatches.push(
                        bp_accent_swatch(
                            ("bp-vpick-acc", ix),
                            rgb_opt.map(|r| r.hsla()),
                            false,
                            swatch_focus && active_ix == ix,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_picker_selection(k.clone(), ix, window, cx);
                            this.host.refocus(window, cx);
                        }))
                        .into_any_element(),
                    );
                }
                swatches
            }
            _ => Vec::new(),
        }
    }

    fn render_accent_hue_bar(
        &self,
        hue_deg: u16,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let deg = hue_deg % 360;
        let rgb = accent_from_hue(deg);
        let frac = deg as f32 / 360.0;
        let segments = (0..HUE_SEGMENTS).map(|s| {
            let slice_deg = s * (360 / HUE_SEGMENTS);
            let slice_color = accent_from_hue(slice_deg).hsla();
            div()
                .id(("bp-hue-seg", s as usize))
                .flex_1()
                .h_full()
                .bg(slice_color)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.picker.as_mut() {
                        p.accent_hue_focus = true;
                    }
                    this.editor_apply_accent_hue(slice_deg, cx);
                    this.host.refocus(window, cx);
                }))
        });

        let kind = active_kind(cx);
        let hint_row = h_flex()
            .items_center()
            .gap_1p5()
            .child(glyph(GamepadInput::Left, kind, c, cx))
            .child(glyph(GamepadInput::Right, kind, c, cx))
            .child(bp_muted_xs(t("bigpicture.editor.accent_hue_slide"), c))
            .child(glyph(GamepadInput::PrevPage, kind, c, cx))
            .child(glyph(GamepadInput::NextPage, kind, c, cx))
            .child(bp_muted_xs(t("bigpicture.editor.accent_hue_fine"), c));
        v_flex()
            .id("bp-accent-hue-section")
            .w_full()
            .gap_2()
            .p_2p5()
            .rounded_xl()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.border.opacity(0.6)
            })
            .bg(if focused {
                c.primary.opacity(0.08)
            } else {
                c.background.opacity(0.28)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(bp_dot(0.85, rgb.hsla()))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.editor.accent_hue")),
                            )
                            .child(bp_chip(
                                SharedString::from(format!("{deg}° · {}", rgb.hex())),
                                c.muted,
                                c.foreground,
                            )),
                    )
                    .child(hint_row),
            )
            .child(
                div()
                    .id("bp-accent-hue-track-wrap")
                    .relative()
                    .w_full()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(14.))
                            .rounded_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(c.foreground.opacity(0.18))
                            .children(segments),
                    )
                    .child(
                        div()
                            .id("bp-accent-hue-thumb")
                            .absolute()
                            .left(relative(frac))
                            .ml(px(-11.))
                            .size(px(22.))
                            .rounded_full()
                            .bg(rgb.hsla())
                            .border_2()
                            .border_color(gpui_kit::white())
                            .shadow_md()
                            .when(focused, |d| d.size(px(24.)).ml(px(-12.))),
                    ),
            )
            .into_any_element()
    }

    /// Render the ludic visual card drawer for Appearance choices so the user
    /// sees miniature wireframes, silhouettes, theme cards, and tactile accent
    /// swatches while Home live-previews behind it.
    pub(super) fn render_visual_editor_picker(
        &self,
        row: EditorRow,
        state: &super::PickerState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = row.label();
        let subtitle = match row {
            EditorRow::Looks => Some(t("bigpicture.editor.looks_desc")),
            EditorRow::Layout => Some(t("bigpicture.editor.layout_visual_desc")),
            EditorRow::CoverShape => Some(t("bigpicture.editor.cover_shape_desc")),
            EditorRow::Accent => Some(t("bigpicture.editor.accent_visual_desc")),
            _ => None,
        };
        let cards = self.visual_picker_cards(row, state, m, cx);
        let body: AnyElement = if row == EditorRow::Accent {
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2p5()
                        .flex_wrap()
                        .items_center()
                        .children(cards),
                )
                .child(self.render_accent_hue_bar(
                    state.accent_hue_deg,
                    state.accent_hue_focus,
                    c,
                    cx,
                ))
                .into_any_element()
        } else {
            let cols = visual_picker_cols(row, m).max(1);
            let mut grid_rows = Vec::new();
            let mut iter = cards.into_iter();
            loop {
                let chunk: Vec<AnyElement> = iter.by_ref().take(cols).collect();
                if chunk.is_empty() {
                    break;
                }
                grid_rows.push(
                    h_flex()
                        .w_full()
                        .gap_2p5()
                        .items_stretch()
                        .children(chunk)
                        .into_any_element(),
                );
            }
            v_flex()
                .w_full()
                .gap_2p5()
                .children(grid_rows)
                .into_any_element()
        };

        let bg = bp_modal_surface(c, 0.86, 0.94, cx);
        let drawer = v_flex()
            .id("bp-visual-picker")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .max_w(rems((m.width - 2.0 * m.gutter).min(56.0)))
            .p_5()
            .gap_3p5()
            .rounded_2xl()
            .bg(bg)
            .border_1()
            .border_color(c.border.opacity(0.85))
            .shadow_2xl()
            .child(
                v_flex()
                    .gap_1()
                    .child(bp_title(title, c))
                    .children(subtitle.map(|s| bp_muted(s, c))),
            )
            .child(body);

        div()
            .id("bp-visual-picker-wrap")
            .absolute()
            .left_0()
            .right_0()
            .bottom(rems(m.hints + 1.0))
            .px(rems(m.gutter))
            .flex()
            .justify_center()
            .child(drawer)
            .into_any_element()
    }
}
