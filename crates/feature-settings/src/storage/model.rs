//! Storage view palette, badges, sorting, cleanup selection state, and labels.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_core::util::format_bytes;
use irori_services::storage::{
    Cleanup, CleanupItem, CleanupKind, GameSize, Holding, ItemNote, StorageReport,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use super::{CLUSTER_MIN_SHARE, TREEMAP_TILES};

/// Allowed choices (in MB) for `AppSettings::art_cache_limit`.
pub(super) const ART_CACHE_LIMIT_OPTIONS: [u32; 6] = [0, 512, 1024, 2048, 5120, 10240];

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) bg: Hsla,
    pub(super) secondary: Hsla,
    pub(super) border: Hsla,
    pub(super) fg: Hsla,
    pub(super) muted_fg: Hsla,
    pub(super) track: Hsla,
    pub(super) primary: Hsla,
    pub(super) primary_fg: Hsla,
    pub(super) success: Hsla,
    pub(super) success_fg: Hsla,
    pub(super) info: Hsla,
    pub(super) info_fg: Hsla,
    pub(super) warning: Hsla,
    pub(super) warning_fg: Hsla,
    pub(super) danger: Hsla,
    pub(super) radius: gpui_kit::Pixels,
    pub(super) radius_lg: gpui_kit::Pixels,
    pub(super) charts: [Hsla; 5],
}

impl Palette {
    pub(super) fn of(cx: &App) -> Self {
        let th = cx.theme();
        let bg = th.background;
        let sec = th.secondary;
        Self {
            bg,
            secondary: sec,
            border: hairline_color(cx),
            fg: th.foreground,
            muted_fg: th.muted_foreground,
            track: th.muted,
            primary: th.primary,
            primary_fg: legible(th.primary, &[sec, bg], TEXT_CONTRAST, cx),
            success: th.success,
            success_fg: legible(th.success, &[sec, bg], TEXT_CONTRAST, cx),
            info: th.info,
            info_fg: legible(th.info, &[sec, bg], TEXT_CONTRAST, cx),
            warning: th.warning,
            warning_fg: legible(th.warning, &[sec, bg], TEXT_CONTRAST, cx),
            danger: th.danger,
            radius: th.radius,
            radius_lg: th.radius_lg,
            charts: [th.chart_1, th.chart_2, th.chart_3, th.chart_4, th.chart_5],
        }
    }

    pub(super) fn tone(self, tone: PillTone) -> (Hsla, Hsla, Hsla) {
        match tone {
            PillTone::Success => (
                self.success_fg,
                self.success.opacity(0.12),
                self.success.opacity(0.28),
            ),
            PillTone::Info => (
                self.info_fg,
                self.info.opacity(0.12),
                self.info.opacity(0.28),
            ),
            PillTone::Warning => (
                self.warning_fg,
                self.warning.opacity(0.13),
                self.warning.opacity(0.32),
            ),
            PillTone::Muted => (self.muted_fg, self.track.opacity(0.55), self.border),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum PillTone {
    Success,
    Info,
    Warning,
    Muted,
}

pub(super) fn pill_badge(label: SharedString, tone: PillTone, p: Palette) -> gpui_kit::Div {
    let (fg, bg, border) = p.tone(tone);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_medium()
        .text_color(fg)
        .child(label)
}

pub(super) fn card_box(p: Palette) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .rounded(p.radius_lg)
        .bg(p.secondary)
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
}

/// Whether a cleanup category may contain saves or user files and requires manual review.
pub(super) fn is_check_saves(kind: CleanupKind) -> bool {
    matches!(
        kind,
        CleanupKind::OrphanPrefixes | CleanupKind::SteamLeftovers | CleanupKind::StrayFolders
    )
}

/// Whether an item is chosen until the user says otherwise. A prefix or a
/// folder can hold saves or the user's own files, and a shader cache costs
/// stutter while it is compiled again, so those are picked by hand; the rest
/// is made again or downloaded again.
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
    /// Largest first.
    #[default]
    Size,
    /// Played longest ago first, never played before all.
    LastPlayed,
    /// Alphabetical by title.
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

/// Every disk's games in `sort` order.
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
    /// Items offered before, so a rescan doesn't choose again what the user
    /// left out.
    seen: HashSet<PathBuf>,
}

impl Selection {
    /// Follow a new report: forget items it no longer offers, and choose new
    /// ones as [`chosen_by_default`] says.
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

    /// The chosen items of `cleanup`, in its order.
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

pub(super) fn kind_id(kind: CleanupKind) -> &'static str {
    match kind {
        CleanupKind::DownloadLeftovers => "download_leftovers",
        CleanupKind::OrphanPrefixes => "orphan_prefixes",
        CleanupKind::SteamLeftovers => "steam_leftovers",
        CleanupKind::StrayFolders => "stray_folders",
        CleanupKind::UnusedWineBuilds => "unused_wine_builds",
        CleanupKind::ShaderCaches => "shader_caches",
        CleanupKind::ArtCache => "art_cache",
        CleanupKind::Logs => "logs",
    }
}

pub(super) fn kind_title(kind: CleanupKind) -> SharedString {
    match kind {
        CleanupKind::DownloadLeftovers => t("settings.storage.cleanup.download_leftovers.title"),
        CleanupKind::OrphanPrefixes => t("settings.storage.cleanup.orphan_prefixes.title"),
        CleanupKind::SteamLeftovers => t("settings.storage.cleanup.steam_leftovers.title"),
        CleanupKind::StrayFolders => t("settings.storage.cleanup.stray_folders.title"),
        CleanupKind::UnusedWineBuilds => t("settings.storage.cleanup.unused_wine_builds.title"),
        CleanupKind::ShaderCaches => t("settings.storage.cleanup.shader_caches.title"),
        CleanupKind::ArtCache => t("settings.storage.cleanup.art_cache.title"),
        CleanupKind::Logs => t("settings.storage.cleanup.logs.title"),
    }
}

pub(super) fn kind_description(kind: CleanupKind) -> SharedString {
    match kind {
        CleanupKind::DownloadLeftovers => {
            t("settings.storage.cleanup.download_leftovers.description")
        }
        CleanupKind::OrphanPrefixes => t("settings.storage.cleanup.orphan_prefixes.description"),
        CleanupKind::SteamLeftovers => t("settings.storage.cleanup.steam_leftovers.description"),
        CleanupKind::StrayFolders => t("settings.storage.cleanup.stray_folders.description"),
        CleanupKind::UnusedWineBuilds => {
            t("settings.storage.cleanup.unused_wine_builds.description")
        }
        CleanupKind::ShaderCaches => t("settings.storage.cleanup.shader_caches.description"),
        CleanupKind::ArtCache => t("settings.storage.cleanup.art_cache.description"),
        CleanupKind::Logs => t("settings.storage.cleanup.logs.description"),
    }
}

pub(super) fn kind_confirm_title(kind: CleanupKind) -> SharedString {
    match kind {
        CleanupKind::DownloadLeftovers => {
            t("settings.storage.cleanup.download_leftovers.confirm_title")
        }
        CleanupKind::OrphanPrefixes => t("settings.storage.cleanup.orphan_prefixes.confirm_title"),
        CleanupKind::SteamLeftovers => t("settings.storage.cleanup.steam_leftovers.confirm_title"),
        CleanupKind::StrayFolders => t("settings.storage.cleanup.stray_folders.confirm_title"),
        CleanupKind::UnusedWineBuilds => {
            t("settings.storage.cleanup.unused_wine_builds.confirm_title")
        }
        CleanupKind::ShaderCaches => t("settings.storage.cleanup.shader_caches.confirm_title"),
        CleanupKind::ArtCache => t("settings.storage.cleanup.art_cache.confirm_title"),
        CleanupKind::Logs => t("settings.storage.cleanup.logs.confirm_title"),
    }
}

pub(super) fn kind_confirm_description(kind: CleanupKind) -> SharedString {
    match kind {
        CleanupKind::DownloadLeftovers => {
            t("settings.storage.cleanup.download_leftovers.confirm_description")
        }
        CleanupKind::OrphanPrefixes => {
            t("settings.storage.cleanup.orphan_prefixes.confirm_description")
        }
        CleanupKind::SteamLeftovers => {
            t("settings.storage.cleanup.steam_leftovers.confirm_description")
        }
        CleanupKind::StrayFolders => {
            t("settings.storage.cleanup.stray_folders.confirm_description")
        }
        CleanupKind::UnusedWineBuilds => {
            t("settings.storage.cleanup.unused_wine_builds.confirm_description")
        }
        CleanupKind::ShaderCaches => {
            t("settings.storage.cleanup.shader_caches.confirm_description")
        }
        CleanupKind::ArtCache => t("settings.storage.cleanup.art_cache.confirm_description"),
        CleanupKind::Logs => t("settings.storage.cleanup.logs.confirm_description"),
    }
}

pub(super) fn kind_warning(kind: CleanupKind) -> Option<SharedString> {
    match kind {
        CleanupKind::OrphanPrefixes => Some(t("settings.storage.cleanup.orphan_prefixes.warning")),
        CleanupKind::SteamLeftovers => Some(t("settings.storage.cleanup.steam_leftovers.warning")),
        CleanupKind::StrayFolders => Some(t("settings.storage.cleanup.stray_folders.warning")),
        _ => None,
    }
}

pub(super) fn kind_icon(kind: CleanupKind) -> IconName {
    match kind {
        CleanupKind::DownloadLeftovers => IconName::HardDriveDownload,
        CleanupKind::OrphanPrefixes => IconName::FolderX,
        CleanupKind::SteamLeftovers => IconName::Gamepad2,
        CleanupKind::StrayFolders => IconName::FolderOpen,
        CleanupKind::UnusedWineBuilds => IconName::Wine,
        CleanupKind::ShaderCaches => IconName::Cpu,
        CleanupKind::ArtCache => IconName::Image,
        CleanupKind::Logs => IconName::ScrollText,
    }
}

pub(super) fn holding_label(holding: Holding) -> SharedString {
    t(match holding {
        Holding::Game => "settings.storage.games",
        Holding::Prefix => "settings.storage.holding.prefixes",
        Holding::WineBuild => "settings.storage.holding.wine_builds",
        Holding::Emulators => "settings.storage.holding.emulators",
        Holding::IroriData => "settings.storage.holding.irori_data",
        Holding::Unfinished => "settings.storage.holding.unfinished",
    })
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

pub(super) fn kind_priority(kind: CleanupKind) -> u8 {
    match kind {
        CleanupKind::DownloadLeftovers => 0,
        CleanupKind::ArtCache => 1,
        CleanupKind::Logs => 2,
        CleanupKind::UnusedWineBuilds => 3,
        CleanupKind::ShaderCaches => 4,
        CleanupKind::OrphanPrefixes => 5,
        CleanupKind::SteamLeftovers => 6,
        CleanupKind::StrayFolders => 7,
    }
}

pub(super) fn kind_safety_badge(kind: CleanupKind) -> (SharedString, PillTone) {
    match kind {
        CleanupKind::DownloadLeftovers
        | CleanupKind::ArtCache
        | CleanupKind::Logs
        | CleanupKind::UnusedWineBuilds => {
            (t("settings.storage.cleanup.tag_safe"), PillTone::Success)
        }
        CleanupKind::ShaderCaches => (t("settings.storage.cleanup.tag_optional"), PillTone::Info),
        CleanupKind::OrphanPrefixes | CleanupKind::SteamLeftovers | CleanupKind::StrayFolders => (
            t("settings.storage.cleanup.tag_check_saves"),
            PillTone::Warning,
        ),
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

pub(super) fn dialog_callout(
    icon: IconName,
    text: SharedString,
    tone: PillTone,
    p: Palette,
) -> AnyElement {
    let (fg, bg, border) = p.tone(tone);
    h_flex()
        .gap_2()
        .items_start()
        .px_3()
        .py_2()
        .rounded(p.radius)
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .child(
            Icon::new(icon)
                .small()
                .text_color(fg)
                .mt_0p5()
                .flex_shrink_0(),
        )
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

pub(super) struct CleanupPlan {
    pub(super) title: SharedString,
    pub(super) intro: SharedString,
    pub(super) rows: Vec<(SharedString, u64)>,
    pub(super) bytes: u64,
    pub(super) trash: bool,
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
