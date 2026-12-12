//! Focus-specific controls inside the Display studio popover's `Layout` tab:
//! compact `Sidebar` (`Grid` | `List`) rail, cover size/columns/captions in
//! `Grid`, and `Density`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity,
};
use irori_core::settings::{FocusCoverSize, FocusSidebarMode, UiPrefs};
use irori_ui::i18n::t;

use super::card_preview::focus_size_glyph;
use super::sections::{caption_control, density_control};
use super::{Segment, TabLookState, control_label, segmented_bar, surface_card};
use crate::view::LibraryView;

pub(super) fn build_focus_layout_controls(
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let sidebar_mode = tab_state.focus_sidebar_mode;
    let focus_size = tab_state.focus_cover_size;
    let focus_columns = ui.library_focus_columns.min(3);

    let covers_view = view.clone();
    let list_view = view.clone();
    let is_covers = sidebar_mode == FocusSidebarMode::Covers;
    let is_list = sidebar_mode == FocusSidebarMode::List;
    let sidebar_selector = v_flex()
        .debug_selector(|| "look-section-focus-sidebar".into())
        .gap_1()
        .child(control_label(t("library.look.focus_sidebar"), cx))
        .child(segmented_bar(
            [
                Segment::new(
                    "look-focus-sidebar-covers",
                    t("library.look.focus_sidebar_covers"),
                    is_covers,
                    move |cx| {
                        covers_view
                            .update(cx, |this, cx| {
                                this.set_focus_sidebar_mode(FocusSidebarMode::Covers, cx)
                            })
                            .ok();
                    },
                )
                .with_icon(
                    IconName::LayoutGrid,
                    if is_covers {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    },
                    cx,
                ),
                Segment::new(
                    "look-focus-sidebar-list",
                    t("library.look.focus_sidebar_rows"),
                    is_list,
                    move |cx| {
                        list_view
                            .update(cx, |this, cx| {
                                this.set_focus_sidebar_mode(FocusSidebarMode::List, cx)
                            })
                            .ok();
                    },
                )
                .with_icon(
                    IconName::List,
                    if is_list {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    },
                    cx,
                ),
            ],
            cx,
        ))
        .into_any_element();

    let mut primary_card = vec![sidebar_selector];
    if sidebar_mode == FocusSidebarMode::Covers {
        primary_card.extend([
            v_flex()
                .debug_selector(|| "look-section-focus-size".into())
                .w_full()
                .gap_1()
                .child(control_label(t("library.look.focus_size"), cx))
                .child(segmented_bar(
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
                        let selected = focus_size == value;
                        Segment::new(id, t(key), selected, move |cx| {
                            view.update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                                .ok();
                        })
                        .with_leading(focus_size_glyph(value, selected, cx))
                    }),
                    cx,
                ))
                .into_any_element(),
            v_flex()
                .debug_selector(|| "look-section-focus-columns".into())
                .w_full()
                .gap_1()
                .child(control_label(t("library.look.focus_columns"), cx))
                .child(segmented_bar(
                    {
                        let max_cols = tab_state.focus_max_columns.clamp(1, 3) as u32;
                        let effective_cols = if focus_columns == 0 {
                            0
                        } else {
                            focus_columns.min(max_cols)
                        };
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
                        .map(move |(value, id, label)| {
                            let view = view.clone();
                            let disabled = value > max_cols;
                            let selected = !disabled && effective_cols == value;
                            Segment::new(id, label, selected, move |cx| {
                                view.update(cx, |this, cx| {
                                    this.set_focus_columns(value as usize, cx)
                                })
                                .ok();
                            })
                            .disabled(disabled)
                            .tooltip(disabled.then(|| t("library.look.focus_columns_disabled_tip")))
                        })
                    },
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
