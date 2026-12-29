//! Integrations beyond the stores: desktop/menu/Steam shortcuts, the
//! `irori://` / `heroic://` URL protocol, extra game information from wikis,
//! AreWeAntiCheatYet data, Heroic's known fixes, SteamGridDB, IGDB, VNDB, LaunchBox's
//! box art, store discounts,
//! log helpers and importing launcher-level data from Heroic, Lutris,
//! Bottles, Faugus Launcher and Playnite.
//!
//! The function signatures in [`shortcuts`] (`ShortcutTargets`, `add`,
//! `remove`) are the contract used by `irori-services`; keep them stable.
//!
//! Every module keeps its caches on disk under `Paths::get().cache` and never
//! writes into other services' state: functions return typed values that the
//! caller applies.

pub mod anticheat;
pub mod discounts;
pub mod gamedb;
pub mod heroic_import;
pub mod igdb;
pub mod image_size;
pub mod known_fixes;
pub mod launchbox;
pub mod launchers_detect;
pub mod libretro_thumbs;
pub mod logs;
pub mod lutris;
pub mod lutris_import;
pub mod news_feeds;
pub mod pc_check;
pub mod playnite;
pub mod program_icon;
pub mod protocol;
pub mod releases;
pub mod screenscraper;
pub mod scummvm_import;
pub mod shortcuts;
pub mod steamgrid;
pub use irori_reviews::title_match;
pub mod vndb;
pub mod web_images;
pub mod wiki;
pub mod wikipedia;
pub mod wine_launchers;

mod util;
