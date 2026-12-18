//! Unified PC Mod Store provider abstraction across Thunderstore, GameBanana,
//! and Nexus Mods.

use serde::{Deserialize, Serialize};

use crate::model::ModSource;

/// Mod storefront provider filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModProviderKind {
    #[default]
    All,
    Thunderstore,
    GameBanana,
    Nexus,
    SteamWorkshop,
}

impl ModProviderKind {
    pub const FILTERS: [ModProviderKind; 4] = [
        ModProviderKind::All,
        ModProviderKind::Thunderstore,
        ModProviderKind::GameBanana,
        ModProviderKind::Nexus,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ModProviderKind::All => "All",
            ModProviderKind::Thunderstore => "Thunderstore",
            ModProviderKind::GameBanana => "GameBanana",
            ModProviderKind::Nexus => "Nexus Mods",
            ModProviderKind::SteamWorkshop => "Steam Workshop",
        }
    }
}

/// Sort order for unified storefront listings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModSort {
    #[default]
    Popular,
    Updated,
    Downloads,
    Endorsements,
}

impl ModSort {
    pub const ALL: [ModSort; 4] = [
        ModSort::Popular,
        ModSort::Updated,
        ModSort::Downloads,
        ModSort::Endorsements,
    ];
}

/// How clicking the standardized primary "Download" button installs a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreModAction {
    /// Direct 1-click download from Thunderstore (with automatic dependency resolution).
    DirectThunderstore {
        community: String,
        namespace: String,
        name: String,
        version: String,
        dep_count: usize,
    },
    /// Direct 1-click download from GameBanana (public API, zero API key).
    DirectGameBanana {
        game_id: u64,
        mod_id: u64,
        file_id: Option<u64>,
        file_name: Option<String>,
        download_url: Option<String>,
    },
    /// Direct download via Nexus Premium API (fetches primary file if `file_id` is `None`).
    DirectNexus {
        domain: String,
        mod_id: u64,
        file_id: Option<u64>,
    },
    /// Free Nexus Mods account: opens `?tab=files` in browser + registers `nxm://` handler.
    NexusBrowser {
        domain: String,
        mod_id: u64,
        files_url: String,
    },
    /// 1-click Steam Workshop subscribe & install via optional Aurelia backend.
    SteamWorkshopSubscribe { app_id: u32, published_file_id: u64 },
}

/// One normalized mod card returned by the unified PC Mod Store search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreModCard {
    /// Stable unique UI key (`"ts:..."`, `"gb:..."`, `"nexus:..."`).
    pub id: String,
    pub provider: ModProviderKind,
    pub name: String,
    pub author: String,
    pub version: Option<String>,
    pub summary: String,
    pub icon_url: Option<String>,
    pub page_url: Option<String>,
    pub downloads: u64,
    pub likes: u64,
    pub updated_at: Option<String>,
    pub categories: Vec<String>,
    pub dependencies: Vec<String>,
    /// Local installed mod id if already present in `ModList`.
    pub installed_mod_id: Option<String>,
    pub installed_version: Option<String>,
    pub has_update: bool,
    pub action: StoreModAction,
}

/// One paginated result from `Backend::mod_store_search`.
#[derive(Debug, Clone, Default)]
pub struct StoreSearchPage {
    pub cards: Vec<StoreModCard>,
    pub total: usize,
    pub has_more: bool,
    pub thunderstore_community: Option<String>,
    pub gamebanana_game_id: Option<u64>,
    pub nexus_domain: Option<String>,
    pub workshop_next_cursor: Option<String>,
    pub warnings: Vec<String>,
}

/// Available update for one installed mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModUpdateInfo {
    pub mod_id: String,
    pub name: String,
    pub current_version: String,
    pub latest_version: String,
    pub source: ModSource,
    pub download_url: Option<String>,
}

/// Markup format of a mod's full description or README.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RichBodyFormat {
    #[default]
    Markdown,
    Html,
    BbCode,
}

/// One dependency shown on a mod's detail page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModDependencyRef {
    pub name: String,
    pub author: Option<String>,
    pub version_req: Option<String>,
    pub is_loader: bool,
    /// Installed version if already present in the game's `ModList`.
    pub installed_version: Option<String>,
    /// Direct install action when missing and automatically resolvable.
    pub action: Option<StoreModAction>,
}

/// One downloadable version or file entry shown on a mod's detail page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModVersionEntry {
    pub version: String,
    pub file_name: Option<String>,
    pub file_id: Option<u64>,
    pub size_bytes: Option<u64>,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub download_url: Option<String>,
    pub category: Option<String>,
}

/// Rich, on-demand details for the dedicated Mod Detail view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreModDetail {
    pub body: String,
    pub body_format: RichBodyFormat,
    pub gallery_urls: Vec<String>,
    pub categories: Vec<String>,
    pub dependencies: Vec<ModDependencyRef>,
    pub versions: Vec<ModVersionEntry>,
    pub changelog: Option<String>,
    pub license: Option<String>,
    pub source_url: Option<String>,
    pub page_url: Option<String>,
    pub published_at: Option<String>,
    pub updated_at: Option<String>,
    pub size_bytes: Option<u64>,
    pub package_id: Option<String>,
    /// True when listing files/changelogs requires a connected Nexus API key.
    pub nexus_auth_required_for_files: bool,
}
