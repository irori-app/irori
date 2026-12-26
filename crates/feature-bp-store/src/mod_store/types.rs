//! Data types for Big Picture's Mod Hub (`Overlay::ModStore`).

use std::path::PathBuf;

use gpui_kit::SharedString;
use irori_services_mods::mod_store::{
    ModStoreAction, ModStoreCard, StoreModEntry, StoreModProviderKind, StoreModSort, StoreModSource,
};
use irori_services_mods::workshop::WorkshopCard;
use irori_ui::i18n::t;

use crate::mod_store_detail::{format_bytes, format_count};
use irori_ui_bigpicture::row_helpers::cycle_slice;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModSourceTab {
    #[default]
    All,
    Installed,
    Workshop,
    Thunderstore,
    GameBanana,
    Nexus,
    Collections,
}

impl ModSourceTab {
    pub const STEAM_TABS: [Self; 7] = [
        Self::All,
        Self::Installed,
        Self::Workshop,
        Self::Thunderstore,
        Self::GameBanana,
        Self::Nexus,
        Self::Collections,
    ];

    pub const NON_STEAM_TABS: [Self; 6] = [
        Self::All,
        Self::Installed,
        Self::Thunderstore,
        Self::GameBanana,
        Self::Nexus,
        Self::Collections,
    ];

    pub fn visible_for_game(is_steam: bool) -> &'static [Self] {
        if is_steam {
            &Self::STEAM_TABS
        } else {
            &Self::NON_STEAM_TABS
        }
    }

    pub fn normalize_for_game(self, is_steam: bool) -> Self {
        if !is_steam && self == Self::Workshop {
            Self::All
        } else {
            self
        }
    }

    pub fn step_for_game(self, delta: isize, is_steam: bool) -> Self {
        cycle_slice(Self::visible_for_game(is_steam), self, delta)
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::All => t("bigpicture.mods.tab.all"),
            Self::Installed => t("bigpicture.mods.tab.installed"),
            Self::Workshop => SharedString::new_static("Workshop"),
            Self::Thunderstore => SharedString::new_static("Thunderstore"),
            Self::GameBanana => SharedString::new_static("GameBanana"),
            Self::Nexus => SharedString::new_static("Nexus"),
            Self::Collections => t("bigpicture.mods.tab.collections"),
        }
    }
}

pub(crate) fn sort_label(sort: StoreModSort) -> SharedString {
    t(match sort {
        StoreModSort::Popular => "bigpicture.mods.sort.popular",
        StoreModSort::Updated => "bigpicture.mods.sort.updated",
        StoreModSort::Downloads => "bigpicture.mods.sort.downloads",
        StoreModSort::Endorsements => "bigpicture.mods.sort.endorsements",
    })
}

pub(crate) fn next_sort(sort: StoreModSort) -> StoreModSort {
    cycle_slice(&StoreModSort::ALL, sort, 1)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModStoreFocus {
    #[default]
    Games,
    InstalledBar(usize),
    Mods,
}

/// Active secondary sheet inside Big Picture's Mod Hub (`Overlay::ModStore`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModOverlaySheet {
    /// Advanced deployment, LOOT, updates, and per-mod root controls.
    Advanced { ix: usize },
    /// Configured external mod tools, prefix health, launch confirm, and output promotion.
    Tools {
        ix: usize,
        confirm_tool_id: Option<String>,
        confirm_ix: usize,
    },
    /// Collection install sheet (Premium 1-click auto-FOMOD vs Desktop-required notice).
    CollectionAction {
        summary: irori_services_mods::CollectionSummary,
        ix: usize,
        desktop_notice: Option<SharedString>,
    },
}

/// True for 21:9 (`2560x1080`) and 32:9 (`3840x1080`) viewports where Big Picture
/// mod sheets render side-by-side instead of single stacked sheets.
pub(crate) fn is_ultrawide(m: irori_ui_bigpicture::layout::Metrics) -> bool {
    m.width / m.height.max(1.0) >= 2.05
}

pub(crate) fn format_version(v: &str) -> String {
    if v.starts_with(['v', 'V']) {
        v.to_string()
    } else {
        format!("v{v}")
    }
}

fn push_version(parts: &mut Vec<String>, version: Option<&str>) {
    if let Some(v) = version.filter(|s| !s.is_empty()) {
        parts.push(format_version(v));
    }
}

pub(crate) fn push_stat_counts(parts: &mut Vec<String>, downloads: u64, likes: u64) {
    if downloads > 0 {
        parts.push(format!("↓ {}", format_count(downloads)));
    }
    if likes > 0 {
        parts.push(format!("★ {}", format_count(likes)));
    }
}

#[derive(Debug, Clone)]
pub enum ModCardEntry {
    Store(Box<ModStoreCard>),
    Workshop(Box<WorkshopCard>),
}

impl ModCardEntry {
    pub(crate) fn id(&self) -> String {
        match self {
            Self::Store(c) => format!("bp-mod-s-{}", c.id),
            Self::Workshop(c) => format!("bp-mod-w-{}", c.id),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Store(c) => &c.name,
            Self::Workshop(c) => &c.title,
        }
    }

    pub(crate) fn author(&self) -> &str {
        match self {
            Self::Store(c) => &c.author,
            Self::Workshop(c) => &c.author,
        }
    }

    pub(crate) fn thumb_url(&self) -> Option<&str> {
        match self {
            Self::Store(c) => c.icon_url.as_deref().filter(|s| !s.is_empty()),
            Self::Workshop(c) => c.preview_url.as_deref().filter(|s| !s.is_empty()),
        }
    }

    pub(crate) fn page_url(&self) -> Option<&str> {
        match self {
            Self::Store(c) => c.page_url.as_deref().filter(|s| !s.is_empty()),
            Self::Workshop(c) => (!c.page_url.is_empty()).then_some(c.page_url.as_str()),
        }
    }

    pub(crate) fn provider_label(&self) -> &'static str {
        match self {
            Self::Workshop(_) => "Workshop",
            Self::Store(c) => match c.provider {
                StoreModProviderKind::Thunderstore => "Thunderstore",
                StoreModProviderKind::GameBanana => "GameBanana",
                StoreModProviderKind::Nexus => "Nexus",
                StoreModProviderKind::SteamWorkshop => "Workshop",
                StoreModProviderKind::All => "Mods",
            },
        }
    }

    pub(crate) fn is_nexus_browser(&self) -> bool {
        matches!(
            self,
            Self::Store(c) if matches!(c.action, ModStoreAction::NexusBrowser { .. })
        )
    }

    pub(crate) fn meta_line(&self) -> String {
        let mut parts = Vec::new();
        if !self.author().is_empty() {
            parts.push(self.author().to_string());
        }
        let (downloads, likes) = match self {
            Self::Store(c) => {
                push_version(&mut parts, c.version.as_deref());
                (c.downloads, c.likes)
            }
            Self::Workshop(c) => (u64::from(c.subscriptions), u64::from(c.votes_up)),
        };
        push_stat_counts(&mut parts, downloads, likes);
        parts.join(" · ")
    }

    pub(crate) fn installed(&self) -> bool {
        match self {
            Self::Store(c) => c.installed_mod_id.is_some(),
            Self::Workshop(c) => c.installed || c.subscribed,
        }
    }

    pub(crate) fn has_update(&self) -> bool {
        match self {
            Self::Store(c) => c.has_update,
            Self::Workshop(c) => c.update_available,
        }
    }
}

#[derive(Debug, Clone)]
pub enum InstalledModEntry {
    Local {
        entry: Box<StoreModEntry>,
        icon: Option<PathBuf>,
    },
    Workshop(Box<WorkshopCard>),
}

impl InstalledModEntry {
    pub(crate) fn id(&self) -> String {
        match self {
            Self::Local { entry, .. } => format!("bp-inst-l-{}", entry.id),
            Self::Workshop(card) => format!("bp-inst-w-{}", card.id),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Local { entry, .. } => &entry.name,
            Self::Workshop(card) => &card.title,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        match self {
            Self::Local { entry, .. } => entry.enabled,
            Self::Workshop(_) => true,
        }
    }

    pub(crate) fn provider_label(&self) -> &'static str {
        match self {
            Self::Workshop(_) => "Workshop",
            Self::Local { entry, .. } => match entry.source {
                StoreModSource::Thunderstore { .. } => "Thunderstore",
                StoreModSource::GameBanana { .. } => "GameBanana",
                StoreModSource::Nexus { .. } => "Nexus",
                StoreModSource::Archive { .. } => "Archive",
                StoreModSource::SteamWorkshop { .. } => "Workshop",
                StoreModSource::ToolOutput { .. } => "Tool Output",
            },
        }
    }

    pub(crate) fn meta_line(&self) -> String {
        let mut parts = Vec::new();
        let size = match self {
            Self::Local { entry, .. } => {
                if let Some(a) = entry.author.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(a.to_string());
                }
                push_version(&mut parts, entry.version.as_deref());
                entry.size
            }
            Self::Workshop(card) => {
                if !card.author.is_empty() {
                    parts.push(card.author.clone());
                }
                card.file_size
            }
        };
        if size > 0 {
            parts.push(format_bytes(size));
        }
        parts.join(" · ")
    }
}
