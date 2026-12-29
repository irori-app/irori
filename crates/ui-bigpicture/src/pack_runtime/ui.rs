//! 10-foot GPUI render primitives for Big Picture's Packs pane, pane switcher
//! tabs, Appearance settings rows, `TrialBar` overlay, and pack-driven cover
//! focus frames.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, BoxShadow, Div, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, point, px, relative, rems,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{BpPacksRow, BpPacksRuntime};
use crate::colors::Colors;
use crate::editor_draft::{Editor, EditorRow};
use crate::glyphs;
use crate::layout::Metrics;
use crate::row_helpers::{bp_dot, bp_trunc};
use crate::theme::{FocusIndicatorStyle, ResolvedFocusStyle};

/// Height of each controller-navigable row inside the 10-foot Packs pane
/// (`>= 2.0 rem` for Steam Deck `1280x800` readability).
pub const PACK_ROW_H: f32 = 2.75;
/// Height of the Appearance / Packs pane switcher strip, in rem.
pub const PANE_BAR_H: f32 = 2.6;

/// Render options for [`render_bp_packs_pane`].
#[derive(Debug, Clone)]
pub struct PacksPaneOpts {
    /// A single imported theme's name, or the number of themes to choose from.
    pub imported: Option<SharedString>,
    pub ix: usize,
    pub focused_overlay: bool,
    pub compact: bool,
}

/// Callback invoked when the user clicks an Appearance / Packs pane tab.
pub type PaneSelectFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;
/// Callback invoked when the user clicks a 10-foot Packs or Appearance row.
pub type RowActivateFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One stable target for controller and pointer. The value stays legible when
/// the panel contracts, with a second line for longer translations.
pub fn render_editor_row(
    editor: &Editor,
    row: EditorRow,
    i: usize,
    focused: bool,
    row_h: f32,
    c: Colors,
    on_click: RowActivateFn,
) -> AnyElement {
    let label = row.label();
    let value = editor.value(row);
    let danger = row == EditorRow::Delete;
    let accent = if danger { c.danger } else { c.primary };
    let fg = if danger { c.danger } else { c.foreground };
    let secondary = if focused {
        c.foreground
    } else {
        c.muted_foreground
    };
    let aria = value
        .as_ref()
        .map_or_else(|| label.clone(), |v| format!("{label}: {v}").into());
    let icon = match row {
        EditorRow::Layout => IconName::LayoutDashboard,
        EditorRow::CoverShape => IconName::RectangleVertical,
        EditorRow::Theme => IconName::Palette,
        EditorRow::Accent => IconName::Pipette,
        EditorRow::ExpandCover => IconName::Maximize2,
        EditorRow::Backdrop => IconName::Images,
        EditorRow::BackdropBlur => IconName::Droplets,
        EditorRow::BackdropOpacity => IconName::Contrast,
        EditorRow::AnimatedArtwork => IconName::Film,
        EditorRow::HomeShelves => IconName::Rows3,
        _ => row.icon().unwrap_or(IconName::SlidersHorizontal),
    };
    let stacked = row_h >= 3.5 && value.is_some() && row != EditorRow::ExpandCover;
    let mut content = if stacked {
        v_flex().justify_center().items_start()
    } else {
        h_flex().gap_2().items_center()
    };
    content = content.flex_1().min_w_0().child(
        div()
            .min_w_0()
            .max_w_full()
            .truncate()
            .text_color(fg)
            .when(!stacked, |d| d.flex_1())
            .when(focused, |d| d.font_bold())
            .child(label),
    );
    if row == EditorRow::ExpandCover {
        content = content.child(crate::tab_rail::bp_toggle_switch(
            editor.expand_focused_cover,
            false,
            c,
        ));
    } else if let Some(value) = value {
        let swatch = match row {
            EditorRow::Accent => Some(c.primary),
            _ => editor.swatch(row).map(|s| s.hsla()),
        };
        content = content.child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .max_w(relative(if stacked { 1.0 } else { 0.46 }))
                .text_color(secondary)
                .text_sm()
                .font_semibold()
                .when_some(swatch, |d, col| {
                    d.child(
                        bp_dot(0.86, col)
                            .flex_shrink_0()
                            .border_1()
                            .border_color(c.foreground.opacity(0.45)),
                    )
                })
                .child(div().min_w_0().truncate().child(value)),
        );
    }
    let item = h_flex()
        .id(row.id())
        .when(focused, |d| {
            d.debug_selector(|| "bp-editor-row-focused".into())
        })
        .role(Role::MenuItem)
        .aria_label(aria)
        .aria_selected(focused)
        .when(focused, |d| d.aria_active_descendant())
        .w_full()
        .flex_shrink_0()
        .h(rems(row_h))
        .px_2p5()
        .gap_2p5()
        .items_center()
        .rounded(c.radius_lg)
        .cursor_pointer()
        .text_base()
        .text_color(fg)
        .border_2()
        .border_color(if focused {
            accent
        } else {
            c.foreground.opacity(0.)
        })
        .when(!focused, |d| {
            d.hover(move |s| s.bg(c.foreground.opacity(0.07)))
        })
        .when_else(
            row == EditorRow::Layout,
            |d| {
                d.child(
                    crate::layout::layout_preview(editor.layout, c.background, accent, 1.82)
                        .w(rems(3.24))
                        .border_1()
                        .border_color(c.border),
                )
            },
            |d| {
                d.child(
                    h_flex()
                        .size(rems(1.82))
                        .flex_shrink_0()
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(if focused {
                            accent
                        } else {
                            c.foreground.opacity(0.065)
                        })
                        .text_color(if focused {
                            if danger {
                                c.background
                            } else {
                                c.primary_foreground
                            }
                        } else {
                            fg
                        })
                        .child(Icon::new(icon).size(rems(1.03))),
                )
            },
        )
        .child(content)
        .when(row.is_picker() || row == EditorRow::SoundPack, |d| {
            d.child(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .flex_shrink_0()
                    .text_color(secondary),
            )
        })
        .on_click(move |_, window, cx| on_click(i, window, cx));
    irori_ui::motion::selection_fill(("bp-editor-tint", i), item, focused, accent.opacity(0.14))
}

/// Render the 2-tab Appearance / Packs pill strip with `LT`/`RT` glyphs.
pub fn render_editor_pane_tabs(
    active_packs: bool,
    c: Colors,
    on_select: PaneSelectFn,
    cx: &App,
) -> AnyElement {
    let kind = glyphs::active_kind(cx);
    let tab_pill =
        |id: &'static str, is_packs: bool, icon: IconName, label: SharedString, selected: bool| {
            let cb = Rc::clone(&on_select);
            let (bg, border, fg) = if selected {
                (c.foreground, c.foreground, c.background)
            } else {
                (
                    c.foreground.opacity(0.08),
                    c.foreground.opacity(0.16),
                    c.foreground.opacity(0.85),
                )
            };
            h_flex()
                .id(id)
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(selected)
                .flex_1()
                .w_0()
                .when(is_packs, |d| d.flex_basis(relative(0.18)))
                .h(rems(2.15))
                .px_3()
                .gap_1p5()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .bg(bg)
                .border_color(border)
                .text_sm()
                .font_semibold()
                .text_color(fg)
                .cursor_pointer()
                .child(Icon::new(icon).xsmall().text_color(fg))
                .child(div().min_w_0().truncate().child(label))
                .on_click(move |_, window, cx| cb(is_packs, window, cx))
        };
    h_flex()
        .id("bp-editor-pane-tabs")
        .debug_selector(|| "bp-editor-pane-tabs".into())
        .role(Role::TabList)
        .w_full()
        .h(rems(PANE_BAR_H))
        .gap_2()
        .items_center()
        .child(glyphs::glyph(GamepadInput::PrevTrigger, kind, c, cx))
        .child(tab_pill(
            "bp-editor-tab-settings",
            false,
            IconName::SlidersHorizontal,
            t("bigpicture.editor.title"),
            !active_packs,
        ))
        .child(tab_pill(
            "bp-editor-tab-packs",
            true,
            IconName::Package,
            t("bigpicture.editor.packs"),
            active_packs,
        ))
        .child(glyphs::glyph(GamepadInput::NextTrigger, kind, c, cx))
        .into_any_element()
}

/// Render the 10-foot controller Packs pane inside the Appearance sheet,
/// embedding `irori_ui::hooks::addons::bp_packs_panel(window, cx)` and active
/// `trial_bar_view`.
pub fn render_bp_packs_pane(
    runtime: &mut BpPacksRuntime,
    opts: PacksPaneOpts,
    c: Colors,
    on_activate: RowActivateFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !runtime.show_packs_tab(cx) {
        runtime.bp_packs_panel = None;
    } else if runtime.bp_packs_panel.is_none() {
        runtime.bp_packs_panel = irori_ui::hooks::addons::bp_packs_panel(window, cx);
    }
    let slots = models(cx).settings.read(cx).app.ui.pack_slots.clone();
    let rows = runtime.community_rows(opts.imported.is_some(), cx);
    let ix = opts.ix.min(rows.len().saturating_sub(1));
    let controls: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(i, &row)| {
            let focused = i == ix && opts.focused_overlay;
            let (icon, label, value) = match row {
                BpPacksRow::Imported => (
                    IconName::Palette,
                    t("bigpicture.editor.imported"),
                    opts.imported.clone(),
                ),
                BpPacksRow::BigPictureSlot => (
                    IconName::Tv,
                    t("bigpicture.title"),
                    Some(runtime.pack_display_name(slots.effective_bigpicture_pack())),
                ),
                BpPacksRow::GlyphSlot => {
                    let name = runtime.pack_display_name(slots.effective_glyph_pack());
                    (
                        IconName::Gamepad2,
                        t_args("bigpicture.quick.glyphs", &[("value", name.as_str())]),
                        None,
                    )
                }
                BpPacksRow::SoundSlot => (
                    IconName::Volume2,
                    t("bigpicture.editor.sound_pack"),
                    Some(runtime.pack_display_name(slots.effective_sound_pack())),
                ),
                BpPacksRow::ResetSlots => (
                    IconName::RotateCcw,
                    t("bigpicture.editor.reset_defaults"),
                    None,
                ),
            };
            let (fg, muted) = if focused {
                (c.background, c.background.opacity(0.82))
            } else {
                (c.foreground, c.muted_foreground)
            };
            let cb = Rc::clone(&on_activate);
            h_flex()
                .id(SharedString::from(format!("bp-packs-row-{i}")))
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_selected(focused)
                .when(focused, |d| d.aria_active_descendant())
                .w_full()
                .h(rems(PACK_ROW_H))
                .px_3()
                .gap_3()
                .items_center()
                .rounded(c.radius_lg)
                .cursor_pointer()
                .text_base()
                .text_color(fg)
                .when(focused, |d| d.bg(c.foreground))
                .child(Icon::new(icon).small())
                .child(bp_trunc(label, fg))
                .when_some(value, |d, v| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .max_w(rems(12.))
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(v),
                    )
                })
                .when(row == BpPacksRow::Imported, |d| {
                    d.child(
                        Icon::new(IconName::ChevronRight)
                            .small()
                            .flex_shrink_0()
                            .text_color(muted),
                    )
                })
                .on_click(move |_, window, cx| cb(i, window, cx))
                .into_any_element()
        })
        .collect();
    v_flex()
        .id("bp-packs-pane")
        .debug_selector(|| "bp-packs-pane".into())
        .flex_1()
        .min_h_0()
        .w_full()
        .gap(rems(if opts.compact { 0.5 } else { 0.75 }))
        .overflow_y_scrollbar()
        .when_some(runtime.bp_trial_bar.clone(), |col, bar| col.child(bar))
        .child(
            v_flex()
                .id("bp-packs-controls")
                .role(Role::Menu)
                .w_full()
                .gap_1()
                .children(controls),
        )
        .when_some(runtime.bp_packs_panel.clone(), |col, panel| {
            col.child(
                div()
                    .id("bp-packs-embedded")
                    .w_full()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.border)
                    .child(panel),
            )
        })
        .into_any_element()
}

/// Render the persistent non-intrusive `TrialBar` overlay above Big Picture's
/// bottom hint bar.
pub fn render_bp_trial_bar_overlay(bar: AnyView, m: Metrics) -> AnyElement {
    div()
        .id("bp-trial-bar-overlay")
        .absolute()
        .bottom(rems(m.hints + 0.5))
        .left(rems(m.gutter))
        .max_w(rems((m.width - 2.0 * m.gutter).min(46.0)))
        .child(bar)
        .into_any_element()
}

fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Apply [`ResolvedFocusStyle`] (`Ring`, `Glow`, `Both`, `border_width_px`) to
/// a focused Big Picture cover tile.
pub fn focus_frame_styled(
    el: Stateful<Div>,
    c: Colors,
    f: f32,
    style: ResolvedFocusStyle,
) -> Stateful<Div> {
    let ring_alpha = match style.style {
        FocusIndicatorStyle::Glow => 0.25 * f,
        FocusIndicatorStyle::Ring | FocusIndicatorStyle::Both => 0.95 * f,
    };
    let border_w = if f > 0.01 {
        px(style.border_width_px.clamp(1.0, 8.0))
    } else {
        px(2.0)
    };
    let el = el
        .border(border_w)
        .border_color(c.foreground.opacity(ring_alpha));
    if f <= 0.01 {
        return el;
    }
    match style.style {
        FocusIndicatorStyle::Ring => el.shadow(vec![
            shadow(c.background.opacity(0.65 * f), 10., 22., 0.),
            shadow(c.ring.opacity(0.45 * f), 0., 10., 1.),
        ]),
        FocusIndicatorStyle::Glow => el.shadow(vec![
            shadow(c.background.opacity(0.55 * f), 8., 20., 0.),
            shadow(c.ring.opacity(0.70 * f), 0., 22., 3.),
        ]),
        FocusIndicatorStyle::Both => el.shadow(vec![
            shadow(c.background.opacity(0.65 * f), 10., 22., 0.),
            shadow(c.ring.opacity(0.65 * f), 0., 18., 2.5),
        ]),
    }
}
