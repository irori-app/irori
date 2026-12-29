//! Pure formatting and state helpers for the library view.

use super::*;

pub(super) fn initial_tab_and_prefs(
    saved_views: &Entity<crate::views::ViewsModel>,
    m: &irori_ui::models::Models,
    filters: &Entity<FilterModel>,
    cx: &App,
) -> (Option<crate::views::TabKey>, crate::views::TabViewPrefs) {
    let saved = saved_views.read(cx).views();
    let user = &m.library.read(cx).user;
    let col_tabs = crate::views::all_collection_tabs(user);
    let initial_filter = filters.read(cx).filter();
    let tab = crate::chips::active_tab_for_collections(
        initial_filter,
        saved.active_tab.as_ref(),
        &col_tabs,
    );
    let prefs = tab
        .as_ref()
        .and_then(|k| saved.prefs_for(k))
        .cloned()
        .unwrap_or_default();
    (tab, prefs)
}

/// The icon and unified label (`View`) for the Display studio popover trigger
/// pill in the library toolbar.
pub(super) fn display_mode_button(layout: LibraryLayout) -> (IconName, SharedString) {
    let icon = match layout {
        LibraryLayout::Grid => IconName::LayoutGrid,
        LibraryLayout::List => IconName::List,
        LibraryLayout::Focus => IconName::LayoutPanelLeft,
    };
    (icon, t("library.look.button"))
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
    use crate::views::TabKey;
    let tab_name: Option<SharedString> = active_tab.and_then(|tab| match tab {
        TabKey::All | TabKey::View(_) => None,
        TabKey::Collection(id) => user
            .smart_categories
            .get(id)
            .map(|c| SharedString::from(c.name.clone())),
        TabKey::ManualCollection(name) => Some(SharedString::from(name.clone())),
        other => super::tabs_manager::preset_for_tab(other).map(|p| p.label()),
    });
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
    irori_ui::state::enqueue_blocking(cx, move |b| b.settings.update_app(|s| f(&mut s.ui)));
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

/// Downward scroll distance from the list's top, clamped to the same bounds
/// `VirtualList` enforces during prepaint.
pub(super) fn clamped_scroll_offset(
    raw_scroll_y: gpui_kit::Pixels,
    content_height: gpui_kit::Pixels,
    viewport_height: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let offset = (-raw_scroll_y).max(gpui_kit::px(0.));
    if viewport_height > gpui_kit::px(0.) {
        let max_offset = (content_height - viewport_height).max(gpui_kit::px(0.));
        offset.min(max_offset)
    } else {
        offset
    }
}

/// Top coordinate and stuck state of the floating list toolbar for a top row
/// of height `row` at clamped downward scroll `offset`.
pub(super) fn toolbar_placement(
    row: gpui_kit::Pixels,
    offset: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, bool) {
    let clamped_offset = offset.max(gpui_kit::px(0.));
    let y = (row - clamped_offset).clamp(gpui_kit::px(0.), row.max(gpui_kit::px(0.)));
    (y, clamped_offset > row)
}

/// The scroll offset that shows an item at `top` of `height`, moving
/// `offset` as little as possible, with the viewport's first `inset` covered.
pub(super) fn nearest_offset(
    top: gpui_kit::Pixels,
    height: gpui_kit::Pixels,
    offset: gpui_kit::Pixels,
    viewport: gpui_kit::Pixels,
    inset: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    if top < offset + inset {
        (top - inset).max(gpui_kit::px(0.))
    } else if top + height > offset + viewport {
        (top + height - viewport)
            .min(top - inset)
            .max(gpui_kit::px(0.))
    } else {
        offset
    }
}

/// Compact dropdown menu row with a circular tinted icon halo for the
/// `+ Add game` split-button menu.
pub(super) fn add_game_menu_row(
    icon: IconName,
    tint: gpui_kit::Hsla,
    label: SharedString,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
    use gpui_kit::{ParentElement as _, Styled as _, div, rems};
    let color = irori_ui::style::legible(
        tint,
        &[cx.theme().popover],
        irori_ui::style::ICON_CONTRAST,
        cx,
    );
    h_flex()
        .h(rems(2.1))
        .items_center()
        .gap_2()
        .child(
            div()
                .w(rems(1.6))
                .h(rems(1.6))
                .rounded_full()
                .bg(tint.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(Icon::new(icon).small().text_color(color)),
        )
        .child(div().text_sm().child(label))
}

/// Trigger an on-demand RomM library sync and report the outcome via toast.
pub(super) fn sync_romm(window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let Some(task) = irori_ui::hooks::sync_romm(cx) else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(summary) => {
                    use gpui_kit::component::WindowExt as _;
                    use gpui_kit::component::notification::Notification;
                    let msg = if summary.games == 1 {
                        t("library.romm.sync_done_one")
                    } else {
                        t_args(
                            "library.romm.sync_done_other",
                            &[("count", &summary.games.to_string())],
                        )
                    };
                    window.push_notification(Notification::success(msg), cx);
                }
                Err(e) => {
                    irori_ui::toast::notify_error(t("library.romm.sync_failed"), &e, window, cx)
                }
            });
        })
        .detach();
}

impl LibraryView {
    pub(super) fn on_settings_changed(
        &mut self,
        settings: &Entity<irori_ui::models::SettingsModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut ui = settings.read(cx).app.ui.clone();
        // A previous save may report an older collapse state while a second
        // click is being persisted. Keep the current card and its hit target.
        if let Some(write) = &self.top_write {
            if write.strong_count() != 0 {
                ui.library_top_collapsed = self.ui_prefs.library_top_collapsed;
            } else {
                // The write may have finished between the model taking its
                // snapshot and this observer running. Read the cached value once.
                self.top_write = None;
                ui.library_top_collapsed = backend(cx).settings.app().ui.library_top_collapsed;
            }
        }
        let prev = self.ui_prefs.clone();
        let tab_prefs = self
            .active_tab
            .as_ref()
            .and_then(|k| {
                crate::views::saved_views(cx)
                    .read(cx)
                    .views()
                    .prefs_for(k)
                    .cloned()
            })
            .unwrap_or_default();
        if prev.scenes.get("desktop.library") != ui.scenes.get("desktop.library")
            || prev.library_background != ui.library_background
            || prev.library_background_blur != ui.library_background_blur
            || prev.library_layout != ui.library_layout
        {
            self.backdrop_history.clear();
        }
        if prev.library_layout != ui.library_layout && tab_prefs.layout.is_none() {
            // Switched from elsewhere (Settings → Appearance).
            self.chosen_layout = ui.library_layout;
            self.layout = ui.library_layout;
            self.scroll_to_focused();
        }
        if prev.cover_shape != ui.cover_shape && tab_prefs.cover_shape.is_none() {
            self.cover_shape = ui.cover_shape;
        }
        if prev.emulated_physical_media != ui.emulated_physical_media
            && tab_prefs.emulated_physical_media.is_none()
        {
            self.emulated_physical_media = ui.emulated_physical_media;
        }
        if prev.library_list_row_size != ui.library_list_row_size
            && tab_prefs.list_row_size.is_none()
        {
            self.list_row_size = ui.library_list_row_size;
        }
        if prev.library_focus_cover_size != ui.library_focus_cover_size
            && tab_prefs.focus_cover_size.is_none()
        {
            self.focus_cover_size = ui.library_focus_cover_size;
        }
        if prev.library_focus_sidebar_mode != ui.library_focus_sidebar_mode
            && tab_prefs.focus_sidebar_mode.is_none()
        {
            self.focus_sidebar_mode = ui.library_focus_sidebar_mode;
        }
        if (prev.library_focus_list_width - ui.library_focus_list_width).abs() > f32::EPSILON {
            self.focus_list_rem = ui.library_focus_list_width;
        }
        if !ui.library_auto_layout {
            self.auto_wide = None;
        }
        self.density = ui.density;
        self.ui_prefs = ui.clone();
        if !self.compat_active() {
            self.cancel_compat();
        }
        let size = ui.tile_size.clamp(grid::MIN_TILE_REM, grid::MAX_TILE_REM);
        if (prev.tile_size - ui.tile_size).abs() > f32::EPSILON
            && tab_prefs.tile_size.is_none()
            && (size - self.tile_rem).abs() > f32::EPSILON
        {
            self.tile_rem = size;
            self.tile_slider
                .update(cx, |s, cx| s.set_value(size, window, cx));
        }
        cx.notify();
    }
}

/// Wake the sound output while someone uses the library, unless the "Surprise
/// me" sounds are off. Some hardware needs over a second to wake, longer than
/// the whole reel spins, so waking it on the click is too late.
pub(super) fn warm_surprise_me(cx: &App) {
    let sounds = models(cx).settings.read(cx).app.ui.shuffle_sounds;
    irori_services::audio::sfx::warm_shuffle_sfx(!sounds);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::TabKey;
    use irori_services::{SmartCategory, UserData};

    #[gpui_kit::test]
    fn rapid_appearance_choices_and_reset_are_saved_in_order(cx: &mut gpui_kit::TestAppContext) {
        use irori_core::{LibraryTopSection, settings::CoverHover};
        let _backend = crate::ui_tests::start(cx);
        let (send, read) = std::sync::mpsc::channel();
        let choices = [
            (CoverHover::Outline, LibraryTopSection::Favourites),
            (CoverHover::Lift, LibraryTopSection::Disabled),
            (
                CoverHover::Outline,
                LibraryTopSection::RecentlyPlayedInstalled,
            ),
            (CoverHover::Lift, LibraryTopSection::RecentlyPlayed),
        ];
        cx.update(|cx| {
            for (hover, section) in choices {
                persist_ui(cx, move |ui| ui.cover_hover = hover);
                super::super::look::persist_top_section(cx, section);
                let send = send.clone();
                irori_ui::state::enqueue_blocking(cx, move |b| {
                    let app = b.settings.app();
                    let _ = send.send((app.ui.cover_hover, app.library_top_section));
                });
            }
        });
        for choice in choices {
            assert_eq!(
                read.recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap(),
                choice
            );
        }
    }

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
