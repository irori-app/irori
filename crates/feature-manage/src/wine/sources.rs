//! Grouping, plain-language copy, badges, and version-list compaction for the
//! Wine manager's downloadable Proton and Wine sources.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{App, Div, IntoElement as _, SharedString};
use irori_runtime::manager::{Release, ReleaseKind};
use irori_ui::i18n::t;

use super::ui::{PillTone, pill, pill_with_icon};

/// Number of recent numbered versions shown before collapsing older ones.
pub(super) const INITIAL_VISIBLE_VERSIONS: usize = 8;

/// Category used to organize downloadable sources in the selector menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceGroup {
    MoreProton,
    Recommended,
    Specialized,
    Legacy,
}

impl SourceGroup {
    pub(super) const ALL: [Self; 3] = [Self::Recommended, Self::Specialized, Self::Legacy];

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::MoreProton => t("manage.wine.group.more_proton"),
            Self::Recommended => t("manage.wine.group.recommended"),
            Self::Specialized => t("manage.wine.group.specialized"),
            Self::Legacy => t("manage.wine.group.legacy"),
        }
    }
}

/// Short usage tag displayed next to a source title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceBadge {
    Recommended,
    VrChat,
    Xbox,
    Experimental,
    OlderGpus,
    Discontinued,
}

impl SourceBadge {
    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Recommended => t("manage.wine.badge.recommended"),
            Self::VrChat => t("manage.wine.badge.vrchat"),
            Self::Xbox => t("manage.wine.badge.xbox"),
            Self::Experimental => t("manage.wine.badge.experimental"),
            Self::OlderGpus => t("manage.wine.badge.older_gpus"),
            Self::Discontinued => t("manage.wine.badge.discontinued"),
        }
    }

    pub(super) fn pill(self, cx: &App) -> Div {
        let tone = match self {
            Self::Recommended => PillTone::Accent,
            Self::VrChat | Self::Xbox => PillTone::Info,
            Self::Experimental => PillTone::Warning,
            Self::OlderGpus | Self::Discontinued => PillTone::Muted,
        };
        if matches!(self, Self::Recommended) {
            return pill_with_icon(
                Icon::new(IconName::Star).xsmall().into_any_element(),
                self.label(),
                tone,
                cx,
            );
        }
        pill(self.label(), tone, false, cx)
    }
}

/// Upstream project / maintainer shown alongside date and size on rolling
/// channel banners.
pub(super) fn source_maintainer(kind: ReleaseKind) -> &'static str {
    match kind {
        ReleaseKind::GeProton | ReleaseKind::WineGe => "GloriousEggroll",
        ReleaseKind::ProtonCachyOs => "CachyOS",
        ReleaseKind::ProtonWineland => "nanomatters",
        ReleaseKind::WineKron4ek => "Kron4ek",
        ReleaseKind::WineCrossover => "Heroic-Games-Launcher",
        ReleaseKind::WineStagingMac | ReleaseKind::GamePortingToolkit => "Gcenx",
        ReleaseKind::Sikarugir => "Sikarugir-App",
        ReleaseKind::NexusRuntime => "domsvoboda",
        ReleaseKind::DwProton => "dawn.wine",
        ReleaseKind::UmuProton => "Open-Wine-Components",
        ReleaseKind::ProtonEm => "BananaWorks07",
        ReleaseKind::ProtonGeRtsp => "SpookySkeletons",
        ReleaseKind::ProtonSarek => "pythonlover02",
    }
}

pub(super) fn source_group(kind: ReleaseKind) -> SourceGroup {
    match kind {
        ReleaseKind::GeProton
        | ReleaseKind::ProtonCachyOs
        | ReleaseKind::UmuProton
        | ReleaseKind::GamePortingToolkit
        | ReleaseKind::Sikarugir
        | ReleaseKind::WineCrossover
        | ReleaseKind::WineStagingMac => SourceGroup::Recommended,
        ReleaseKind::DwProton
        | ReleaseKind::ProtonEm
        | ReleaseKind::ProtonWineland
        | ReleaseKind::ProtonGeRtsp
        | ReleaseKind::NexusRuntime => SourceGroup::Specialized,
        ReleaseKind::WineKron4ek | ReleaseKind::ProtonSarek | ReleaseKind::WineGe => {
            SourceGroup::Legacy
        }
    }
}

pub(super) fn source_badge(kind: ReleaseKind) -> Option<SourceBadge> {
    match kind {
        ReleaseKind::GeProton | ReleaseKind::ProtonCachyOs | ReleaseKind::GamePortingToolkit => {
            Some(SourceBadge::Recommended)
        }
        ReleaseKind::ProtonGeRtsp => Some(SourceBadge::VrChat),
        ReleaseKind::NexusRuntime => Some(SourceBadge::Xbox),
        ReleaseKind::ProtonEm | ReleaseKind::ProtonWineland => Some(SourceBadge::Experimental),
        ReleaseKind::ProtonSarek => Some(SourceBadge::OlderGpus),
        ReleaseKind::WineGe => Some(SourceBadge::Discontinued),
        ReleaseKind::DwProton
        | ReleaseKind::UmuProton
        | ReleaseKind::WineKron4ek
        | ReleaseKind::Sikarugir
        | ReleaseKind::WineCrossover
        | ReleaseKind::WineStagingMac => None,
    }
}

pub(super) fn source_description(kind: ReleaseKind) -> SharedString {
    match kind {
        ReleaseKind::GeProton => t("manage.wine.source.ge_proton"),
        ReleaseKind::ProtonCachyOs => t("manage.wine.source.proton_cachyos"),
        ReleaseKind::ProtonWineland => t("manage.wine.source.proton_wineland"),
        ReleaseKind::WineGe => t("manage.wine.source.wine_ge"),
        ReleaseKind::WineKron4ek => t("manage.wine.source.wine_kron4ek"),
        ReleaseKind::NexusRuntime => t("manage.wine.source.nexus_runtime"),
        ReleaseKind::DwProton => t("manage.wine.source.dw_proton"),
        ReleaseKind::UmuProton => t("manage.wine.source.umu_proton"),
        ReleaseKind::ProtonEm => t("manage.wine.source.proton_em"),
        ReleaseKind::ProtonGeRtsp => t("manage.wine.source.proton_ge_rtsp"),
        ReleaseKind::ProtonSarek => t("manage.wine.source.proton_sarek"),
        ReleaseKind::WineCrossover => t("manage.wine.source.wine_crossover"),
        ReleaseKind::WineStagingMac => t("manage.wine.source.wine_staging_mac"),
        ReleaseKind::GamePortingToolkit => t("manage.wine.source.game_porting_toolkit"),
        ReleaseKind::Sikarugir => t("manage.wine.source.sikarugir"),
    }
}

/// Sources shown directly as primary quick-pick buttons. When four or fewer exist (macOS),
/// all of them fit without a secondary group or dropdown menu.
pub(super) fn quick_sources(available: &[ReleaseKind]) -> Vec<ReleaseKind> {
    if available.len() <= 4 {
        return available.to_vec();
    }
    [ReleaseKind::GeProton, ReleaseKind::ProtonCachyOs]
        .into_iter()
        .filter(|kind| available.contains(kind))
        .collect()
}

/// Additional Proton sources displayed after a subtle divider on platforms
/// with many downloadable builds (Linux).
pub(super) fn secondary_quick_sources(available: &[ReleaseKind]) -> Vec<ReleaseKind> {
    if available.len() <= 4 {
        return Vec::new();
    }
    [
        ReleaseKind::UmuProton,
        ReleaseKind::DwProton,
        ReleaseKind::ProtonEm,
    ]
    .into_iter()
    .filter(|kind| available.contains(kind))
    .collect()
}

/// Remaining sources not shown as quick-pick buttons, partitioned into
/// non-empty groups for the "More" menu.
pub(super) fn grouped_sources(available: &[ReleaseKind]) -> Vec<(SourceGroup, Vec<ReleaseKind>)> {
    let quick = quick_sources(available);
    let secondary = secondary_quick_sources(available);
    SourceGroup::ALL
        .into_iter()
        .filter_map(|group| {
            let items: Vec<ReleaseKind> = available
                .iter()
                .copied()
                .filter(|kind| {
                    !quick.contains(kind)
                        && !secondary.contains(kind)
                        && source_group(*kind) == group
                })
                .collect();
            (!items.is_empty()).then_some((group, items))
        })
        .collect()
}

/// Groups shown inside the "More" popover. On narrow/Deck widths, secondary
/// Proton sources fold into a leading `More Proton` group so the source bar
/// stays on one line.
pub(super) fn more_sources_groups(
    available: &[ReleaseKind],
    fold_secondary: bool,
) -> Vec<(SourceGroup, Vec<ReleaseKind>)> {
    let mut groups = Vec::new();
    if fold_secondary {
        let secondary = secondary_quick_sources(available);
        if !secondary.is_empty() {
            groups.push((SourceGroup::MoreProton, secondary));
        }
    }
    groups.extend(grouped_sources(available));
    groups
}

pub(super) fn is_latest_release(release: &Release) -> bool {
    release.is_latest()
}

/// Whether `kind`'s name, badge, or description matches a trimmed, lowercased `needle`.
fn source_matches_needle(kind: ReleaseKind, needle: &str) -> bool {
    kind.type_str().to_lowercase().contains(needle)
        || source_description(kind).to_lowercase().contains(needle)
        || source_badge(kind).is_some_and(|b| b.label().to_lowercase().contains(needle))
}

/// Other downloadable sources whose name, badge, or description matches `query`.
pub(super) fn matching_sources(
    available: &[ReleaseKind],
    current: ReleaseKind,
    query: &str,
) -> Vec<ReleaseKind> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    available
        .iter()
        .copied()
        .filter(|&kind| kind != current && source_matches_needle(kind, &needle))
        .collect()
}

/// Subset of releases to show for a source along with how many older builds are collapsed.
pub(super) struct VisibleReleases<'a> {
    pub(super) items: Vec<&'a Release>,
    pub(super) hidden_count: usize,
}

pub(super) fn visible_releases<'a>(
    kind: ReleaseKind,
    list: &'a [Release],
    query: &str,
    show_older: bool,
) -> VisibleReleases<'a> {
    let eligible: Vec<&Release> = list
        .iter()
        .filter(|r| !r.download.is_empty() || r.installed())
        .collect();
    let needle = query.trim().to_lowercase();
    if !needle.is_empty() {
        let mut items: Vec<&Release> = if source_matches_needle(kind, &needle) {
            eligible
        } else {
            eligible
                .into_iter()
                .filter(|r| {
                    r.version.to_lowercase().contains(&needle)
                        || r.kind.to_lowercase().contains(&needle)
                })
                .collect()
        };
        irori_core::util::sort_by_key(&mut items, |r| !is_latest_release(r));
        return VisibleReleases {
            items,
            hidden_count: 0,
        };
    }
    if show_older {
        let mut items = eligible;
        irori_core::util::sort_by_key(&mut items, |r| !is_latest_release(r));
        return VisibleReleases {
            items,
            hidden_count: 0,
        };
    }

    let mut items = Vec::with_capacity(eligible.len().min(INITIAL_VISIBLE_VERSIONS + 1));
    for release in &eligible {
        if is_latest_release(release) {
            items.push(*release);
        }
    }
    let mut numbered_seen = 0usize;
    for release in &eligible {
        if is_latest_release(release) {
            continue;
        }
        if numbered_seen < INITIAL_VISIBLE_VERSIONS {
            items.push(*release);
            numbered_seen += 1;
        } else if release.installed() {
            items.push(*release);
        }
    }
    let hidden_count = eligible.len().saturating_sub(items.len());
    VisibleReleases {
        items,
        hidden_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_release(version: &str, installed: bool) -> Release {
        let dir = installed.then(|| std::env::temp_dir().to_string_lossy().into_owned());
        Release {
            version: version.into(),
            kind: "GE-Proton".into(),
            download: format!("https://example.invalid/{version}.tar.gz"),
            is_installed: installed.then_some(true),
            install_dir: dir,
            ..Default::default()
        }
    }

    #[test]
    fn quick_and_grouped_sources_cover_linux_and_mac() {
        let linux = ReleaseKind::for_host(irori_core::HostPlatform::Linux);
        let primary = quick_sources(linux);
        let secondary = secondary_quick_sources(linux);
        assert_eq!(
            primary,
            vec![ReleaseKind::GeProton, ReleaseKind::ProtonCachyOs]
        );
        assert_eq!(
            secondary,
            vec![
                ReleaseKind::UmuProton,
                ReleaseKind::DwProton,
                ReleaseKind::ProtonEm
            ]
        );
        assert!(secondary.iter().all(|s| !primary.contains(s)));
        let groups = grouped_sources(linux);
        assert_eq!(groups.len(), 2);
        let more_items: Vec<ReleaseKind> =
            groups.into_iter().flat_map(|(_, items)| items).collect();
        assert!(
            more_items
                .iter()
                .all(|s| !primary.contains(s) && !secondary.contains(s))
        );
        assert_eq!(
            primary.len() + secondary.len() + more_items.len(),
            linux.len()
        );

        let mac = ReleaseKind::for_host(irori_core::HostPlatform::Mac);
        assert_eq!(quick_sources(mac), mac.to_vec());
        assert!(secondary_quick_sources(mac).is_empty());
        assert!(grouped_sources(mac).is_empty());
        assert!(more_sources_groups(mac, true).is_empty());

        let wide_more = more_sources_groups(linux, false);
        assert_eq!(wide_more.len(), 2);
        let narrow_more = more_sources_groups(linux, true);
        assert_eq!(narrow_more.len(), 3);
        assert_eq!(narrow_more[0].0, SourceGroup::MoreProton);
        assert_eq!(narrow_more[0].1, secondary);
    }

    #[test]
    fn visible_releases_keeps_latest_recent_and_installed_unless_expanded_or_searched() {
        crate::i18n::register();
        let mut list = vec![fake_release("GE-Proton-latest", false)];
        for i in (1..=12).rev() {
            list.push(fake_release(&format!("GE-Proton10-{i}"), i == 2));
        }

        let compact = visible_releases(ReleaseKind::GeProton, &list, "", false);
        assert_eq!(compact.items.len(), 10);
        assert_eq!(compact.hidden_count, 3);
        assert!(
            compact
                .items
                .iter()
                .any(|r| r.version == "GE-Proton-latest")
        );
        assert!(compact.items.iter().any(|r| r.version == "GE-Proton10-2"));

        let expanded = visible_releases(ReleaseKind::GeProton, &list, "", true);
        assert_eq!(expanded.items.len(), 13);
        assert_eq!(expanded.hidden_count, 0);

        let searched = visible_releases(ReleaseKind::GeProton, &list, "10-1", false);
        assert_eq!(searched.hidden_count, 0);
        assert_eq!(
            searched
                .items
                .iter()
                .map(|r| r.version.as_str())
                .collect::<Vec<_>>(),
            vec![
                "GE-Proton10-12",
                "GE-Proton10-11",
                "GE-Proton10-10",
                "GE-Proton10-1"
            ]
        );
    }

    #[test]
    fn visible_releases_pins_latest_first_even_behind_newer_prereleases() {
        crate::i18n::register();
        let list = vec![
            fake_release("Proton-EM-10.0-38-HDRTEST", false),
            fake_release("Proton-EM-10.0-37-HDR", false),
            fake_release("Proton-EM-latest", false),
            fake_release("Proton-EM-10.0-34", false),
        ];

        let compact = visible_releases(ReleaseKind::ProtonEm, &list, "", false);
        assert_eq!(compact.items[0].version, "Proton-EM-latest");
        assert_eq!(compact.items[1].version, "Proton-EM-10.0-38-HDRTEST");

        let expanded = visible_releases(ReleaseKind::ProtonEm, &list, "", true);
        assert_eq!(expanded.items[0].version, "Proton-EM-latest");
        assert_eq!(expanded.items[1].version, "Proton-EM-10.0-38-HDRTEST");
    }

    #[test]
    fn visible_releases_matches_version_source_name_and_description() {
        crate::i18n::register();
        let mut a = fake_release("wine-10.2-amd64", false);
        a.kind = ReleaseKind::WineKron4ek.type_str().into();
        let mut b = fake_release("wine-9.22-amd64", false);
        b.kind = ReleaseKind::WineKron4ek.type_str().into();
        let list = vec![a, b];

        let by_ver = visible_releases(ReleaseKind::WineKron4ek, &list, "10.2", false);
        assert_eq!(by_ver.items.len(), 1);
        assert_eq!(by_ver.items[0].version, "wine-10.2-amd64");

        let by_name = visible_releases(ReleaseKind::WineKron4ek, &list, "kron4ek", false);
        assert_eq!(by_name.items.len(), 2);

        let by_desc = visible_releases(ReleaseKind::WineKron4ek, &list, "classic", false);
        assert_eq!(by_desc.items.len(), 2);

        let ge = vec![fake_release("GE-Proton10-4", false)];
        let ge_desc = visible_releases(ReleaseKind::GeProton, &ge, "codecs", false);
        assert_eq!(ge_desc.items.len(), 1);

        let miss = visible_releases(ReleaseKind::WineKron4ek, &list, "vrchat", false);
        assert!(miss.items.is_empty());
    }

    #[test]
    fn more_builds_source_descriptions_are_concise_single_line_phrases() {
        crate::i18n::register();
        let linux = ReleaseKind::for_host(irori_core::HostPlatform::Linux);
        let more: Vec<ReleaseKind> = grouped_sources(linux)
            .into_iter()
            .flat_map(|(_, items)| items)
            .collect();
        assert_eq!(more.len(), 6);
        for kind in more {
            let desc = source_description(kind);
            assert!(!desc.trim().is_empty(), "{kind:?} has empty description");
            assert!(!desc.contains('\n'), "{kind:?} description has newline");
            assert!(
                desc.chars().count() <= 60,
                "{kind:?} description too long ({} chars): {desc}",
                desc.chars().count()
            );
        }
    }

    #[test]
    fn matching_sources_finds_other_sources_by_name_or_purpose() {
        crate::i18n::register();
        let linux = ReleaseKind::for_host(irori_core::HostPlatform::Linux);
        assert!(matching_sources(linux, ReleaseKind::GeProton, "   ").is_empty());

        let rtsp = matching_sources(linux, ReleaseKind::GeProton, "rtsp");
        assert!(rtsp.contains(&ReleaseKind::ProtonGeRtsp));
        assert!(!rtsp.contains(&ReleaseKind::GeProton));

        let vrchat = matching_sources(linux, ReleaseKind::GeProton, "vrchat");
        assert!(vrchat.contains(&ReleaseKind::ProtonGeRtsp));

        let xbox = matching_sources(linux, ReleaseKind::GeProton, "xbox");
        assert!(xbox.contains(&ReleaseKind::NexusRuntime));

        assert!(
            !matching_sources(linux, ReleaseKind::ProtonGeRtsp, "rtsp")
                .contains(&ReleaseKind::ProtonGeRtsp)
        );
    }
}
