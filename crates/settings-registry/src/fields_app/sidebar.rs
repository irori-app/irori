//! Artwork and recent game preferences for the desktop sidebar.
use super::ui;
use crate::{
    FieldKind::{Choice, Text, Toggle},
    FieldSpec, TextKind,
    options::SIDEBAR_GAME_ART,
};
const G_SIDEBAR: &str = "settings.group.sidebar";

pub(super) const RECENT_LIMIT: FieldSpec = ui(
    "maxRecentGames",
    "settings.field.max_recent_games.label",
    G_SIDEBAR,
    Text(TextKind::Number { min: 1, max: 20 }),
)
.tooltip("settings.field.max_recent_games.tip")
.keywords(&["recent", "tray", "history", "recently played"]);
pub(super) const GAME_ART: FieldSpec = ui(
    "iroriUi.sidebarGameArt",
    "settings.field.ui_sidebar_game_art.label",
    G_SIDEBAR,
    Choice(SIDEBAR_GAME_ART),
)
.keywords(&["sidebar", "icon", "cover", "artwork", "thumbnail", "pinned"]);
pub(super) const SHOW_RECENT: FieldSpec = ui(
    "iroriUi.sidebarRecentGames",
    "settings.field.ui_sidebar_recent_games.label",
    G_SIDEBAR,
    Toggle,
)
.keywords(&["recent", "recently played", "sidebar", "hide", "history"]);
