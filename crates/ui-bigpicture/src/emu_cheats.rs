//! Pure state, filter logic, and row-formatting helpers for Big Picture's
//! `Options -> Cheats & Patches` tab.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameId;
use irori_services_emulation::{CheatCategory, CheatEntry, CheatListResult, RaCompatibility};
use irori_ui::i18n::{t, t_args};

/// Filter cycled in Big Picture's Cheats & Patches Options tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BpCheatFilter {
    #[default]
    All,
    Fps60,
    Widescreen,
    Patches,
    Cheats,
}

impl BpCheatFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Fps60,
        Self::Widescreen,
        Self::Patches,
        Self::Cheats,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&x| x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn matches(self, cat: CheatCategory) -> bool {
        match self {
            Self::All => true,
            Self::Fps60 => cat == CheatCategory::Fps60,
            Self::Widescreen => cat == CheatCategory::Widescreen,
            Self::Patches => cat == CheatCategory::Patch,
            Self::Cheats => cat == CheatCategory::Cheat,
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::All => "bigpicture.cheats.filter_all",
            Self::Fps60 => "bigpicture.cheats.filter_fps60",
            Self::Widescreen => "bigpicture.cheats.filter_widescreen",
            Self::Patches => "bigpicture.cheats.filter_patches",
            Self::Cheats => "bigpicture.cheats.filter_cheats",
        })
    }
}

/// Per-game loaded cheats state cached on `BigPictureView`.
#[derive(Default)]
pub struct BpCheatsState {
    pub game_id: Option<GameId>,
    pub loading: bool,
    pub updating_official: bool,
    pub toggling: Option<String>,
    pub filter: BpCheatFilter,
    pub data: Option<CheatListResult>,
    pub error: Option<SharedString>,
}

impl BpCheatsState {
    /// Subtitle shown under the Cheats filter row reflecting loading, error,
    /// empty-state hint, or active/total count.
    pub fn filter_subtitle(&self) -> SharedString {
        let total = self.data.as_ref().map(|d| d.entries.len()).unwrap_or(0);
        let visible = self
            .data
            .as_ref()
            .map(|d| {
                d.entries
                    .iter()
                    .filter(|e| self.filter.matches(e.category))
                    .count()
            })
            .unwrap_or(0);
        let can_update = self.data.as_ref().is_some_and(|d| d.can_update_official);
        if self.loading {
            t("bigpicture.cheats.loading")
        } else if let Some(err) = self.error.clone() {
            err
        } else if total == 0 {
            t(if can_update {
                "bigpicture.cheats.empty_official_hint"
            } else {
                "bigpicture.cheats.empty_hint"
            })
        } else if self.filter != BpCheatFilter::All {
            t_args(
                "bigpicture.cheats.filtered_count_desc",
                &[
                    ("visible", visible.to_string().as_str()),
                    ("total", total.to_string().as_str()),
                ],
            )
        } else if total == 1 {
            t("bigpicture.cheats.count_desc_one")
        } else {
            t_args(
                "bigpicture.cheats.count_desc",
                &[("count", total.to_string().as_str())],
            )
        }
    }
}

/// Icon and formatted subtitle metadata for one [`CheatEntry`] row.
pub fn cheat_entry_meta(entry: &CheatEntry) -> (IconName, Option<SharedString>) {
    let mut parts: Vec<SharedString> = Vec::new();
    match entry.category {
        CheatCategory::Fps60 => parts.push(t("bigpicture.cheats.filter_fps60")),
        CheatCategory::Widescreen => parts.push(t("bigpicture.cheats.filter_widescreen")),
        CheatCategory::Patch => parts.push(t("bigpicture.cheats.filter_patches")),
        CheatCategory::Cheat => {}
    }
    match entry.ra_compat {
        RaCompatibility::Compatible => parts.push(t("bigpicture.cheats.ra_compatible")),
        RaCompatibility::DisablesHardcore => {
            parts.push(t("bigpicture.cheats.ra_disables_hardcore"))
        }
        RaCompatibility::Unknown => {}
    }
    if let Some(grp) = &entry.group {
        parts.push(SharedString::from(grp.clone()));
    }
    let subtitle = (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")));
    let icon = match entry.category {
        CheatCategory::Fps60 => IconName::Zap,
        CheatCategory::Widescreen => IconName::Maximize2,
        _ => IconName::Sparkles,
    };
    (icon, subtitle)
}
