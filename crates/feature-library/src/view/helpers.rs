//! Pure formatting and state helpers for the library view.

use super::*;

/// The icon and top-level mode label (`Browse` or `Focus`) for the Display
/// popover trigger pill in the library toolbar.
pub(super) fn display_mode_button(layout: LibraryLayout) -> (IconName, SharedString) {
    match layout {
        LibraryLayout::Grid => (IconName::LayoutGrid, t("library.look.mode_browse")),
        LibraryLayout::List => (IconName::List, t("library.look.mode_browse")),
        LibraryLayout::Focus => (IconName::LayoutPanelLeft, t("library.toolbar.focus")),
    }
}

/// Contextual search placeholder for the active tab/collection. In the compact
/// Focus sidebar, returns a short `"Search…"` label so it never clips on
/// narrow sidebars; full scope stays available for tooltips.
pub(super) fn search_placeholder_for(
    active_tab: Option<&crate::views::TabKey>,
    compact: bool,
    user: &irori_services::UserData,
) -> SharedString {
    if compact {
        return t("library.search.placeholder_compact");
    }
    use crate::chips::PresetChip;
    use crate::views::TabKey;
    let tab_name: Option<SharedString> = match active_tab {
        Some(TabKey::Installed) => Some(PresetChip::Installed.label()),
        Some(TabKey::Favorites) => Some(PresetChip::Favourites.label()),
        Some(TabKey::Emulated) => Some(PresetChip::Emulated.label()),
        Some(TabKey::RecentlyAdded) => Some(PresetChip::RecentlyAdded.label()),
        Some(TabKey::Collection(id)) => user
            .smart_categories
            .get(id)
            .map(|c| SharedString::from(c.name.clone())),
        Some(TabKey::All) | Some(TabKey::View(_)) | None => None,
    };
    match tab_name {
        Some(name) if !name.trim().is_empty() => {
            t_args("library.search.placeholder_in", &[("name", name.as_ref())])
        }
        _ => t("library.search.placeholder"),
    }
}

pub(super) fn slider_value(v: &SliderValue) -> f32 {
    v.start().clamp(grid::MIN_TILE_REM, grid::MAX_TILE_REM)
}

/// Whether covers carry store badges: when they are on, and not while the
/// library lists one store, where every badge would say the same, unless
/// the user wants them there too.
pub(super) fn store_badges_shown(ui: &UiPrefs, one_store: bool) -> bool {
    ui.show_store_badges && (!one_store || ui.store_badges_one_store)
}

/// Persist a UI preference off the UI thread.
pub(super) fn persist_ui(
    cx: &App,
    f: impl FnOnce(&mut irori_core::settings::UiPrefs) + Send + 'static,
) {
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move { b.settings.update_app(|s| f(&mut s.ui)) })
        .detach();
}

/// Label of a running operation: "Installing 42%".
pub(super) fn status_text(status: &GameStatus) -> String {
    let label = crate::i18n::status_label(status.kind);
    match status.progress.and_then(|p| p.percent) {
        Some(pc) if status.kind != StatusKind::Playing => t_args(
            "library.status.progress",
            &[("status", &label), ("percent", &format!("{pc:.0}"))],
        )
        .to_string(),
        _ => label,
    }
}

/// Secondary line under a game's title.
pub(super) fn caption(game: &GameInfo, state: &GameState, status: Option<&GameStatus>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let text = |key: &str| t(key).to_string();
    if state.hidden {
        parts.push(text("library.caption.hidden"));
    }
    match status {
        Some(s) if s.kind.is_busy() => parts.push(status_text(s)),
        _ if state.unavailable => parts.push(text("library.caption.files_missing")),
        _ if state.sideload && !state.installed && !state.browser => {
            parts.push(text("library.caption.program_missing"))
        }
        // Installed games stand out by their full-colour cover; the caption
        // only names what needs attention.
        _ if state.installed => {
            if state.has_update && !state.sideload {
                parts.push(text("library.caption.update_available"));
            }
        }
        _ => match &game.third_party_managed_app {
            Some(app) => {
                parts.push(t_args("library.caption.needs_launcher", &[("app", app)]).to_string())
            }
            None if !game.installable && !state.sideload => {
                parts.push(text("library.caption.not_installable"))
            }
            None => {}
        },
    }
    parts.join(" · ")
}

/// The text a key press types into the search field when the grid or list
/// has focus: a printable character without Ctrl, Cmd or Fn (shortcuts),
/// and not whitespace, which starts nothing.
pub(crate) fn typed_search_text(keystroke: &Keystroke) -> Option<String> {
    let m = &keystroke.modifiers;
    if m.control || m.platform || m.function {
        return None;
    }
    let text = keystroke.key_char.as_deref()?;
    (!text.is_empty() && text.chars().all(|c| !c.is_control() && !c.is_whitespace()))
        .then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::TabKey;
    use irori_services::{SmartCategory, UserData};

    #[test]
    fn search_placeholder_follows_active_tab_and_compacts_in_focus() {
        crate::i18n::register();
        let mut user = UserData::default();
        let mut cat = SmartCategory::default();
        cat.name = "Souls-like".into();
        user.smart_categories.insert("souls".into(), cat);

        assert_eq!(
            search_placeholder_for(Some(&TabKey::All), false, &user).as_ref(),
            "Search library…"
        );
        assert_eq!(
            search_placeholder_for(Some(&TabKey::Installed), false, &user).as_ref(),
            "Search Installed…"
        );
        assert_eq!(
            search_placeholder_for(Some(&TabKey::Collection("souls".into())), false, &user)
                .as_ref(),
            "Search Souls-like…"
        );
        assert_eq!(
            search_placeholder_for(Some(&TabKey::Installed), true, &user).as_ref(),
            "Search…"
        );
    }
}
