//! Removable inline filter chips displayed next to the library toolbar's
//! Filters button, plus single-criterion clearing helpers.

use irori_core::Runner;
use irori_services::UserData;
use irori_ui::i18n::{t, t_args};

use crate::filter::{self, CategoryFilter, HiddenMode, InstallFilter, ReleaseWindow, ViewFilter};
use crate::views::TabKey;

/// Criterion represented by one removable inline filter chip in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FilterChipKind {
    Store,
    Account,
    Platform,
    Install,
    Favourites,
    Hidden,
    Offline,
    HideThirdParty,
    Updates,
    HideUnavailable,
    HasAchievements,
    CncDdraw,
    AchievementStatuses,
    Released,
    ReleaseYears,
    Systems,
    ExoCollections,
    Statuses,
    MaxAge,
    Modes,
    Controller,
    Genres,
    Tags,
    Developers,
    Publishers,
    Categories,
    ExcludedCategories,
}

impl FilterChipKind {
    pub(crate) fn id(self) -> &'static str {
        match self {
            FilterChipKind::Store => "store",
            FilterChipKind::Account => "account",
            FilterChipKind::Platform => "platform",
            FilterChipKind::Install => "install",
            FilterChipKind::Favourites => "favourites",
            FilterChipKind::Hidden => "hidden",
            FilterChipKind::Offline => "offline",
            FilterChipKind::HideThirdParty => "hide-third-party",
            FilterChipKind::Updates => "updates",
            FilterChipKind::HideUnavailable => "hide-unavailable",
            FilterChipKind::HasAchievements => "has-achievements",
            FilterChipKind::CncDdraw => "cnc-ddraw",
            FilterChipKind::AchievementStatuses => "achievement-statuses",
            FilterChipKind::Released => "released",
            FilterChipKind::ReleaseYears => "release-years",
            FilterChipKind::Systems => "systems",
            FilterChipKind::ExoCollections => "exo-collections",
            FilterChipKind::Statuses => "statuses",
            FilterChipKind::MaxAge => "max-age",
            FilterChipKind::Modes => "modes",
            FilterChipKind::Controller => "controller",
            FilterChipKind::Genres => "genres",
            FilterChipKind::Tags => "tags",
            FilterChipKind::Developers => "developers",
            FilterChipKind::Publishers => "publishers",
            FilterChipKind::Categories => "categories",
            FilterChipKind::ExcludedCategories => "excluded-categories",
        }
    }
}

/// One removable inline filter chip displayed next to the Filters button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilterChip {
    pub(crate) kind: FilterChipKind,
    pub(crate) label: String,
}

fn push_bool_chips(filter: &ViewFilter, active_tab: Option<&TabKey>, out: &mut Vec<FilterChip>) {
    let tab_is_installed =
        active_tab == Some(&TabKey::Installed) && filter.install == InstallFilter::Installed;
    let bool_chips = [
        (
            !tab_is_installed && filter.install == InstallFilter::Installed,
            FilterChipKind::Install,
            "library.filter.describe.installed",
        ),
        (
            !tab_is_installed && filter.install == InstallFilter::NotInstalled,
            FilterChipKind::Install,
            "library.filter.describe.not_installed",
        ),
        (
            filter.favourites_only && active_tab != Some(&TabKey::Favorites),
            FilterChipKind::Favourites,
            "library.filter.describe.favourites",
        ),
        (
            filter.hidden == HiddenMode::Show,
            FilterChipKind::Hidden,
            "library.filter.describe.hidden_shown",
        ),
        (
            filter.hidden == HiddenMode::Only,
            FilterChipKind::Hidden,
            "library.filter.describe.hidden_only",
        ),
        (
            filter.offline_only,
            FilterChipKind::Offline,
            "library.filter.describe.offline",
        ),
        (
            filter.hide_third_party,
            FilterChipKind::HideThirdParty,
            "library.filter.describe.no_third_party",
        ),
        (
            filter.updates_only,
            FilterChipKind::Updates,
            "library.filter.describe.updates",
        ),
        (
            filter.hide_unavailable,
            FilterChipKind::HideUnavailable,
            "library.filter.describe.missing_hidden",
        ),
        (
            filter.has_achievements_only,
            FilterChipKind::HasAchievements,
            "library.filters.has_achievements",
        ),
        (
            filter.cnc_ddraw_only,
            FilterChipKind::CncDdraw,
            "library.filters.cnc_ddraw",
        ),
    ];
    for (active, kind, key) in bool_chips {
        if active {
            out.push(FilterChip {
                kind,
                label: t(key).to_string(),
            });
        }
    }
}

fn push_category_chips(
    filter: &ViewFilter,
    active_tab: Option<&TabKey>,
    user: &UserData,
    sep: &str,
    out: &mut Vec<FilterChip>,
) {
    let tab_is_this_collection = matches!(
        active_tab,
        Some(TabKey::Collection(id))
            if filter.categories.is_empty()
                && filter.smart_categories.len() == 1
                && filter.smart_categories.contains(id)
    ) || matches!(
        active_tab,
        Some(TabKey::ManualCollection(name))
            if filter.smart_categories.is_empty()
                && filter.categories.len() == 1
                && filter.categories.contains(&CategoryFilter::Named(name.clone()))
    );
    if !tab_is_this_collection {
        let heading = filter.category_heading(user);
        match filter.category_names(user).len() {
            0 => {}
            1 => out.push(FilterChip {
                kind: FilterChipKind::Categories,
                label: t_args("library.filter.describe.category", &[("name", &heading)])
                    .to_string(),
            }),
            _ => out.push(FilterChip {
                kind: FilterChipKind::Categories,
                label: t_args("library.filter.describe.categories", &[("names", &heading)])
                    .to_string(),
            }),
        }
    }

    let left_out = filter.excluded_names(user);
    if !left_out.is_empty() {
        out.push(FilterChip {
            kind: FilterChipKind::ExcludedCategories,
            label: t_args(
                "library.filter.describe.not_in_categories",
                &[("names", &left_out.join(sep))],
            )
            .to_string(),
        });
    }
}

/// Active filter criteria that should surface as inline removable chips.
///
/// When `active_tab` already communicates the sole implicit criterion (for
/// example `Installed`, `Favorites`, or a single dynamic collection), that
/// criterion is omitted so the toolbar never duplicates the selected tab.
pub(crate) fn active_filter_chips(
    filter: &ViewFilter,
    active_tab: Option<&TabKey>,
    user: &UserData,
) -> Vec<FilterChip> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<FilterChip>, kind: FilterChipKind, label: String| {
        out.push(FilterChip { kind, label });
    };

    let sep = t("library.filter.list_separator");
    let push_joined = |out: &mut Vec<FilterChip>, kind: FilterChipKind, parts: Vec<String>| {
        if !parts.is_empty() {
            out.push(FilterChip {
                kind,
                label: parts.join(&sep),
            });
        }
    };
    let selected_stores = filter.selected_stores();
    let tab_is_emulated = active_tab == Some(&TabKey::Emulated)
        && selected_stores.len() == 1
        && selected_stores.contains(&Runner::Emulation);
    if !tab_is_emulated {
        push_joined(
            &mut out,
            FilterChipKind::Store,
            selected_stores
                .iter()
                .map(|r| irori_ui::i18n::runner_name(r).to_string())
                .collect(),
        );
    }
    if let Some(account) = &filter.account {
        push(
            &mut out,
            FilterChipKind::Account,
            irori_ui::i18n::runner_name(&account.runner).to_string(),
        );
    }
    if let Some(p) = filter.platform {
        push(
            &mut out,
            FilterChipKind::Platform,
            filter::platform_label(p),
        );
    }
    push_bool_chips(filter, active_tab, &mut out);
    push_joined(
        &mut out,
        FilterChipKind::AchievementStatuses,
        filter
            .achievement_statuses
            .iter()
            .map(|s| filter::achievement_status_label(*s).to_string())
            .collect(),
    );
    if filter.released != ReleaseWindow::Any {
        let when = filter.released.label();
        push(
            &mut out,
            FilterChipKind::Released,
            t_args("library.filter.describe.released", &[("when", &when)]).to_string(),
        );
    }
    push_joined(
        &mut out,
        FilterChipKind::ReleaseYears,
        filter
            .release_years
            .iter()
            .rev()
            .map(ToString::to_string)
            .collect(),
    );
    if !tab_is_emulated {
        push_joined(
            &mut out,
            FilterChipKind::Systems,
            filter
                .systems
                .iter()
                .map(|id| {
                    irori_engines::systems::get(id).map_or_else(|| id.clone(), |s| s.short.clone())
                })
                .collect(),
        );
    }
    push_joined(
        &mut out,
        FilterChipKind::ExoCollections,
        filter.exo_collections.iter().cloned().collect(),
    );
    push_joined(
        &mut out,
        FilterChipKind::Statuses,
        filter
            .statuses
            .iter()
            .map(|s| irori_ui::play_status::label(*s).to_string())
            .collect(),
    );
    if let Some(age) = filter.max_age {
        let key = if filter.include_unrated {
            "library.filter.describe.max_age_unrated"
        } else {
            "library.filter.describe.max_age"
        };
        push(
            &mut out,
            FilterChipKind::MaxAge,
            t_args(key, &[("age", &age.to_string())]).to_string(),
        );
    }
    push_joined(
        &mut out,
        FilterChipKind::Modes,
        filter
            .modes
            .iter()
            .map(|m| irori_ui::game_mode::label(*m).to_string())
            .collect(),
    );
    if let Some(level) = filter.controller {
        push(
            &mut out,
            FilterChipKind::Controller,
            filter::controller_label(level).to_string(),
        );
    }
    push_joined(
        &mut out,
        FilterChipKind::Genres,
        filter.genres.iter().cloned().collect(),
    );
    push_joined(
        &mut out,
        FilterChipKind::Tags,
        filter.tags.iter().cloned().collect(),
    );
    for (set, kind, key) in [
        (
            &filter.developers,
            FilterChipKind::Developers,
            "library.filter.describe.developers",
        ),
        (
            &filter.publishers,
            FilterChipKind::Publishers,
            "library.filter.describe.publishers",
        ),
    ] {
        if !set.is_empty() {
            let names: Vec<&str> = set.iter().map(String::as_str).collect();
            push(
                &mut out,
                kind,
                t_args(key, &[("names", &names.join(&sep))]).to_string(),
            );
        }
    }
    push_category_chips(filter, active_tab, user, &sep, &mut out);
    out
}

/// Clear the single filter criterion represented by `kind` without disturbing
/// other active criteria, search text, sorting, or grouping.
pub(crate) fn remove_filter_chip(filter: &mut ViewFilter, kind: FilterChipKind) {
    match kind {
        FilterChipKind::Store => filter.clear_stores(),
        FilterChipKind::Account => filter.account = None,
        FilterChipKind::Platform => filter.platform = None,
        FilterChipKind::Install => filter.install = InstallFilter::Any,
        FilterChipKind::Favourites => filter.favourites_only = false,
        FilterChipKind::Hidden => filter.hidden = HiddenMode::Hide,
        FilterChipKind::Offline => filter.offline_only = false,
        FilterChipKind::HideThirdParty => filter.hide_third_party = false,
        FilterChipKind::Updates => filter.updates_only = false,
        FilterChipKind::HideUnavailable => filter.hide_unavailable = false,
        FilterChipKind::HasAchievements => filter.has_achievements_only = false,
        FilterChipKind::CncDdraw => filter.cnc_ddraw_only = false,
        FilterChipKind::AchievementStatuses => filter.achievement_statuses.clear(),
        FilterChipKind::Released => filter.released = ReleaseWindow::Any,
        FilterChipKind::ReleaseYears => filter.release_years.clear(),
        FilterChipKind::Systems => filter.systems.clear(),
        FilterChipKind::ExoCollections => filter.exo_collections.clear(),
        FilterChipKind::Statuses => filter.statuses.clear(),
        FilterChipKind::MaxAge => {
            filter.max_age = None;
            filter.include_unrated = false;
        }
        FilterChipKind::Modes => filter.modes.clear(),
        FilterChipKind::Controller => filter.controller = None,
        FilterChipKind::Genres => filter.genres.clear(),
        FilterChipKind::Tags => filter.tags.clear(),
        FilterChipKind::Developers => filter.developers.clear(),
        FilterChipKind::Publishers => filter.publishers.clear(),
        FilterChipKind::Categories => {
            filter.categories.clear();
            filter.smart_categories.clear();
            filter.ext_collections.clear();
        }
        FilterChipKind::ExcludedCategories => {
            filter.excluded_categories.clear();
            filter.excluded_smart_categories.clear();
        }
    }
}
