//! Storage view sorting, cleanup selection state, and localized labels.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{App, Hsla, SharedString, Styled as _};
use irori_core::util::format_bytes;
use irori_services_prefixes::storage::{
    Cleanup, CleanupItem, CleanupKind, GameSize, Holding, ItemNote, StorageReport,
};
use irori_ui::UiColors;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};

use super::{CLUSTER_MIN_SHARE, TREEMAP_TILES};

/// Allowed choices (in MB) for `AppSettings::art_cache_limit`.
pub(super) const ART_CACHE_LIMIT_OPTIONS: [u32; 6] = [0, 512, 1024, 2048, 5120, 10240];

pub(super) fn chart_colors(cx: &App) -> [Hsla; 5] {
    let th = cx.theme();
    [th.chart_1, th.chart_2, th.chart_3, th.chart_4, th.chart_5]
}

pub(super) fn card_box(cx: &App) -> gpui_kit::Div {
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .bg(c.secondary)
        .border_1()
        .border_color(c.hairline)
        .overflow_hidden()
}

/// Whether a cleanup category may contain saves or user files and requires manual review.
pub(super) fn is_check_saves(kind: CleanupKind) -> bool {
    matches!(
        kind,
        CleanupKind::OrphanPrefixes | CleanupKind::SteamLeftovers | CleanupKind::StrayFolders
    )
}

/// Whether an item is chosen until the user says otherwise.
pub(super) fn chosen_by_default(kind: CleanupKind) -> bool {
    matches!(
        kind,
        CleanupKind::DownloadLeftovers
            | CleanupKind::UnusedWineBuilds
            | CleanupKind::ArtCache
            | CleanupKind::Logs
    )
}

/// How the game list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GameSort {
    #[default]
    Size,
    LastPlayed,
    Name,
}

pub(super) fn sort_games_by<T>(items: &mut [T], sort: GameSort, game: impl Fn(&T) -> &GameSize) {
    let played = |g: &GameSize| {
        g.last_played
            .as_deref()
            .and_then(irori_core::util::parse_rfc3339)
    };
    match sort {
        GameSort::Size => items.sort_by_key(|x| std::cmp::Reverse(game(x).bytes)),
        GameSort::LastPlayed => items.sort_by(|a, b| {
            let (ga, gb) = (game(a), game(b));
            played(ga).cmp(&played(gb)).then(gb.bytes.cmp(&ga.bytes))
        }),
        GameSort::Name => items.sort_by(|a, b| {
            let (ga, gb) = (game(a), game(b));
            ga.title
                .to_lowercase()
                .cmp(&gb.title.to_lowercase())
                .then(gb.bytes.cmp(&ga.bytes))
        }),
    }
}

#[cfg(test)]
pub(crate) fn sorted_games(report: &StorageReport, sort: GameSort) -> Vec<GameSize> {
    let mut games: Vec<GameSize> = report
        .disks
        .iter()
        .flat_map(|d| d.games.iter().cloned())
        .collect();
    sort_games_by(&mut games, sort, |g| g);
    games
}

pub(super) fn partition_treemap(games: &[GameSize]) -> (Vec<&GameSize>, Vec<&GameSize>) {
    let nonzero: Vec<&GameSize> = games.iter().filter(|g| g.bytes > 0).collect();
    let total: f64 = nonzero.iter().map(|g| g.bytes as f64).sum();
    if total <= 0. {
        return (Vec::new(), Vec::new());
    }
    let threshold = total * CLUSTER_MIN_SHARE;
    let (mut major, mut minor) = (Vec::new(), Vec::new());
    for g in nonzero {
        if major.len() >= TREEMAP_TILES || (major.len() >= 4 && (g.bytes as f64) < threshold) {
            minor.push(g);
        } else {
            major.push(g);
        }
    }
    if minor.len() == 1
        && let Some(single) = minor.pop()
    {
        major.push(single);
    }
    (major, minor)
}

/// Whole days since `last_played` (RFC 3339), if it was ever played.
pub(crate) fn days_since(last_played: Option<&str>, now: i64) -> Option<i64> {
    let at = irori_core::util::parse_rfc3339(last_played?)?;
    Some((now - at).max(0) / 86_400)
}

/// "Played 3 days ago", "Played 7 months ago", "Never played".
pub(super) fn played_label(days: Option<i64>) -> SharedString {
    match days {
        None => t("settings.storage.played_never"),
        Some(0) => t("settings.storage.played_today"),
        Some(1) => t_args("settings.storage.played_days_one", &[("count", "1")]),
        Some(d) if d < 60 => t_args(
            "settings.storage.played_days_other",
            &[("count", &d.to_string())],
        ),
        Some(d) => {
            let months = d / 30;
            if months == 1 {
                t_args("settings.storage.played_months_one", &[("count", "1")])
            } else {
                t_args(
                    "settings.storage.played_months_other",
                    &[("count", &months.to_string())],
                )
            }
        }
    }
}

/// Which cleanup items the user has chosen, kept across rescans.
#[derive(Debug, Default)]
pub(crate) struct Selection {
    chosen: HashMap<CleanupKind, HashSet<PathBuf>>,
    seen: HashSet<PathBuf>,
}

impl Selection {
    pub(crate) fn sync(&mut self, report: &StorageReport) {
        for cleanup in &report.cleanups {
            let chosen = self.chosen.entry(cleanup.kind).or_default();
            chosen.retain(|path| cleanup.items.iter().any(|i| &i.path == path));
            for item in &cleanup.items {
                if self.seen.insert(item.path.clone()) && chosen_by_default(cleanup.kind) {
                    chosen.insert(item.path.clone());
                }
            }
        }
    }

    pub(crate) fn is_chosen(&self, kind: CleanupKind, path: &PathBuf) -> bool {
        self.chosen.get(&kind).is_some_and(|c| c.contains(path))
    }

    pub(crate) fn set(&mut self, kind: CleanupKind, path: PathBuf, chosen: bool) {
        let set = self.chosen.entry(kind).or_default();
        if chosen {
            set.insert(path);
        } else {
            set.remove(&path);
        }
    }

    pub(crate) fn set_all(&mut self, cleanup: &Cleanup, chosen: bool) {
        for item in &cleanup.items {
            self.set(cleanup.kind, item.path.clone(), chosen);
        }
    }

    pub(crate) fn items<'a>(&self, cleanup: &'a Cleanup) -> Vec<&'a CleanupItem> {
        cleanup
            .items
            .iter()
            .filter(|i| self.is_chosen(cleanup.kind, &i.path))
            .collect()
    }

    pub(crate) fn bytes(&self, cleanup: &Cleanup) -> u64 {
        self.items(cleanup).iter().map(|i| i.bytes).sum()
    }
}

pub(super) struct KindMeta {
    pub(super) id: &'static str,
    pub(super) priority: u8,
    pub(super) icon: IconName,
    pub(super) title: SharedString,
    pub(super) description: SharedString,
    pub(super) confirm_title: SharedString,
    pub(super) confirm_description: SharedString,
    pub(super) warning: Option<SharedString>,
    pub(super) safety: (SharedString, PillTone),
}

pub(super) fn kind_meta(kind: CleanupKind) -> KindMeta {
    let safe = || (t("settings.storage.cleanup.tag_safe"), PillTone::Success);
    let check = || {
        (
            t("settings.storage.cleanup.tag_check_saves"),
            PillTone::Warning,
        )
    };
    match kind {
        CleanupKind::DownloadLeftovers => KindMeta {
            id: "download_leftovers",
            priority: 0,
            icon: IconName::HardDriveDownload,
            title: t("settings.storage.cleanup.download_leftovers.title"),
            description: t("settings.storage.cleanup.download_leftovers.description"),
            confirm_title: t("settings.storage.cleanup.download_leftovers.confirm_title"),
            confirm_description: t(
                "settings.storage.cleanup.download_leftovers.confirm_description",
            ),
            warning: None,
            safety: safe(),
        },
        CleanupKind::ArtCache => KindMeta {
            id: "art_cache",
            priority: 1,
            icon: IconName::Image,
            title: t("settings.storage.cleanup.art_cache.title"),
            description: t("settings.storage.cleanup.art_cache.description"),
            confirm_title: t("settings.storage.cleanup.art_cache.confirm_title"),
            confirm_description: t("settings.storage.cleanup.art_cache.confirm_description"),
            warning: None,
            safety: safe(),
        },
        CleanupKind::Logs => KindMeta {
            id: "logs",
            priority: 2,
            icon: IconName::ScrollText,
            title: t("settings.storage.cleanup.logs.title"),
            description: t("settings.storage.cleanup.logs.description"),
            confirm_title: t("settings.storage.cleanup.logs.confirm_title"),
            confirm_description: t("settings.storage.cleanup.logs.confirm_description"),
            warning: None,
            safety: safe(),
        },
        CleanupKind::UnusedWineBuilds => KindMeta {
            id: "unused_wine_builds",
            priority: 3,
            icon: IconName::Wine,
            title: t("settings.storage.cleanup.unused_wine_builds.title"),
            description: t("settings.storage.cleanup.unused_wine_builds.description"),
            confirm_title: t("settings.storage.cleanup.unused_wine_builds.confirm_title"),
            confirm_description: t(
                "settings.storage.cleanup.unused_wine_builds.confirm_description",
            ),
            warning: None,
            safety: safe(),
        },
        CleanupKind::ShaderCaches => KindMeta {
            id: "shader_caches",
            priority: 4,
            icon: IconName::Cpu,
            title: t("settings.storage.cleanup.shader_caches.title"),
            description: t("settings.storage.cleanup.shader_caches.description"),
            confirm_title: t("settings.storage.cleanup.shader_caches.confirm_title"),
            confirm_description: t("settings.storage.cleanup.shader_caches.confirm_description"),
            warning: None,
            safety: (t("settings.storage.cleanup.tag_optional"), PillTone::Info),
        },
        CleanupKind::OrphanPrefixes => KindMeta {
            id: "orphan_prefixes",
            priority: 5,
            icon: IconName::FolderX,
            title: t("settings.storage.cleanup.orphan_prefixes.title"),
            description: t("settings.storage.cleanup.orphan_prefixes.description"),
            confirm_title: t("settings.storage.cleanup.orphan_prefixes.confirm_title"),
            confirm_description: t("settings.storage.cleanup.orphan_prefixes.confirm_description"),
            warning: Some(t("settings.storage.cleanup.orphan_prefixes.warning")),
            safety: check(),
        },
        CleanupKind::SteamLeftovers => KindMeta {
            id: "steam_leftovers",
            priority: 6,
            icon: IconName::Gamepad2,
            title: t("settings.storage.cleanup.steam_leftovers.title"),
            description: t("settings.storage.cleanup.steam_leftovers.description"),
            confirm_title: t("settings.storage.cleanup.steam_leftovers.confirm_title"),
            confirm_description: t("settings.storage.cleanup.steam_leftovers.confirm_description"),
            warning: Some(t("settings.storage.cleanup.steam_leftovers.warning")),
            safety: check(),
        },
        CleanupKind::StrayFolders => KindMeta {
            id: "stray_folders",
            priority: 7,
            icon: IconName::FolderOpen,
            title: t("settings.storage.cleanup.stray_folders.title"),
            description: t("settings.storage.cleanup.stray_folders.description"),
            confirm_title: t("settings.storage.cleanup.stray_folders.confirm_title"),
            confirm_description: t("settings.storage.cleanup.stray_folders.confirm_description"),
            warning: Some(t("settings.storage.cleanup.stray_folders.warning")),
            safety: check(),
        },
    }
}

pub(super) fn holding_label(holding: Holding) -> SharedString {
    match holding {
        Holding::Game => t("settings.storage.games"),
        Holding::Prefix => t("settings.storage.holding.prefixes"),
        Holding::WineBuild => t("settings.storage.holding.wine_builds"),
        Holding::Emulators => t("settings.storage.holding.emulators"),
        Holding::IroriData => t("settings.storage.holding.irori_data"),
        Holding::Unfinished => t("settings.storage.holding.unfinished"),
    }
}

/// What an item is, for its row and the confirmation (paths are kept in tooltips).
pub(super) fn item_label(item: &CleanupItem) -> SharedString {
    match &item.note {
        ItemNote::None => item.name().into(),
        ItemNote::PartOf(title) => t_args(
            "settings.storage.item.part_of",
            &[("file", &item.name()), ("title", title)],
        ),
        ItemNote::PrefixOf(title) => t_args(
            "settings.storage.item.prefix_of",
            &[("name", &item.name()), ("title", title)],
        ),
        ItemNote::Unfinished => t_args(
            "settings.storage.item.unfinished",
            &[("name", &item.name())],
        ),
        ItemNote::LauncherInstallers => t("settings.storage.item.launcher_installers"),
        ItemNote::LogFiles(1) => t("settings.storage.item.log_files_one"),
        ItemNote::LogFiles(count) => t_args(
            "settings.storage.item.log_files_other",
            &[("count", &count.to_string())],
        ),
        ItemNote::SteamPrefix(app, title) | ItemNote::SteamShaders(app, title) => {
            let prefix = matches!(item.note, ItemNote::SteamPrefix(..));
            let app = app.to_string();
            match (title, prefix) {
                (Some(title), true) => t_args(
                    "settings.storage.item.steam_prefix_of",
                    &[("title", title), ("app", &app)],
                ),
                (Some(title), false) => t_args(
                    "settings.storage.item.steam_shaders_of",
                    &[("title", title), ("app", &app)],
                ),
                (None, true) => t_args("settings.storage.item.steam_prefix", &[("app", &app)]),
                (None, false) => t_args("settings.storage.item.steam_shaders", &[("app", &app)]),
            }
        }
        ItemNote::ShadersOf(title) => t_args(
            "settings.storage.item.shaders_of",
            &[("file", &item.name()), ("title", title)],
        ),
        ItemNote::DriverShaders => t("settings.storage.item.driver_shaders"),
        ItemNote::ArtThumbnails => t("settings.storage.item.art_thumbnails"),
        ItemNote::ArtOriginals => t("settings.storage.item.art_originals"),
        ItemNote::StoreCatalogs => t("settings.storage.item.store_catalogs"),
    }
}

pub(super) fn holding_cleanup_target(holding: Holding) -> Option<CleanupKind> {
    match holding {
        Holding::Prefix => Some(CleanupKind::OrphanPrefixes),
        Holding::WineBuild => Some(CleanupKind::UnusedWineBuilds),
        Holding::IroriData => Some(CleanupKind::ArtCache),
        Holding::Unfinished => Some(CleanupKind::DownloadLeftovers),
        Holding::Game | Holding::Emulators => None,
    }
}

pub(super) fn art_cache_limit_text(limit_mib: u32) -> SharedString {
    crate::advanced::art_cache_limit_label(limit_mib)
}

pub(super) struct CleanupPlan {
    pub(super) title: SharedString,
    pub(super) intro: SharedString,
    pub(super) rows: Vec<(SharedString, u64)>,
    pub(super) bytes: u64,
    pub(super) trash: bool,
    pub(super) deletes: bool,
    pub(super) reloads_library: bool,
    pub(super) clears_art: bool,
    pub(super) single_kind: Option<CleanupKind>,
    pub(super) batch: Vec<(CleanupKind, Vec<PathBuf>)>,
}

pub(super) fn items_text(count: usize, bytes: u64) -> SharedString {
    if count == 1 {
        t_args(
            "settings.storage.items_one",
            &[("size", &format_bytes(bytes))],
        )
    } else {
        t_args(
            "settings.storage.items_other",
            &[
                ("count", &count.to_string()),
                ("size", &format_bytes(bytes)),
            ],
        )
    }
}

pub(super) fn count_items_text(count: usize) -> SharedString {
    if count == 1 {
        t("settings.storage.item_count_one")
    } else {
        t_args(
            "settings.storage.item_count_other",
            &[("count", &count.to_string())],
        )
    }
}
