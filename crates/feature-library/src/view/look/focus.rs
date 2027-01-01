//! Focus-specific controls inside the Display studio popover's `Layout` tab:
//! compact `Sidebar` (`Grid` | `List`) rail, cover size/columns/captions in
//! `Grid`, and `Density`.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, SharedString, WeakEntity};
use irori_settings_schema::settings::{FocusCoverSize, FocusSidebarMode, UiPrefs};
use irori_ui::i18n::t;

use super::controls::labeled_bar;
use super::previews::focus_size_glyph;
use super::sections::{caption_control, density_control, glyph_bar};
use super::{Segment, TabLookState, control_label, surface_card};
use crate::view::LibraryView;

pub(super) fn build_focus_layout_controls(
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let sidebar_mode = tab_state.focus_sidebar_mode;
    let sidebar_selector = labeled_bar(
        Some("look-section-focus-sidebar"),
        control_label(t("library.look.focus_sidebar"), cx),
        [
            (
                FocusSidebarMode::Covers,
                "look-focus-sidebar-covers",
                "library.look.focus_sidebar_covers",
                IconName::LayoutGrid,
            ),
            (
                FocusSidebarMode::Icons,
                "look-focus-sidebar-icons",
                "library.look.icons",
                IconName::Grid3x3,
            ),
            (
                FocusSidebarMode::List,
                "look-focus-sidebar-list",
                "library.look.focus_sidebar_rows",
                IconName::List,
            ),
        ]
        .into_iter()
        .map(|(mode, id, key, icon)| {
            let view = view.clone();
            let active = sidebar_mode == mode;
            Segment::new(id, t(key), active, move |cx| {
                view.update(cx, |this, cx| this.set_focus_sidebar_mode(mode, cx))
                    .ok();
            })
            .with_icon(
                icon,
                if active {
                    theme.primary
                } else {
                    theme.muted_foreground
                },
                cx,
            )
        }),
        cx,
    );

    let mut primary_card = vec![sidebar_selector];
    let (columns, tip) = if sidebar_mode == FocusSidebarMode::Icons {
        ("library.look.columns", "library.look.icon_columns_tip")
    } else {
        (
            "library.look.focus_columns",
            "library.look.focus_columns_disabled_tip",
        )
    };
    if sidebar_mode != FocusSidebarMode::List {
        let max_cols = tab_state.focus_max_columns.clamp(1, 3) as u32;
        let focus_columns = ui.library_focus_columns.min(3);
        let effective_cols = if focus_columns == 0 {
            0
        } else {
            focus_columns.min(max_cols)
        };
        let size_view = view.clone();
        if sidebar_mode == FocusSidebarMode::Icons {
            primary_card.extend(super::sections::icon_controls(
                tab_state.icons.focus_icon_style,
                true,
                view,
                cx,
            ));
        } else {
            primary_card.push(glyph_bar(
                Some("look-section-focus-size"),
                "library.look.focus_size",
                tab_state.focus_cover_size,
                &[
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
                ],
                focus_size_glyph,
                move |value, cx| {
                    size_view
                        .update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                        .ok();
                },
                cx,
            ));
        }
        primary_card.push(labeled_bar(
            Some("look-section-focus-columns"),
            control_label(t(columns), cx),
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
                Segment::new(id, label, !disabled && effective_cols == value, move |cx| {
                    view.update(cx, |this, cx| this.set_focus_columns(value as usize, cx))
                        .ok();
                })
                .disabled(disabled)
                .tooltip(disabled.then(|| t(tip)))
            }),
            cx,
        ));
        if sidebar_mode == FocusSidebarMode::Covers {
            primary_card.push(caption_control(ui.focus_cover_caption(), true, cx));
        }
    }

    vec![
        surface_card(primary_card, cx),
        surface_card([density_control(ui, cx)], cx),
    ]
}
