//! Sort & Group controls embedded inside the unified Filters & Sort popover.
//!
//! Matching three-column grids with direction and score provider controls.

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

macro_rules! sort_list { ($($v:ident),+ $(,)?) => { [$(LibrarySort::$v),+] }; }
macro_rules! group_list { ($($v:ident),+ $(,)?) => { [$(Grouping::$v),+] }; }

pub(crate) const ALL_SORTS: [LibrarySort; 11] = sort_list!(
    LastPlayed,
    Title,
    Playtime,
    DateAdded,
    Score,
    InstallSize,
    RecentActivity,
    TimesPlayed,
    Rating,
    ReleaseDate,
    InstalledFirst,
);
pub(crate) const ALL_GROUPS: [Grouping; 14] = group_list!(
    None, Status, Genre, Store, System, Category, Mode, Platform, Developer, Publisher, Year,
    Playtime, Size, Prefix,
);
const PANEL_SORTS: [LibrarySort; 9] = sort_list!(
    LastPlayed,
    Title,
    Playtime,
    Score,
    InstallSize,
    DateAdded,
    Rating,
    ReleaseDate,
    InstalledFirst,
);
const PANEL_GROUPS: [Grouping; 10] = group_list!(
    None, Status, Store, System, Category, Developer, Year, Playtime, Size, Prefix,
);

fn sort_style(sort: LibrarySort, cx: &App) -> (IconName, Hsla) {
    let t = cx.theme();
    macro_rules! sm { ($($v:ident => ($ic:ident, $c:ident)),+ $(,)?) => { match sort { $(LibrarySort::$v => (IconName::$ic, t.$c)),+ } }; }
    sm!(
        LastPlayed => (Clock, info), Title => (List, muted_foreground), Playtime => (Timer, chart_5),
        DateAdded => (CalendarClock, info), Score => (Trophy, success), InstallSize => (HardDrive, warning),
        RecentActivity => (Flame, muted_foreground), TimesPlayed => (Play, muted_foreground),
        Rating => (Star, warning), ReleaseDate => (CalendarDays, muted_foreground), InstalledFirst => (Download, success),
    )
}

fn group_style(group: Grouping, cx: &App) -> (IconName, Hsla) {
    let t = cx.theme();
    macro_rules! gm { ($($v:ident => ($ic:ident, $c:ident)),+ $(,)?) => { match group { $(Grouping::$v => (IconName::$ic, t.$c)),+ } }; }
    gm!(
        None => (Ban, muted_foreground), Status => (Flag, success), Genre => (Tag, muted_foreground),
        Store => (Store, info), System => (Joystick, info), Category => (FolderOpen, chart_5),
        Mode => (Gamepad2, muted_foreground), Platform => (Monitor, muted_foreground), Developer => (Building2, warning),
        Publisher => (Bookmark, muted_foreground), Year => (CalendarDays, info), Playtime => (Timer, chart_5),
        Size => (HardDrive, warning), Prefix => (Wine, primary),
    )
}

fn direction_readout(sort: LibrarySort, ascending: bool) -> SharedString {
    use LibrarySort as S;
    if sort == S::Title {
        return (if ascending { "A → Z" } else { "Z → A" }).into();
    }
    macro_rules! dmap { ($($($v:ident)|+ => ($asc:literal, $desc:literal)),+ $(,)?) => { t(match sort { $( $(S::$v)|+ => if ascending { $asc } else { $desc }, )+ S::Title => "" }) }; }
    dmap!(
        LastPlayed | RecentActivity => ("library.sort.dir.oldest_first", "library.sort.dir.recent_first"),
        Playtime | TimesPlayed => ("library.sort.dir.least_first", "library.sort.dir.most_first"),
        Score | Rating => ("library.sort.dir.lowest_first", "library.sort.dir.highest_first"),
        InstallSize => ("library.sort.dir.smallest_first", "library.sort.dir.largest_first"),
        DateAdded | ReleaseDate => ("library.sort.dir.oldest_first", "library.sort.dir.newest_first"),
        InstalledFirst => ("library.sort.installed_first", "library.sort.dir.not_installed_first"),
    )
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
    let flip_tip = format!(
        "{} · {}",
        direction_readout(sort, is_ascending),
        t("library.sort.dir.reverse")
    );
    let dir_toggle = h_flex()
        .id("sort-dir-toggle")
        .debug_selector(|| "sort-dir-toggle".into())
        .flex_none()
        .size(rems(1.65))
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

    let sort_grid = div()
        .grid()
        .grid_cols(3)
        .w_full()
        .gap_1p5()
        .children(PANEL_SORTS.into_iter().map(|option| {
            let m = model.clone();
            let (icon, tint) = sort_style(option, cx);
            primary_toggle_pill(
                format!("sort-opt-{option:?}"),
                icon,
                tint,
                match option {
                    LibrarySort::LastPlayed => t("library.sort.last_short"),
                    _ => crate::i18n::sort_label(option).into(),
                },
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
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(control_label(t("library.sort.section.sort_by"), cx))
                .child(dir_toggle)
                .into_any_element(),
            sort_grid,
        ]
        .into_iter()
        .chain(score_provider_bar),
        cx,
    );

    let group_grid = div()
        .grid()
        .grid_cols(3)
        .w_full()
        .gap_1p5()
        .children(PANEL_GROUPS.into_iter().map(|option| {
            let m = model.clone();
            let (icon, tint) = group_style(option, cx);
            primary_toggle_pill(
                format!("group-opt-{option:?}"),
                icon,
                tint,
                match option {
                    Grouping::None => t("library.sort.group_off"),
                    Grouping::Status => t("library.sort.group_status_short"),
                    _ => option.label().into(),
                },
                option == group,
                move |cx| {
                    m.update(cx, |m, cx| m.update(|f| f.group = option, cx));
                },
                cx,
            )
        }))
        .into_any_element();

    let group_card = surface_card(
        [control_label(t("library.toolbar.group_by"), cx), group_grid],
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
mod tests;
