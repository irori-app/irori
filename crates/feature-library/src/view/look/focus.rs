//! Focus-specific controls inside the Display studio popover's `Layout` tab:
//! `Sidebar style` (`Grid` | `List`), cover size/columns/captions in `Grid`,
//! and `Density`.

use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, WeakEntity,
};
use irori_core::settings::{FocusCoverSize, FocusSidebarMode, UiPrefs};
use irori_ui::i18n::t;

use super::sections::{caption_control, density_control};
use super::{Segment, TabLookState, control_label, segmented_bar, surface_card};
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

    let sidebar_selector = v_flex()
        .debug_selector(|| "look-section-focus-sidebar".into())
        .gap_1()
        .child(control_label(t("library.look.focus_sidebar"), cx))
        .child(segmented_bar(
            [
                (
                    FocusSidebarMode::Covers,
                    "look-focus-sidebar-covers",
                    IconName::LayoutGrid,
                    "library.toolbar.grid",
                ),
                (
                    FocusSidebarMode::List,
                    "look-focus-sidebar-list",
                    IconName::List,
                    "library.toolbar.list",
                ),
            ]
            .into_iter()
            .map(|(value, id, icon, key)| {
                let view = view.clone();
                Segment::with_icon(id, icon, t(key), sidebar_mode == value, move |_, cx| {
                    view.update(cx, |this, cx| this.set_focus_sidebar_mode(value, cx))
                        .ok();
                })
            }),
            cx,
        ))
        .into_any_element();

    let mut primary_card = vec![sidebar_selector];
    if sidebar_mode == FocusSidebarMode::Covers {
        primary_card.extend([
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
