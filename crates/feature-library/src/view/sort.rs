//! Sort & Group controls embedded inside the unified Filters & Sort popover.
//!
//! Shows the 6 primary sorts, 5 primary groupings, an Asc/Desc toggle, and a
//! collapsible "More options" drawer holding the remaining 5 sorts and 7
//! groupings (auto-expanding whenever a secondary sort or grouping is active).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::{LibrarySort, ScoreProvider};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;

use super::look::{Segment, active_accent, control_label, segmented_bar, toggle_pill};
use crate::filter::{Grouping, ViewFilter};
use crate::filters_panel::FilterModel;

/// Primary sort orders always visible in the Sort & Group section.
pub(crate) const PRIMARY_SORTS: [LibrarySort; 6] = [
    LibrarySort::LastPlayed,
    LibrarySort::Title,
    LibrarySort::Playtime,
    LibrarySort::DateAdded,
    LibrarySort::Score,
    LibrarySort::InstallSize,
];

/// Secondary sort orders housed inside "More options".
pub(crate) const SECONDARY_SORTS: [LibrarySort; 5] = [
    LibrarySort::RecentActivity,
    LibrarySort::TimesPlayed,
    LibrarySort::Rating,
    LibrarySort::ReleaseDate,
    LibrarySort::InstalledFirst,
];

/// Primary groupings always visible in the Sort & Group section.
pub(crate) const PRIMARY_GROUPS: [Grouping; 5] = [
    Grouping::None,
    Grouping::Status,
    Grouping::Genre,
    Grouping::Store,
    Grouping::Category,
];

/// Secondary groupings housed inside "More options".
pub(crate) const SECONDARY_GROUPS: [Grouping; 7] = [
    Grouping::Mode,
    Grouping::Platform,
    Grouping::Developer,
    Grouping::Publisher,
    Grouping::Year,
    Grouping::Playtime,
    Grouping::Size,
];

/// Whether `sort` or `group` lives in the secondary "More options" drawer.
pub(crate) fn has_secondary_active(sort: LibrarySort, group: Grouping) -> bool {
    SECONDARY_SORTS.contains(&sort) || SECONDARY_GROUPS.contains(&group)
}

/// Whether `sort`'s natural order (`ViewFilter::descending == false`) runs
/// ascending (A->Z for Title, installed before uninstalled for Installed first)
/// rather than descending (newest/highest/most first for date and numeric sorts).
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

/// Render the Sort & Group section inside the unified Filters popover.
pub(crate) fn render_organize_section(
    model: Entity<FilterModel>,
    filter: &ViewFilter,
    more_expanded: bool,
    on_toggle_more: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let sort = filter.sort;
    let descending = filter.descending;
    let group = filter.group;
    let secondary_active = has_secondary_active(sort, group);
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let secondary = theme.secondary;
    let hover = irori_ui::surface::hover_wash(cx);

    let is_ascending = sort_is_ascending(sort, descending);
    let asc_model = model.clone();
    let desc_model = model.clone();
    let dir_pill =
        |id: &'static str, label: SharedString, selected: bool, on_click: Box<dyn Fn(&mut App)>| {
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .justify_center()
                .items_center()
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(selected, |el| {
                    el.bg(primary.opacity(0.16))
                        .border_color(primary.opacity(0.65))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!selected, |el| {
                    el.border_color(gpui_kit::transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover).text_color(fg))
                })
                .child(div().min_w_0().truncate().child(label))
                .on_click(move |_, _, cx| on_click(cx))
        };
    let direction = h_flex()
        .w(rems(8.75))
        .flex_none()
        .p_0p5()
        .gap_0p5()
        .rounded_full()
        .bg(secondary.opacity(0.45))
        .border_1()
        .border_color(border)
        .child(dir_pill(
            "sort-dir-asc",
            t("library.sort.asc"),
            is_ascending,
            Box::new(move |cx| {
                asc_model.update(cx, |m, cx| {
                    m.update(
                        |f| f.descending = descending_for_direction(f.sort, true),
                        cx,
                    )
                });
            }),
        ))
        .child(dir_pill(
            "sort-dir-desc",
            t("library.sort.desc"),
            !is_ascending,
            Box::new(move |cx| {
                desc_model.update(cx, |m, cx| {
                    m.update(
                        |f| f.descending = descending_for_direction(f.sort, false),
                        cx,
                    )
                });
            }),
        ));

    let sort_pills = |items: &[LibrarySort]| -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .children(items.iter().copied().map(|option| {
                let model = model.clone();
                toggle_pill(
                    SharedString::from(format!("sort-opt-{option:?}")),
                    crate::i18n::sort_label(option).into(),
                    option == sort,
                    move |cx| {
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
                    },
                    cx,
                )
            }))
            .into_any_element()
    };

    let group_pills = |items: &[Grouping]| -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .children(items.iter().copied().map(|option| {
                let model = model.clone();
                toggle_pill(
                    SharedString::from(format!("group-opt-{option:?}")),
                    option.label().into(),
                    option == group,
                    move |cx| {
                        model.update(cx, |m, cx| m.update(|f| f.group = option, cx));
                    },
                    cx,
                )
            }))
            .into_any_element()
    };

    let more_body = more_expanded.then(|| {
        v_flex()
            .debug_selector(|| "library-sort-more-body".into())
            .w_full()
            .gap_2p5()
            .p_2p5()
            .rounded(rems(0.65))
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(
                v_flex()
                    .gap_1p5()
                    .child(control_label(t("library.sort.more_sorts"), cx))
                    .child(sort_pills(&SECONDARY_SORTS)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(control_label(t("library.sort.more_groups"), cx))
                    .child(group_pills(&SECONDARY_GROUPS)),
            )
    });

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

    v_flex()
        .id("library-sort-panel")
        .debug_selector(|| "library-sort-panel".into())
        .w_full()
        .gap_2p5()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .min_w_0()
                        .truncate()
                        .child(t("library.sort.title_popover")),
                )
                .child(direction),
        )
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(control_label(t("library.sort.section.sort_by"), cx))
                .child(sort_pills(&PRIMARY_SORTS))
                .children(score_provider_bar),
        )
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(control_label(t("library.toolbar.group_by"), cx))
                .child(group_pills(&PRIMARY_GROUPS)),
        )
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .id("sort-more-toggle")
                        .debug_selector(|| "library-sort-more-toggle".into())
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_2p5()
                        .py_1p5()
                        .rounded(rems(0.65))
                        .border_1()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .when(secondary_active, |el| {
                            el.bg(primary.opacity(0.12))
                                .border_color(primary.opacity(0.45))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!secondary_active, |el| {
                            el.bg(secondary.opacity(0.32))
                                .border_color(border)
                                .text_color(muted)
                                .font_medium()
                                .hover(move |s| s.bg(hover).text_color(fg))
                        })
                        .child(
                            div()
                                .text_xs()
                                .min_w_0()
                                .truncate()
                                .child(t("library.sort.more_options")),
                        )
                        .child(
                            Icon::new(if more_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .flex_shrink_0(),
                        )
                        .on_click(move |_, _, cx| on_toggle_more(cx)),
                )
                .children(more_body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_and_secondary_partition_all_sorts_and_groups() {
        let mut sorts: Vec<LibrarySort> =
            PRIMARY_SORTS.into_iter().chain(SECONDARY_SORTS).collect();
        assert_eq!(sorts.len(), LibrarySort::ALL.len());
        for s in LibrarySort::ALL {
            assert!(sorts.contains(&s), "missing sort {s:?}");
            assert!(
                !(PRIMARY_SORTS.contains(&s) && SECONDARY_SORTS.contains(&s)),
                "duplicate sort {s:?}"
            );
        }
        sorts.clear();

        let groups: Vec<Grouping> = PRIMARY_GROUPS.into_iter().chain(SECONDARY_GROUPS).collect();
        assert_eq!(groups.len(), Grouping::ALL.len());
        for g in Grouping::ALL {
            assert!(groups.contains(&g), "missing grouping {g:?}");
            assert!(
                !(PRIMARY_GROUPS.contains(&g) && SECONDARY_GROUPS.contains(&g)),
                "duplicate grouping {g:?}"
            );
        }
        assert!(!has_secondary_active(LibrarySort::Title, Grouping::None));
        assert!(has_secondary_active(LibrarySort::Rating, Grouping::None));
        assert!(has_secondary_active(
            LibrarySort::Title,
            Grouping::Developer
        ));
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
            LibrarySort::TimesPlayed,
            LibrarySort::Rating,
            LibrarySort::RecentActivity,
        ] {
            assert!(!sort_is_ascending(desc_natural, false));
            assert!(sort_is_ascending(desc_natural, true));
            assert!(descending_for_direction(desc_natural, true));
            assert!(!descending_for_direction(desc_natural, false));
        }
        for sort in LibrarySort::ALL {
            for want_asc in [true, false] {
                let flag = descending_for_direction(sort, want_asc);
                assert_eq!(sort_is_ascending(sort, flag), want_asc, "{sort:?}");
            }
        }
    }
}
