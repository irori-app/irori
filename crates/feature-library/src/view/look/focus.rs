//! Focus-specific controls inside the Display studio popover's `Layout` tab:
//! `Sidebar style` (`Covers` | `List`), cover size/columns/captions in `Covers`,
//! row lines (`2 lines` | `3 lines`) in `List`, and `Density`.

use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity,
};
use irori_core::settings::{FocusCoverSize, FocusListLines, FocusSidebarMode, UiPrefs};
use irori_ui::i18n::t;

use super::sections::{caption_control, density_control};
use super::{Segment, TabLookState, control_label, segmented_bar};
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
    let list_lines = tab_state.focus_list_lines;

    let mut controls = vec![
        v_flex()
            .debug_selector(|| "look-section-focus-sidebar".into())
            .gap_1()
            .child(control_label(t("library.look.focus_sidebar"), cx))
            .child(segmented_bar(
                [
                    (
                        FocusSidebarMode::Covers,
                        "look-focus-sidebar-covers",
                        "library.look.focus_sidebar_covers",
                    ),
                    (
                        FocusSidebarMode::List,
                        "look-focus-sidebar-list",
                        "library.look.focus_sidebar_list",
                    ),
                ]
                .into_iter()
                .map(|(value, id, key)| {
                    let view = view.clone();
                    Segment::new(id, t(key), sidebar_mode == value, move |cx| {
                        view.update(cx, |this, cx| this.set_focus_sidebar_mode(value, cx))
                            .ok();
                    })
                }),
                cx,
            ))
            .into_any_element(),
    ];

    match sidebar_mode {
        FocusSidebarMode::Covers => {
            controls.extend([
                v_flex()
                    .debug_selector(|| "look-section-focus-size".into())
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
                            Segment::new(id, t(key), focus_size == value, move |cx| {
                                view.update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
                    .debug_selector(|| "look-section-focus-columns".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_columns"), cx))
                    .child(segmented_bar(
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
                                view.update(cx, |this, cx| {
                                    this.set_focus_columns(value as usize, cx)
                                })
                                .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                caption_control(ui.focus_cover_caption(), true, cx),
            ]);
        }
        FocusSidebarMode::List => {
            controls.push(
                v_flex()
                    .debug_selector(|| "look-section-focus-list-lines".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_list_lines"), cx))
                    .child(segmented_bar(
                        [
                            (
                                FocusListLines::Two,
                                "look-focus-lines-2",
                                "library.look.focus_list_two_lines",
                            ),
                            (
                                FocusListLines::Three,
                                "look-focus-lines-3",
                                "library.look.focus_list_three_lines",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            Segment::new(id, t(key), list_lines == value, move |cx| {
                                view.update(cx, |this, cx| this.set_focus_list_lines(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
    }

    controls.push(density_control(ui, cx));
    controls
}
