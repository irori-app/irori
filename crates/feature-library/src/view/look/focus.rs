//! Focus-specific controls inside the Display studio popover's `Layout` tab:
//! `Sidebar style` (`Grid` | `List`), cover size/columns/captions in `Grid`,
//! and `Density`.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity, div,
};
use irori_core::settings::{FocusCoverSize, FocusSidebarMode, UiPrefs};
use irori_ui::i18n::t;

use super::previews::{grid_glyph, inline_segmented_row, list_glyph, visual_tile};
use super::sections::{caption_control, density_control};
use super::{Segment, TabLookState, control_label, surface_card};
use crate::view::LibraryView;

pub(super) fn build_focus_layout_controls(
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let sidebar_mode = tab_state.focus_sidebar_mode;
    let focus_size = tab_state.focus_cover_size;
    let focus_columns = ui.library_focus_columns.min(3);

    let covers_view = view.clone();
    let list_view = view.clone();
    let is_covers = sidebar_mode == FocusSidebarMode::Covers;
    let is_list = sidebar_mode == FocusSidebarMode::List;
    let sidebar_selector = v_flex()
        .debug_selector(|| "look-section-focus-sidebar".into())
        .gap_1p5()
        .child(control_label(t("library.look.focus_sidebar"), cx))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(visual_tile(
                    "look-focus-sidebar-covers",
                    t("library.toolbar.grid"),
                    is_covers,
                    grid_glyph(is_covers, cx),
                    move |_, cx| {
                        covers_view
                            .update(cx, |this, cx| {
                                this.set_focus_sidebar_mode(FocusSidebarMode::Covers, cx)
                            })
                            .ok();
                    },
                    cx,
                ))
                .child(visual_tile(
                    "look-focus-sidebar-list",
                    t("library.toolbar.list"),
                    is_list,
                    list_glyph(is_list, cx),
                    move |_, cx| {
                        list_view
                            .update(cx, |this, cx| {
                                this.set_focus_sidebar_mode(FocusSidebarMode::List, cx)
                            })
                            .ok();
                    },
                    cx,
                )),
        )
        .into_any_element();

    let mut primary_card = vec![sidebar_selector];
    if sidebar_mode == FocusSidebarMode::Covers {
        primary_card.extend([
            div()
                .debug_selector(|| "look-section-focus-size".into())
                .w_full()
                .child(inline_segmented_row(
                    t("library.look.focus_size"),
                    [
                        (
                            FocusCoverSize::Small,
                            "look-focus-small",
                            "library.look.focus_small",
                        ),
                        (
                            FocusCoverSize::Medium,
                            "look-focus-medium",
                            "library.look.focus_medium",
                        ),
                        (
                            FocusCoverSize::Large,
                            "look-focus-large",
                            "library.look.focus_large",
                        ),
                    ]
                    .into_iter()
                    .map(|(value, id, key)| {
                        let view = view.clone();
                        Segment::new(id, t(key), focus_size == value, move |cx| {
                            view.update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                                .ok();
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
            div()
                .debug_selector(|| "look-section-focus-columns".into())
                .w_full()
                .child(inline_segmented_row(
                    t("library.look.focus_columns"),
                    [
                        (
                            0u32,
                            "look-focus-cols-auto",
                            t("library.look.focus_columns_auto"),
                        ),
                        (1, "look-focus-cols-1", SharedString::from("1")),
                        (2, "look-focus-cols-2", SharedString::from("2")),
                        (3, "look-focus-cols-3", SharedString::from("3")),
                    ]
                    .into_iter()
                    .map(|(value, id, label)| {
                        let view = view.clone();
                        Segment::new(id, label, focus_columns == value, move |cx| {
                            view.update(cx, |this, cx| this.set_focus_columns(value as usize, cx))
                                .ok();
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
            caption_control(ui.focus_cover_caption(), true, cx),
        ]);
    }

    vec![
        surface_card(primary_card, cx),
        surface_card([density_control(ui, cx)], cx),
    ]
}
