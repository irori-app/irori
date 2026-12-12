//! Data types for Big Picture's Mod Hub (`Overlay::ModStore`).

use std::path::PathBuf;

use gpui_kit::SharedString;
use irori_services::mod_store::{
    ModStoreAction, ModStoreCard, StoreModEntry, StoreModProviderKind, StoreModSort, StoreModSource,
};
use irori_services::workshop::WorkshopCard;
use irori_ui::i18n::t;

use crate::view::mod_store_detail::{format_bytes, format_count};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ModSourceTab {
    #[default]
    All,
    Installed,
    Workshop,
    Thunderstore,
    GameBanana,
    Nexus,
}

impl ModSourceTab {
    pub const STEAM_TABS: [Self; 6] = [
        Self::All,
        Self::Installed,
        Self::Workshop,
        Self::Thunderstore,
        Self::GameBanana,
        Self::Nexus,
    ];

    pub const NON_STEAM_TABS: [Self; 5] = [
        Self::All,
        Self::Installed,
        Self::Thunderstore,
        Self::GameBanana,
        Self::Nexus,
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
        let tabs = Self::visible_for_game(is_steam);
        let ix = tabs.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let len = tabs.len() as isize;
        tabs[(ix + delta).rem_euclid(len) as usize]
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::All => t("bigpicture.mods.tab.all"),
            Self::Installed => t("bigpicture.mods.tab.installed"),
            Self::Workshop => SharedString::from("Workshop"),
            Self::Thunderstore => SharedString::from("Thunderstore"),
            Self::GameBanana => SharedString::from("GameBanana"),
            Self::Nexus => SharedString::from("Nexus"),
        }
    }
}

pub(crate) fn sort_label(sort: StoreModSort) -> SharedString {
    match sort {
        StoreModSort::Popular => t("bigpicture.mods.sort.popular"),
        StoreModSort::Updated => t("bigpicture.mods.sort.updated"),
        StoreModSort::Downloads => t("bigpicture.mods.sort.downloads"),
        StoreModSort::Endorsements => t("bigpicture.mods.sort.endorsements"),
    }
}

pub(crate) fn next_sort(sort: StoreModSort) -> StoreModSort {
    let all = StoreModSort::ALL;
    let ix = all.iter().position(|s| *s == sort).unwrap_or(0);
    all[(ix + 1) % all.len()]
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ModStoreFocus {
    #[default]
    Games,
    Mods,
}

#[derive(Debug, Clone)]
pub(crate) enum ModCardEntry {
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

    pub(crate) fn title(&self) -> &str {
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
        match self {
            Self::Store(c) => {
                if let Some(v) = c.version.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(if v.starts_with('v') || v.starts_with('V') {
                        v.to_string()
                    } else {
                        format!("v{v}")
                    });
                }
                if c.downloads > 0 {
                    parts.push(format!("↓ {}", format_count(c.downloads)));
                }
                if c.likes > 0 {
                    parts.push(format!("★ {}", format_count(c.likes)));
                }
            }
            Self::Workshop(c) => {
                if c.subscriptions > 0 {
                    parts.push(format!("↓ {}", format_count(u64::from(c.subscriptions))));
                }
                if c.votes_up > 0 {
                    parts.push(format!("★ {}", format_count(u64::from(c.votes_up))));
                }
            }
        }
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
pub(crate) enum InstalledModEntry {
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

    pub(crate) fn title(&self) -> &str {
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
            },
        }
    }

    pub(crate) fn meta_line(&self) -> String {
        let mut parts = Vec::new();
        match self {
            Self::Local { entry, .. } => {
                if let Some(author) = entry.author.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(author.to_string());
                }
                if let Some(v) = entry.version.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(if v.starts_with('v') || v.starts_with('V') {
                        v.to_string()
                    } else {
                        format!("v{v}")
                    });
                }
                if entry.size > 0 {
                    parts.push(format_bytes(entry.size));
                }
            }
            Self::Workshop(card) => {
                if !card.author.is_empty() {
                    parts.push(card.author.clone());
                }
                if card.file_size > 0 {
                    parts.push(format_bytes(card.file_size));
                }
            }
        }
        parts.join(" · ")
    }
}
