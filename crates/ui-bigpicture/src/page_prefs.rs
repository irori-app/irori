//! Game Page display preference resolution and shared detail formatting for
//! Big Picture views, reading in-memory cached settings with zero blocking I/O.

use gpui_kit::assets::IconName;
use gpui_kit::{App, Hsla, SharedString};
use irori_core::{ExtraInfo, GameId, GameInfo, InstallPlatform};
use irori_services::PlayStatus;
use irori_settings_schema::settings::{AppSettings, DetailRow};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use crate::Colors;

/// Effective Game Page visibility toggles for a Big Picture game view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BpPageDisplayPrefs {
    pub show_compat_badges: bool,
    pub show_hero_logos: bool,
    pub hidden_detail_rows: Vec<String>,
}

impl BpPageDisplayPrefs {
    /// Resolve preferences from `app` and an optional per-game
    /// `iroriHiddenDetailRows` override.
    pub fn from_app(app: &AppSettings, game_override: Option<Vec<String>>) -> Self {
        Self {
            show_compat_badges: app.ui.show_game_page_compat_badges,
            show_hero_logos: app.ui.show_hero_logos,
            hidden_detail_rows: game_override.unwrap_or_else(|| app.ui.hidden_detail_rows.clone()),
        }
    }

    /// Resolve effective display toggles for `id` using in-memory cached
    /// settings and per-game overrides (never blocks the UI thread).
    pub fn for_game(id: &GameId, cx: &App) -> Self {
        let app = models(cx).settings.read(cx).app.clone();
        let game_override = backend(cx)
            .settings
            .cached_overrides(id)
            .and_then(|o| o.hidden_detail_rows());
        Self::from_app(&app, game_override)
    }

    /// Whether `row` should be displayed for this game.
    pub fn shows_row(&self, row: DetailRow) -> bool {
        row.shown_in(&self.hidden_detail_rows)
    }
}

/// Formatted install size when store metadata or byte count provides one.
pub fn raw_install_size(game: &GameInfo) -> Option<String> {
    let install = game.install.as_ref()?;
    let size = install.install_size.trim();
    if !size.is_empty() {
        Some(size.to_string())
    } else {
        (install.install_size_bytes > 0)
            .then(|| irori_core::util::format_bytes(install.install_size_bytes))
    }
}

/// Emulated system display name for `game`, if any.
pub fn system_name(game: &GameInfo) -> Option<String> {
    game.system
        .as_deref()
        .and_then(crate::engines::systems::get)
        .map(|s| s.name.clone())
}

/// Concise platform compatibility summary for Big Picture's Details tab.
pub fn platform_compat_label(game: &GameInfo) -> SharedString {
    if let Some(name) = system_name(game) {
        return name.into();
    }
    if game.is_linux_native || game.platforms.contains(&InstallPlatform::Linux) {
        return t("bigpicture.page.compat_linux_native");
    }
    if game.is_mac_native || game.platforms.contains(&InstallPlatform::Mac) {
        return t("bigpicture.page.compat_mac_native");
    }
    t("bigpicture.page.compat_windows_proton")
}

/// Colour dot for a [`PlayStatus`].
pub fn status_color(status: Option<PlayStatus>, c: Colors) -> Hsla {
    match status {
        Some(PlayStatus::Playing) => c.green,
        Some(PlayStatus::Beaten) => c.primary,
        Some(PlayStatus::PlanToPlay) => c.blue,
        Some(PlayStatus::OnHold) => c.yellow,
        Some(PlayStatus::Abandoned) => c.danger,
        Some(PlayStatus::NotPlayed) | None => c.muted_foreground,
    }
}

/// Icon, translated label, and semantic colour for a Steam Deck status label.
pub fn deck_badge(status: &str, c: Colors) -> Option<(IconName, SharedString, Hsla)> {
    let (icon, key, color) = match status {
        "Verified" => (
            IconName::CircleCheck,
            "bigpicture.page.deck_verified",
            c.green,
        ),
        "Playable" => (IconName::Info, "bigpicture.page.deck_playable", c.yellow),
        "Unsupported" => (IconName::Ban, "bigpicture.page.deck_unsupported", c.danger),
        _ => return None,
    };
    Some((icon, t(key), color))
}

/// Best available genre slice for `game` (game metadata first, then extra).
pub fn genres<'a>(game: &'a GameInfo, extra: Option<&'a ExtraInfo>) -> &'a [String] {
    if !game.genres.is_empty() {
        &game.genres
    } else if let Some(e) = extra.filter(|e| !e.genres.is_empty()) {
        &e.genres
    } else {
        game.extra.as_ref().map_or(&[], |e| e.genres.as_slice())
    }
}

/// Best available release date string for `game`.
pub fn release_date<'a>(game: &'a GameInfo, extra: Option<&'a ExtraInfo>) -> Option<&'a str> {
    game.release_date
        .as_deref()
        .or_else(|| extra.and_then(|e| e.release_date.as_deref()))
        .or_else(|| game.extra.as_ref().and_then(|e| e.release_date.as_deref()))
}
