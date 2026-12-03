//! Pure formatting and state helpers for the library view.

use super::*;

/// The id, icon and name of a view's button in the header's switch.
pub(super) fn layout_button(layout: LibraryLayout) -> (&'static str, IconName, SharedString) {
    match layout {
        LibraryLayout::Grid => (
            "layout-grid",
            IconName::LayoutGrid,
            t("library.toolbar.grid"),
        ),
        LibraryLayout::List => ("layout-list", IconName::List, t("library.toolbar.list")),
        LibraryLayout::Focus => (
            "layout-focus",
            IconName::LayoutPanelLeft,
            t("library.toolbar.focus"),
        ),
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
