//! Ludic visual card pickers for Big Picture Appearance (`Looks`, `Layout`,
//! `CoverShape`, `Theme`, and `Accent` swatches + continuous Hue slider)
//! rendered in a compact bottom translucent drawer so the live Home screen stays
//! visible behind.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::{bp_accent_swatch, bp_cover_shape_card, bp_theme_card};
use irori_ui::i18n::t;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::backdrop_style::{
    BACKDROP_OPACITY_PRESETS, BackdropBlur, backdrop_opacity_label,
};
use irori_ui_bigpicture::hooks::BpHostAction;
use irori_ui_bigpicture::layout::{HomeLayout, Metrics};
use irori_ui_bigpicture::row_helpers::{bp_dot, bp_muted, bp_muted_xs, bp_title};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;
use irori_ui_bigpicture::theme::CoverShape;
use irori_ui_bigpicture::theme::looks::{LookPreset, accent_options, cover_shape_label};
use irori_ui_bigpicture::types::{EditorRow, PickerKind};

use crate::BpTuningView;

mod gallery;
mod sliders;

fn drawer_width(row: EditorRow, m: Metrics) -> f32 {
    let room = (m.width - 2. * m.gutter).max(1.);
    let limit = match row {
        EditorRow::Looks | EditorRow::Layout if room >= 70. => 77.,
        EditorRow::Looks | EditorRow::Layout => 47.,
        EditorRow::CoverShape => 39.,
        EditorRow::Theme | EditorRow::BackdropBlur => 47.,
        EditorRow::Accent => 43.,
        _ => 42.,
    };
    room.min(limit)
}

/// Whether `kind` uses the ludic visual card drawer instead of a plain text list.
pub(crate) fn is_visual_editor_picker(kind: &PickerKind) -> bool {
    matches!(
        kind,
        PickerKind::EditorChoice {
            row: EditorRow::Looks
                | EditorRow::Layout
                | EditorRow::CoverShape
                | EditorRow::Theme
                | EditorRow::Accent
                | EditorRow::BackdropBlur
                | EditorRow::BackdropOpacity,
        }
    )
}

/// Column count for visual card grids, shared between explicit row rendering
/// and 2D gamepad/keyboard navigation (`Up`/`Down` step by `cols`).
pub(super) fn visual_picker_cols(row: EditorRow, m: Metrics) -> usize {
    let w = drawer_width(row, m);
    match row {
        EditorRow::Looks | EditorRow::Layout if w >= 70. => 8,
        EditorRow::Looks | EditorRow::Layout => {
            if w >= 29. {
                4
            } else {
                2
            }
        }
        EditorRow::CoverShape | EditorRow::Theme | EditorRow::BackdropBlur => {
            if w >= 35. {
                4
            } else {
                2
            }
        }
        _ => 16,
    }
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

    pub(super) fn editor_apply_backdrop_opacity(
        &mut self,
        opacity: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let clamped = opacity.map(|p| p.min(100));
        if let Some(p) = self.picker.as_mut()
            && let Some(pct) = clamped
        {
            p.backdrop_opacity_pct = pct;
        }
        self.host.run_app_action(
            BpHostAction::ApplyEditorBackdropOpacity { opacity: clamped },
            cx,
        );
        cx.notify();
    }

    fn visual_picker_cards(
        &self,
        row: EditorRow,
        state: &super::PickerState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let kind = PickerKind::EditorChoice { row };
        let active_ix = state.ix;
        match row {
            EditorRow::Looks | EditorRow::Layout => {
                let is_look = row == EditorRow::Looks;
                let id = if is_look {
                    "bp-vpick-look"
                } else {
                    "bp-vpick-layout"
                };
                let samples =
                    LookPreset::ALL
                        .into_iter()
                        .filter(|_| is_look)
                        .map(|preset| gallery::Sample {
                            layout: preset.layout,
                            label: preset.label(),
                            tint: preset.tint_hsla(),
                            accent: preset.accent_hsla(),
                        })
                        .chain(HomeLayout::VISIBLE.into_iter().filter(|_| !is_look).map(
                            |layout| gallery::Sample {
                                layout,
                                label: layout.label(),
                                tint: None,
                                accent: None,
                            },
                        ));
                samples
                    .enumerate()
                    .map(|(ix, sample)| {
                        let k = kind.clone();
                        sample
                            .card((id, ix), ix == active_ix, c, m.compact)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_picker_selection(k.clone(), ix, window, cx);
                                this.host.refocus(window, cx);
                            }))
                            .into_any_element()
                    })
                    .collect()
            }
            EditorRow::CoverShape => CoverShape::ALL
                .into_iter()
                .enumerate()
                .map(|(ix, shape)| {
                    let k = kind.clone();
                    let name = cover_shape_label(shape);
                    bp_cover_shape_card(
                        ("bp-vpick-shape", ix),
                        shape.id(),
                        cover_shape_label(shape),
                        ix == active_ix,
                        m.compact,
                        cx,
                    )
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .aria_label(name)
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
                    let name = choice.label.clone();
                    bp_theme_card(
                        ("bp-vpick-theme", ix),
                        choice.label,
                        choice.bg,
                        choice.surface,
                        choice.accent,
                        ix == active_ix,
                        cx,
                    )
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .aria_label(name)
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
                    .size(rems(2.15))
                    .aria_label(t("bigpicture.editor.accent_auto"))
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
                        .size(rems(2.15))
                        .aria_label(rgb_opt.map_or_else(
                            || t("bigpicture.editor.color_default"),
                            |rgb| rgb.hex().into(),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_picker_selection(k.clone(), ix, window, cx);
                            this.host.refocus(window, cx);
                        }))
                        .into_any_element(),
                    );
                }
                swatches
            }
            EditorRow::BackdropBlur => self.render_backdrop_blur_cards(active_ix, c, cx),
            EditorRow::BackdropOpacity => self.render_backdrop_opacity_chips(
                active_ix,
                !state.backdrop_opacity_slider_focus,
                c,
                cx,
            ),
            _ => Vec::new(),
        }
    }

    fn render_backdrop_blur_cards(
        &self,
        active_ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let kind = PickerKind::EditorChoice {
            row: EditorRow::BackdropBlur,
        };
        BackdropBlur::ALL
            .into_iter()
            .enumerate()
            .map(|(ix, blur)| {
                let k = kind.clone();
                let active = ix == active_ix;
                let (bg, bd) = if active {
                    (c.primary.opacity(0.18), c.primary)
                } else {
                    (c.foreground.opacity(0.05), c.border.opacity(0.6))
                };
                let bars: [f32; 3] = match blur {
                    BackdropBlur::Auto => [0.75, 0.45, 0.25],
                    BackdropBlur::Off => [0.95, 0.95, 0.95],
                    BackdropBlur::Standard => [0.60, 0.45, 0.30],
                    BackdropBlur::Soft => [0.30, 0.22, 0.14],
                };
                v_flex()
                    .id(("bp-vpick-blur", ix))
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .gap_2()
                    .rounded_xl()
                    .bg(bg)
                    .border_2()
                    .border_color(bd)
                    .cursor_pointer()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .h(rems(0.42))
                            .children(bars.into_iter().map(|alpha| {
                                div().flex_1().h_full().rounded_full().bg(if active {
                                    c.primary.opacity(alpha)
                                } else {
                                    c.foreground.opacity(alpha * 0.65)
                                })
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_color(c.foreground)
                            .truncate()
                            .child(blur.label()),
                    )
                    .child(bp_muted_xs(blur.description(), c).line_clamp(2))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn render_backdrop_opacity_chips(
        &self,
        active_ix: usize,
        chip_focus: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let kind = PickerKind::EditorChoice {
            row: EditorRow::BackdropOpacity,
        };
        BACKDROP_OPACITY_PRESETS
            .into_iter()
            .enumerate()
            .map(|(ix, pct)| {
                let k = kind.clone();
                let active = chip_focus && ix == active_ix;
                let (bg, bd, fg) = if active {
                    (c.primary, c.primary, c.primary_foreground)
                } else {
                    (
                        c.foreground.opacity(0.07),
                        c.border.opacity(0.65),
                        c.foreground,
                    )
                };
                h_flex()
                    .id(("bp-vpick-opacity", ix))
                    .flex_1()
                    .min_w(rems(4.5))
                    .px_3()
                    .py_2()
                    .justify_center()
                    .items_center()
                    .rounded_full()
                    .bg(bg)
                    .border_2()
                    .border_color(bd)
                    .text_sm()
                    .font_bold()
                    .text_color(fg)
                    .cursor_pointer()
                    .child(backdrop_opacity_label(pct))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_picker_selection(k.clone(), ix, window, cx);
                        this.host.refocus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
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
        let options = matches!(row, EditorRow::Layout | EditorRow::Looks | EditorRow::Theme)
            .then(|| self.picker_options(&state.kind, c, cx));
        let current = options.as_ref().and_then(|opts| opts.get(state.ix));
        let subtitle = match row {
            EditorRow::CoverShape => Some(t("bigpicture.editor.cover_shape_desc")),
            EditorRow::Accent => Some(t("bigpicture.editor.accent_visual_desc")),
            EditorRow::BackdropBlur => Some(t("bigpicture.editor.backdrop_blur_desc")),
            EditorRow::BackdropOpacity => Some(t("bigpicture.editor.backdrop_opacity_desc")),
            _ => current.and_then(|opt| opt.subtitle.clone()),
        };
        let cards = self.visual_picker_cards(row, state, c, m, cx);
        let total = cards.len();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .child(bp_title(title.clone(), c).min_w_0().truncate())
            .when_some(current, |d, item| {
                d.child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(bp_dot(0.43, c.primary))
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_color(c.foreground)
                                .font_semibold()
                                .child(item.label.clone()),
                        ),
                )
            })
            .when(current.is_some(), |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_color(c.foreground)
                        .text_sm()
                        .font_bold()
                        .child(format!("{:02} / {total:02}", state.ix + 1)),
                )
            });
        let body: AnyElement = if row == EditorRow::Accent {
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .when(drawer_width(row, m) < 39., |d| d.gap_1())
                        .justify_center()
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
        } else if row == EditorRow::BackdropOpacity {
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .children(cards),
                )
                .child(self.render_backdrop_opacity_bar(
                    state.backdrop_opacity_pct,
                    state.backdrop_opacity_slider_focus,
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
                        .flex_shrink_0()
                        .gap_2()
                        .items_stretch()
                        .children(chunk)
                        .into_any_element(),
                );
            }
            let limit = (m.area() - 5.).clamp(6., 15.);
            v_flex()
                .id("bp-visual-grid")
                .w_full()
                .max_h(rems(limit))
                .track_scroll(&state.scroll)
                .overflow_y_scroll()
                .gap_2()
                .children(grid_rows)
                .into_any_element()
        };

        let bg = bp_modal_surface(c, 0.975, 0.99, cx);
        let drawer = v_flex()
            .id("bp-visual-picker")
            .debug_selector(|| "bp-visual-picker".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .when(row == EditorRow::Looks, |el| {
                el.aria_description(t("bigpicture.editor.looks_desc"))
            })
            .when(row == EditorRow::Layout, |el| {
                el.aria_description(t("bigpicture.editor.layout_visual_desc"))
            })
            .w(rems(drawer_width(row, m)))
            .p_4()
            .gap_2p5()
            .when(m.compact, |d| d.p_3().gap_2())
            .rounded_2xl()
            .bg(bg)
            .border_1()
            .border_color(c.border.opacity(0.85))
            .shadow_2xl()
            .child(v_flex().gap_1().child(header).when_some(subtitle, |d, s| {
                d.child(bp_muted(s, c).min_w_0().truncate())
            }))
            .child(body);

        div()
            .id("bp-visual-picker-wrap")
            .absolute()
            .left_0()
            .right_0()
            .bottom(rems(m.hints + 0.55))
            .px(rems(m.gutter))
            .flex()
            .justify_center()
            .child(irori_ui::motion::rise_in(
                "bp-editor-choices-in",
                drawer,
                10.,
            ))
            .into_any_element()
    }
}
