//! Remote store trailer URL lookup cache, bounded visible-shelf playlist
//! prefetch, and idle-only neighbor lead-chunk warm for Big Screen previews.

use gpui_kit::App;
use irori_core::GameId;
use irori_ui::ambient_media;

use super::{BigPictureView, PageView, Tab};
use crate::layout::HomeLayout;

/// Snapshot of every input [`BigPictureView::sync_ambient`] depends on, so
/// 30 fps preview frame repaints skip controller updates and neighbor lookups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AmbientSyncKey {
    pub(super) revision: u64,
    pub(super) reduce_motion: bool,
    pub(super) window_active: bool,
    pub(super) idle: bool,
    pub(super) intro: bool,
    pub(super) tab: Tab,
    pub(super) layout: HomeLayout,
    pub(super) bg_art: bool,
    pub(super) blocking_overlay: bool,
    pub(super) show_log: bool,
    pub(super) page: Option<(GameId, PageView, bool)>,
    pub(super) focused: Option<GameId>,
    pub(super) focused_row: Option<usize>,
    pub(super) width: u32,
    pub(super) lib_rev: u64,
    pub(super) prefs: (bool, bool, bool, bool, bool, bool),
    pub(super) remote_url_ready: bool,
    pub(super) preview_steady: bool,
}

impl BigPictureView {
    /// Build the lightweight snapshot key used by `sync_ambient` to skip
    /// redundant controller updates on 30 fps preview frame ticks.
    pub(super) fn build_ambient_sync_key(
        &self,
        window_active: bool,
        width: u32,
        prefs: &irori_core::settings::AmbientMediaPrefs,
        cx: &App,
    ) -> AmbientSyncKey {
        let idle = self.idle.showing || self.welcome.is_some();
        let activity = irori_ui::backend(cx).activity.snapshot();
        let active = window_active
            && !self.hidden
            && !idle
            && !activity.busy()
            && self.launch_splash.is_none();
        let intro = self.intro.is_some();
        let blocking_overlay = self.overlay.is_some()
            && !matches!(self.overlay, Some(super::Overlay::Menu { .. }))
            || self
                .tuning
                .as_ref()
                .is_some_and(|t| t.picker_ix(cx).is_some())
            || self.look.editor.is_some();
        let focused = if let Some(page) = self.page.as_ref() {
            Some(page.id.clone())
        } else {
            self.tab_game().map(|g| g.id())
        };
        let offline = irori_ui::backend(cx).working_offline();
        AmbientSyncKey {
            revision: activity.revision,
            reduce_motion: irori_ui::style::reduce_motion(cx),
            window_active: active,
            idle,
            intro,
            tab: self.tab,
            layout: self.look.layout(),
            bg_art: matches!(self.look.theme().background, crate::theme::Background::Art),
            blocking_overlay,
            show_log: self.show_log,
            page: self
                .page
                .as_ref()
                .map(|p| (p.id.clone(), p.view, p.screenshot_lightbox.is_some())),
            focused_row: (self.page.is_none() && self.tab == Tab::Home)
                .then(|| self.home_focused().map(|(r, _)| r))
                .flatten(),
            width,
            lib_rev: self.catalog.0.revision,
            prefs: (
                prefs.game_previews,
                prefs.store_trailer_fallback,
                prefs.theme_music,
                prefs.collection_music,
                prefs.preview_sound,
                offline,
            ),
            remote_url_ready: focused
                .as_ref()
                .is_some_and(|id| self.trailers.cached(id).is_some()),
            preview_steady: active
                && !blocking_overlay
                && self.page.is_none()
                && self.tab == Tab::Home
                && focused.as_ref().is_some_and(|id| {
                    ambient_media::try_controller(cx)
                        .is_some_and(|c| c.read(cx).preview_steady_for(id))
                }),
            focused,
        }
    }

    pub(super) fn visible_shelf_game_ids(&self) -> [Option<GameId>; 6] {
        let (games, ix) = match self.tab {
            Tab::Home => {
                let Some((row, col)) = self.home_focused() else {
                    return Default::default();
                };
                (self.home_games(row), col)
            }
            Tab::Library => (self.library.games.as_slice(), self.library.ix),
        };
        let at = |d: isize| {
            ix.checked_add_signed(d)
                .and_then(|i| games.get(i))
                .map(|g| g.id())
        };
        [at(1), at(-1), at(2), at(-2), at(3), at(4)]
    }
}
