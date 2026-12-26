//! Sort & Group controls embedded inside the unified Filters & Sort popover.
//!
//! Uses the same capsule rail + coloured-icon pill language as the `Filters`
//! tab, paired with a single circular direction toggle button and a human
//! direction readout (`A → Z`, `Recent first`, `Most played`, etc.).

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::{LibrarySort, ScoreProvider};
use irori_ui::UiColors;
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;

use super::look::{
    Segment, control_label, primary_toggle_pill, segmented_bar, separator, surface_card,
};
use crate::filter::{Grouping, ViewFilter};
use crate::filters_panel::FilterModel;

/// Every sort order supported by search and saved views.
pub(crate) const ALL_SORTS: [LibrarySort; 11] = [
    LibrarySort::LastPlayed,
    LibrarySort::Title,
    LibrarySort::Playtime,
    LibrarySort::DateAdded,
    LibrarySort::Score,
    LibrarySort::InstallSize,
    LibrarySort::RecentActivity,
    LibrarySort::TimesPlayed,
    LibrarySort::Rating,
    LibrarySort::ReleaseDate,
    LibrarySort::InstalledFirst,
];

/// Every grouping supported by search and saved views.
pub(crate) const ALL_GROUPS: [Grouping; 13] = [
    Grouping::None,
    Grouping::Status,
    Grouping::Genre,
    Grouping::Store,
    Grouping::Category,
    Grouping::Mode,
    Grouping::Platform,
    Grouping::Developer,
    Grouping::Publisher,
    Grouping::Year,
    Grouping::Playtime,
    Grouping::Size,
    Grouping::Prefix,
];

const RAIL_SORTS: [LibrarySort; 3] = [
    LibrarySort::LastPlayed,
    LibrarySort::Title,
    LibrarySort::Playtime,
];

const PILL_SORTS: [LibrarySort; 6] = [
    LibrarySort::Score,
    LibrarySort::InstallSize,
    LibrarySort::DateAdded,
    LibrarySort::Rating,
    LibrarySort::ReleaseDate,
    LibrarySort::InstalledFirst,
];

const RAIL_GROUPS: [Grouping; 3] = [Grouping::None, Grouping::Status, Grouping::Store];

const PILL_GROUPS: [Grouping; 6] = [
    Grouping::Category,
    Grouping::Developer,
    Grouping::Year,
    Grouping::Playtime,
    Grouping::Size,
    Grouping::Prefix,
];

fn sort_icon(sort: LibrarySort) -> IconName {
    match sort {
        LibrarySort::LastPlayed => IconName::Clock,
        LibrarySort::Title => IconName::List,
        LibrarySort::Playtime => IconName::Timer,
        LibrarySort::DateAdded => IconName::CalendarClock,
        LibrarySort::Score => IconName::Trophy,
        LibrarySort::InstallSize => IconName::HardDrive,
        LibrarySort::RecentActivity => IconName::Flame,
        LibrarySort::TimesPlayed => IconName::Play,
        LibrarySort::Rating => IconName::Star,
        LibrarySort::ReleaseDate => IconName::CalendarDays,
        LibrarySort::InstalledFirst => IconName::Download,
    }
}

fn sort_tint(sort: LibrarySort, cx: &App) -> Hsla {
    let theme = cx.theme();
    match sort {
        LibrarySort::Score | LibrarySort::InstalledFirst => theme.success,
        LibrarySort::InstallSize | LibrarySort::Rating => theme.warning,
        LibrarySort::DateAdded | LibrarySort::LastPlayed => theme.info,
        LibrarySort::Playtime => theme.chart_5,
        _ => theme.muted_foreground,
    }
}

fn group_icon(group: Grouping) -> IconName {
    match group {
        Grouping::None => IconName::Ban,
        Grouping::Status => IconName::Flag,
        Grouping::Genre => IconName::Tag,
        Grouping::Store => IconName::Store,
        Grouping::Category => IconName::FolderOpen,
        Grouping::Mode => IconName::Gamepad2,
        Grouping::Platform => IconName::Monitor,
        Grouping::Developer => IconName::Building2,
        Grouping::Publisher => IconName::Bookmark,
        Grouping::Year => IconName::CalendarDays,
        Grouping::Playtime => IconName::Timer,
        Grouping::Size => IconName::HardDrive,
        Grouping::Prefix => IconName::Wine,
    }
}

fn group_tint(group: Grouping, cx: &App) -> Hsla {
    let theme = cx.theme();
    match group {
        Grouping::Status => theme.success,
        Grouping::Store | Grouping::Year => theme.info,
        Grouping::Category | Grouping::Playtime => theme.chart_5,
        Grouping::Developer | Grouping::Size => theme.warning,
        Grouping::Prefix => theme.primary,
        _ => theme.muted_foreground,
    }
}

/// Human-readable direction readout shown in the `Sort by` header.
fn direction_readout(sort: LibrarySort, ascending: bool) -> SharedString {
    match (sort, ascending) {
        (LibrarySort::Title, true) => "A → Z".into(),
        (LibrarySort::Title, false) => "Z → A".into(),
        (LibrarySort::LastPlayed | LibrarySort::RecentActivity, false) => {
            t("library.sort.dir.recent_first")
        }
        (LibrarySort::LastPlayed | LibrarySort::RecentActivity, true) => {
            t("library.sort.dir.oldest_first")
        }
        (LibrarySort::Playtime | LibrarySort::TimesPlayed, false) => {
            t("library.sort.dir.most_first")
        }
        (LibrarySort::Playtime | LibrarySort::TimesPlayed, true) => {
            t("library.sort.dir.least_first")
        }
        (LibrarySort::Score | LibrarySort::Rating, false) => t("library.sort.dir.highest_first"),
        (LibrarySort::Score | LibrarySort::Rating, true) => t("library.sort.dir.lowest_first"),
        (LibrarySort::InstallSize, false) => t("library.sort.dir.largest_first"),
        (LibrarySort::InstallSize, true) => t("library.sort.dir.smallest_first"),
        (LibrarySort::DateAdded | LibrarySort::ReleaseDate, false) => {
            t("library.sort.dir.newest_first")
        }
        (LibrarySort::DateAdded | LibrarySort::ReleaseDate, true) => {
            t("library.sort.dir.oldest_first")
        }
        (LibrarySort::InstalledFirst, true) => t("library.sort.installed_first"),
        (LibrarySort::InstalledFirst, false) => t("library.sort.dir.not_installed_first"),
    }
}

/// Whether `sort`'s natural order (`ViewFilter::descending == false`) runs ascending.
pub(crate) fn natural_is_ascending(sort: LibrarySort) -> bool {
    matches!(sort, LibrarySort::Title | LibrarySort::InstalledFirst)
}

/// Whether the library is currently ordered ascending for `(sort, descending)`.
pub(crate) fn sort_is_ascending(sort: LibrarySort, descending: bool) -> bool {
    if natural_is_ascending(sort) {
        !descending
    } else {
        descending
    }
}

/// The `ViewFilter::descending` flag that yields ascending (`want_ascending`)
/// or descending (`!want_ascending`) order for `sort`.
pub(crate) fn descending_for_direction(sort: LibrarySort, want_ascending: bool) -> bool {
    want_ascending != natural_is_ascending(sort)
}

fn section_header(label: SharedString, readout: SharedString, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .justify_between()
        .items_center()
        .gap_2()
        .child(control_label(label, cx))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .text_color(c.muted)
                .child(readout),
        )
        .into_any_element()
}

fn pick_sort(model: &Entity<FilterModel>, option: LibrarySort, cx: &mut App) {
    model.update(cx, |m, cx| {
        m.update(
            |f| {
                if f.sort != option {
                    f.sort = option;
                    f.descending = false;
                }
            },
            cx,
        )
    });
}

/// Render the Sort & Group section inside the unified Filters popover.
pub(crate) fn render_organize_section(
    model: Entity<FilterModel>,
    filter: &ViewFilter,
    cx: &App,
) -> AnyElement {
    let (sort, descending, group) = (filter.sort, filter.descending, filter.group);
    let c = UiColors::of(cx);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let is_ascending = sort_is_ascending(sort, descending);
    let dir_model = model.clone();
    let flip_tip = t("library.sort.dir.reverse");
    let dir_toggle = h_flex()
        .id("sort-dir-toggle")
        .debug_selector(|| "sort-dir-toggle".into())
        .flex_none()
        .size(rems(2.))
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.secondary.opacity(0.45))
        .border_1()
        .border_color(c.hairline)
        .text_color(c.fg)
        .cursor_pointer()
        .keyboard_focusable(cx)
        .hover(move |s| s.bg(hover_bg))
        .tooltip(move |window, cx| Tooltip::new(flip_tip.clone()).build(window, cx))
        .child(
            Icon::new(if is_ascending {
                IconName::ArrowUp
            } else {
                IconName::ArrowDown
            })
            .xsmall(),
        )
        .on_click(move |_, _, cx| {
            dir_model.update(cx, |m, cx| {
                m.update(
                    |f| {
                        let asc = sort_is_ascending(f.sort, f.descending);
                        f.descending = descending_for_direction(f.sort, !asc);
                    },
                    cx,
                )
            });
        });

    let sort_rail = h_flex()
        .w_full()
        .items_center()
        .gap_1p5()
        .child(div().flex_1().min_w_0().child(segmented_bar(
            RAIL_SORTS.into_iter().map(|option| {
                let m = model.clone();
                let label = match option {
                    LibrarySort::LastPlayed => t("library.sort.last_short"),
                    _ => crate::i18n::sort_label(option).into(),
                };
                let selected = option == sort;
                Segment::new(format!("sort-opt-{option:?}"), label, selected, move |cx| {
                    pick_sort(&m, option, cx);
                })
                .with_icon(
                    sort_icon(option),
                    if selected { c.primary } else { c.muted },
                    cx,
                )
            }),
            cx,
        )))
        .child(dir_toggle)
        .into_any_element();

    let sort_pills = h_flex()
        .w_full()
        .flex_wrap()
        .gap_1p5()
        .children(PILL_SORTS.into_iter().map(|option| {
            let m = model.clone();
            primary_toggle_pill(
                format!("sort-opt-{option:?}"),
                sort_icon(option),
                sort_tint(option, cx),
                crate::i18n::sort_label(option).into(),
                option == sort,
                move |cx| pick_sort(&m, option, cx),
                cx,
            )
        }))
        .into_any_element();

    let score_provider = filter.score_provider;
    let score_provider_bar = (sort == LibrarySort::Score).then(|| {
        let segments = ScoreProvider::ALL.into_iter().map(|provider| {
            let model = model.clone();
            let id = match provider {
                ScoreProvider::Default => "sort-score-provider-default",
                ScoreProvider::Metacritic => "sort-score-provider-metacritic",
                ScoreProvider::OpenCritic => "sort-score-provider-opencritic",
                ScoreProvider::Igdb => "sort-score-provider-igdb",
            };
            Segment::new(
                id,
                crate::i18n::score_provider_label(provider).into(),
                provider == score_provider,
                move |cx| {
                    model.update(cx, |m, cx| {
                        m.update(
                            |f| {
                                f.sort = LibrarySort::Score;
                                f.score_provider = provider;
                            },
                            cx,
                        );
                    });
                },
            )
        });
        v_flex()
            .debug_selector(|| "library-sort-score-provider".into())
            .w_full()
            .gap_1()
            .pt_0p5()
            .child(control_label(t("library.sort.score_provider.label"), cx))
            .child(segmented_bar(segments, cx))
            .into_any_element()
    });

    let sort_card = surface_card(
        [
            section_header(
                t("library.sort.section.sort_by"),
                direction_readout(sort, is_ascending),
                cx,
            ),
            sort_rail,
            sort_pills,
        ]
        .into_iter()
        .chain(score_provider_bar),
        cx,
    );

    let group_status_label: SharedString = if group == Grouping::None {
        t("library.sort.group_off")
    } else {
        group.label().into()
    };
    let group_rail = segmented_bar(
        RAIL_GROUPS.into_iter().map(|option| {
            let m = model.clone();
            let label: SharedString = match option {
                Grouping::None => t("library.sort.group_off"),
                Grouping::Status => t("library.sort.group_status_short"),
                _ => option.label().into(),
            };
            let selected = option == group;
            Segment::new(
                format!("group-opt-{option:?}"),
                label,
                selected,
                move |cx| {
                    m.update(cx, |m, cx| m.update(|f| f.group = option, cx));
                },
            )
            .with_icon(
                group_icon(option),
                if selected { c.primary } else { c.muted },
                cx,
            )
        }),
        cx,
    );
    let group_pills = h_flex()
        .w_full()
        .flex_wrap()
        .gap_1p5()
        .children(PILL_GROUPS.into_iter().map(|option| {
            let m = model.clone();
            primary_toggle_pill(
                format!("group-opt-{option:?}"),
                group_icon(option),
                group_tint(option, cx),
                option.label().into(),
                option == group,
                move |cx| {
                    m.update(cx, |m, cx| m.update(|f| f.group = option, cx));
                },
                cx,
            )
        }))
        .into_any_element();

    let group_card = surface_card(
        [
            section_header(t("library.toolbar.group_by"), group_status_label, cx),
            group_rail,
            group_pills,
        ],
        cx,
    );

    v_flex()
        .id("library-sort-panel")
        .debug_selector(|| "library-sort-panel".into())
        .w_full()
        .gap_2p5()
        .child(sort_card)
        .child(separator(cx))
        .child(group_card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sorts_and_groups_cover_every_option() {
        assert_eq!(ALL_SORTS.len(), LibrarySort::ALL.len());
        for s in LibrarySort::ALL {
            assert!(ALL_SORTS.contains(&s), "missing sort {s:?}");
        }
        assert_eq!(ALL_GROUPS.len(), Grouping::ALL.len());
        for g in Grouping::ALL {
            assert!(ALL_GROUPS.contains(&g), "missing grouping {g:?}");
        }
    }

    #[test]
    fn direction_mapping_matches_each_sort_orders_natural_direction() {
        for asc_natural in [LibrarySort::Title, LibrarySort::InstalledFirst] {
            assert!(sort_is_ascending(asc_natural, false));
            assert!(!sort_is_ascending(asc_natural, true));
            assert!(!descending_for_direction(asc_natural, true));
            assert!(descending_for_direction(asc_natural, false));
        }
        for desc_natural in [
            LibrarySort::LastPlayed,
            LibrarySort::Playtime,
            LibrarySort::InstallSize,
            LibrarySort::ReleaseDate,
            LibrarySort::DateAdded,
            LibrarySort::Score,
            LibrarySort::Rating,
            LibrarySort::TimesPlayed,
            LibrarySort::RecentActivity,
        ] {
            assert!(!sort_is_ascending(desc_natural, false));
            assert!(sort_is_ascending(desc_natural, true));
            assert!(descending_for_direction(desc_natural, true));
            assert!(!descending_for_direction(desc_natural, false));
        }
    }
}
