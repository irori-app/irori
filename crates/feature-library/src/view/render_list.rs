//! Virtual-list item dispatch, group headings, list view rows, and selection
//! pick marks.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, rems,
};
use irori_core::StatusKind;
use irori_core::settings::{CoverShape, LibraryLayout, ListRowSize};
use irori_ui::components::{GameCover, SectionTitle, StoreLogo, cover_art_for, physical_width};
use irori_ui::i18n::t;
use irori_ui::motion::gliding_progress;
use irori_ui::theme::UiColors;
use irori_ui::{models, play_status};

use super::menus::game_menu;
use super::{Item, LibraryView, status_text};
use crate::commands::{self, GameCommand};
use crate::filter::{self, GroupKind};
use crate::grid;

/// Debounce before warming disk thumbnails for rows just outside the viewport.
const OVERSCAN_PREFETCH_DELAY: Duration = Duration::from_millis(120);
/// Rows below and above the settled viewport to warm at `ArtPriority::Prefetch`.
const OVERSCAN_ROWS_BELOW: usize = 2;
const OVERSCAN_ROWS_ABOVE: usize = 1;
/// Hard cap on covers warmed per settled viewport so ultra-wide grids stay polite.
const OVERSCAN_MAX_COVERS: usize = 16;

/// Debounced overscan prefetch state owned by [`LibraryView`].
#[derive(Default)]
pub(super) struct OverscanPrefetch {
    last_key: Option<(usize, usize, LibraryLayout, Range<usize>)>,
    task: Option<gpui_kit::Task<()>>,
}

impl LibraryView {
    pub(super) fn render_items(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.schedule_overscan_prefetch(range.clone(), window, cx);
        let items = self.frame.items.clone();
        range
            .filter_map(|ix| items.get(ix).copied())
            .map(|item| match item {
                Item::Top => self.render_top(window, cx),
                Item::Heading => div()
                    .h(rems(grid::HEADING_REM))
                    .px(rems(grid::EDGE_REM))
                    .flex()
                    .items_end()
                    .pb_2()
                    .child(SectionTitle::new(self.frame.heading.clone()))
                    .into_any_element(),
                Item::GroupHeading(ix) => self.render_group_heading(ix, cx),
                // The toolbar is drawn over this room (`render_list_toolbar`).
                Item::Toolbar => div().into_any_element(),
                Item::ListHeader => self.render_list_header(cx),
                Item::GridRow { start, end } => self.render_grid_row(start..end, window, cx),
                Item::ListRow(ix) => self.render_list_row(ix, window, cx),
                Item::FocusListRow(ix) => self.render_focus_list_row(ix, window, cx),
            })
            .collect()
    }

    fn schedule_overscan_prefetch(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if range.is_empty() || self.frame.items.is_empty() {
            return;
        }
        let key = (
            self.frame.games.len(),
            self.frame.items.len(),
            self.layout,
            range.clone(),
        );
        if self.prefetch.last_key.as_ref() == Some(&key) {
            return;
        }
        self.prefetch.last_key = Some(key);
        self.prefetch.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(OVERSCAN_PREFETCH_DELAY)
                .await;
            this.update_in(cx, |this, window, cx| {
                this.prefetch_overscan_rows(range, window, cx);
            })
            .ok();
        }));
    }

    fn prefetch_overscan_rows(&self, range: Range<usize>, window: &Window, cx: &mut Context<Self>) {
        let len = self.frame.items.len();
        if len == 0 {
            return;
        }
        let below = range.end..range.end.saturating_add(OVERSCAN_ROWS_BELOW).min(len);
        let above = range.start.saturating_sub(OVERSCAN_ROWS_ABOVE)..range.start.min(len);
        let shape = match self.layout {
            LibraryLayout::Grid => self.cover_shape,
            _ => CoverShape::Portrait,
        };
        let tile_rem = self.frame.metrics.tile_rem;
        let grid_w = physical_width(Rems(tile_rem), window);
        let grid_h = physical_width(Rems(tile_rem * shape.ratio()), window);
        let list_w = physical_width(
            Rems(grid::list_thumb_rem_at(self.list_row_size, self.density)),
            window,
        );
        let mut budget = OVERSCAN_MAX_COVERS;
        for row_ix in below.chain(above) {
            if budget == 0 {
                break;
            }
            let Some(item) = self.frame.items.get(row_ix).copied() else {
                continue;
            };
            match item {
                Item::GridRow { start, end } => {
                    let end = end.min(self.frame.games.len());
                    for game in self.frame.games.get(start.min(end)..end).unwrap_or(&[]) {
                        if budget == 0 {
                            break;
                        }
                        if let Some(url) = cover_art_for(game, shape) {
                            irori_ui::art::prefetch_cover(url, grid_w, grid_h, false, cx);
                            budget -= 1;
                        }
                    }
                }
                Item::ListRow(ix) | Item::FocusListRow(ix) => {
                    if let Some(url) = self.frame.games.get(ix).and_then(|g| g.cover_art()) {
                        irori_ui::art::prefetch_thumb(url, list_w, false, cx);
                        budget -= 1;
                    }
                }
                _ => {}
            }
        }
    }

    /// A section's heading: its play status's colour or its game mode's
    /// icon, its name and its game count.
    fn render_group_heading(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.frame.groups.get(ix) else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let icon_mark = |icon, color| Icon::new(icon).small().text_color(color).into_any_element();
        let (mark, name): (AnyElement, SharedString) = match group.kind.clone() {
            GroupKind::Status(status) => (
                div()
                    .flex_none()
                    .size_2()
                    .rounded_full()
                    .bg(play_status::color(status, cx))
                    .into_any_element(),
                play_status::label(status),
            ),
            GroupKind::Category(Some((category, name))) => {
                let user = &models(cx).library.read(cx).user;
                let look = user.category_look(&category);
                let colour =
                    irori_ui::categories::colour(look.colour.as_deref(), cx).unwrap_or(c.muted);
                (
                    icon_mark(
                        irori_ui::categories::icon_for(&category, look.icon.as_deref()),
                        colour,
                    ),
                    SharedString::from(name.to_string()),
                )
            }
            other => {
                let (icon, label): (IconName, SharedString) = match other {
                    GroupKind::Mode(mode) => (
                        mode.map_or_else(
                            irori_ui::game_mode::unknown_icon,
                            irori_ui::game_mode::icon,
                        ),
                        mode.map_or_else(
                            irori_ui::game_mode::unknown_label,
                            irori_ui::game_mode::label,
                        ),
                    ),
                    GroupKind::Genre(genre) => (
                        IconName::Tag,
                        genre.map_or_else(|| t("library.group.no_genre"), |g| g.to_string().into()),
                    ),
                    GroupKind::Store(runner) => (IconName::Store, runner.store_name().into()),
                    GroupKind::Platform(p) => (IconName::Monitor, filter::platform_label(p).into()),
                    GroupKind::Company(company, name) => {
                        let (icon, unknown) = match company {
                            filter::Company::Developer => {
                                (IconName::Building2, "library.group.no_developer")
                            }
                            filter::Company::Publisher => {
                                (IconName::Megaphone, "library.group.no_publisher")
                            }
                        };
                        (
                            icon,
                            name.map_or_else(|| t(unknown), |n| n.to_string().into()),
                        )
                    }
                    GroupKind::Year(year) => (
                        IconName::CalendarDays,
                        year.map_or_else(|| t("library.group.no_year"), |y| y.to_string().into()),
                    ),
                    GroupKind::Playtime(band) => (IconName::Clock, band.label().into()),
                    GroupKind::Size(band) => (IconName::HardDrive, band.label().into()),
                    GroupKind::Prefix(key, name) => (
                        IconName::Wine,
                        if key == irori_services_prefixes::grouping::OWN_PREFIX_KEY {
                            t("library.group.prefix.own")
                        } else if key == irori_services_prefixes::grouping::NO_PREFIX_KEY {
                            t("library.group.prefix.none")
                        } else {
                            name.map_or_else(|| key.into(), |n| n.to_string().into())
                        },
                    ),
                    GroupKind::Category(None) => (IconName::Tag, t("library.filter.uncategorized")),
                    GroupKind::Status(_) | GroupKind::Category(Some(_)) => unreachable!(),
                };
                (icon_mark(icon, c.muted), label)
            }
        };
        h_flex()
            .h(rems(grid::HEADING_REM))
            .px(rems(grid::EDGE_REM))
            .pb_2()
            .items_end()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(mark)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded_md()
                            .bg(c.secondary)
                            .text_xs()
                            .text_color(c.muted)
                            .child(group.range.len().to_string()),
                    ),
            )
            .into_any_element()
    }

    fn render_list_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let muted = self.frame.muted_ink.unwrap_or(c.muted);
        let active_fg = super::look::active_accent(cx);
        let shown = self.frame.list_columns;
        let thumb_rem = grid::list_thumb_rem_at(self.list_row_size, self.density);
        let (current_sort, current_desc) = {
            let f = self.filters.read(cx).filter();
            (f.sort, f.descending)
        };
        let is_asc = super::sort::sort_is_ascending(current_sort, current_desc);
        let filters = self.filters.clone();

        let sort_col = |id: &'static str,
                        w: Option<f32>,
                        key: &str,
                        target: irori_services::LibrarySort,
                        right: bool,
                        pad_left: bool| {
            let selected = current_sort == target;
            let filters = filters.clone();
            let arrow = selected.then(|| {
                Icon::new(if is_asc {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .flex_shrink_0()
            });
            h_flex()
                .id(id)
                .items_center()
                .gap_1()
                .cursor_pointer()
                .when_some(w, |el, width| el.w(rems(width)).flex_shrink_0())
                .when(w.is_none(), |el| el.flex_1().min_w_0())
                .when(right, |el| el.justify_end())
                .when(pad_left, |el| el.pl_2())
                .when(selected, |el| el.text_color(active_fg))
                .when(!selected, |el| el.hover(move |s| s.text_color(c.fg)))
                .child(div().min_w_0().truncate().child(t(key)))
                .children(arrow)
                .on_click(move |_, _, cx| {
                    filters.update(cx, |m, cx| {
                        m.update(
                            |f| {
                                if f.sort == target {
                                    f.descending = !f.descending;
                                } else {
                                    f.sort = target;
                                    f.descending = false;
                                }
                            },
                            cx,
                        );
                    });
                })
                .into_any_element()
        };

        use irori_services::LibrarySort;
        type HeaderCol = (
            usize,
            &'static str,
            Option<(&'static str, LibrarySort)>,
            bool,
            bool,
        );
        const COLS: &[HeaderCol] = &[
            (grid::COL_STORE, "library.list.store", None, false, false),
            (
                grid::COL_SIZE,
                "library.list.size",
                Some(("list-sort-size", LibrarySort::InstallSize)),
                true,
                false,
            ),
            (
                grid::COL_PLAYTIME,
                "library.list.playtime",
                Some(("list-sort-playtime", LibrarySort::Playtime)),
                true,
                false,
            ),
            (
                grid::COL_LAST_PLAYED,
                "library.list.last_played",
                Some(("list-sort-last-played", LibrarySort::LastPlayed)),
                false,
                true,
            ),
            (grid::COL_STATUS, "library.list.status", None, false, false),
            (grid::COL_COMPAT, "library.list.compat", None, false, false),
            (
                grid::COL_SCORE,
                "library.list.score",
                Some(("list-sort-score", LibrarySort::Score)),
                true,
                false,
            ),
        ];

        h_flex()
            .debug_selector(|| "library-list-header".into())
            .w_full()
            .h(rems(2.25))
            .px(rems(grid::EDGE_REM))
            .gap_4()
            .text_xs()
            .font_semibold()
            .text_color(muted)
            .border_b_1()
            .border_color(c.hairline)
            .child(div().w(rems(thumb_rem)).flex_shrink_0())
            .child(sort_col(
                "list-sort-title",
                None,
                "library.list.title",
                LibrarySort::Title,
                false,
                false,
            ))
            .children(COLS.iter().filter(|&&(col, ..)| shown[col]).map(
                |&(col, key, sort, right, pad_left)| {
                    let w = grid::LIST_COLUMNS[col];
                    match sort {
                        Some((id, target)) => sort_col(id, Some(w), key, target, right, pad_left),
                        None => div()
                            .w(rems(w))
                            .flex_shrink_0()
                            .truncate()
                            .when(right, |el| el.text_right())
                            .child(t(key))
                            .into_any_element(),
                    }
                },
            ))
            .child(
                div()
                    .w(rems(grid::LIST_COLUMNS[grid::COL_ACTIONS]))
                    .flex_shrink_0(),
            )
            .into_any_element()
    }

    fn render_list_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(game) = self.frame.games.get(ix).cloned() else {
            return div().into_any_element();
        };
        let id = game.id();
        let key = id.key();
        let state = self.state_for(&game, false, cx);
        let status = models(cx).statuses.read(cx).get(&id).cloned();
        let (minutes, last) = {
            let lib = models(cx).library.read(cx);
            (
                lib.playtime_minutes(&id),
                lib.last_played(&id).map(str::to_string),
            )
        };
        let selecting = self.selection.is_active();
        let picked = self.selection.contains(&id);
        let selected = self.focused.as_ref() == Some(&id);
        let keyboard = selected
            && self.grid_focus.contains_focused(window, cx)
            && !self
                .nav_focus
                .band(super::gamepad_nav::Band::TopRow)
                .contains_focused(window, cx);
        let active =
            keyboard || self.hovered.as_ref() == Some(&id) || self.menu_open.as_ref() == Some(&id);
        let queue_place = models(cx).downloads.read(cx).queue.queue_place(&id);
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let (mono, active_bg, ring, hover_bg) = (
            theme.mono_font_family.clone(),
            theme.list_active,
            theme.ring,
            irori_ui::surface::hover_wash(cx),
        );
        let muted = self.frame.muted_ink.unwrap_or(c.muted);
        let dot_idle = c.muted.opacity(0.4);
        let now = crate::format::now();
        let dash = || "—".to_string();

        let status_cell: AnyElement = match status.as_ref() {
            Some(s)
                if s.kind.is_busy()
                    && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued) =>
            {
                let pct = s.progress.and_then(|p| p.percent);
                v_flex()
                    .gap_1()
                    .child(div().text_xs().truncate().child(status_text(s)))
                    .child(gliding_progress(
                        ElementId::Name(format!("row-progress:{key}").into()),
                        pct,
                    ))
                    .into_any_element()
            }
            Some(s) if s.kind == StatusKind::Playing => Tag::success()
                .xsmall()
                .child(t("library.status.playing"))
                .into_any_element(),
            Some(s) if s.kind == StatusKind::Queued => Tag::secondary()
                .xsmall()
                .child(crate::i18n::queued_label(queue_place))
                .into_any_element(),
            _ => {
                let (dot_color, key) = if state.unavailable {
                    (c.warning, "library.caption.files_missing")
                } else if state.installed {
                    if state.has_update && !state.sideload {
                        (c.warning, "library.caption.update_available")
                    } else {
                        (c.success, "library.caption.installed")
                    }
                } else {
                    (dot_idle, "library.caption.not_installed")
                };
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(div().flex_none().size(px(6.)).rounded_full().bg(dot_color))
                    .child(div().text_xs().text_color(muted).truncate().child(t(key)))
                    .into_any_element()
            }
        };

        let primary = commands::primary(&state).map(|command| {
            let id = id.clone();
            Button::new(ElementId::Name(format!("row-primary:{key}").into()))
                .xsmall()
                .rounded_full()
                .icon(command.icon(&state))
                .label(command.label(&state))
                .loading(state.launching)
                .when(command != GameCommand::Stop, |b| b.primary())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run_command(&id, command.clone(), window, cx)
                }))
        });

        let view = cx.entity().downgrade();
        let menu_game = game.clone();
        let hover_id = id.clone();
        let click_id = id.clone();
        let shown = self.frame.list_columns;
        let score_provider = self.filters.read(cx).filter().score_provider;
        if shown[grid::COL_COMPAT] {
            self.request_compat(&game, true, cx);
        }
        let compat_badge = shown[grid::COL_COMPAT]
            .then(|| self.compat.get(&id))
            .flatten();
        // An entry of several stores' copies names every store alongside the primary store glyph.
        let store_cell = shown[grid::COL_STORE].then(|| {
            let runners = irori_ui::copies::stores(&id, cx);
            let mark = runners
                .first()
                .and_then(StoreLogo::of_runner)
                .map(|logo| logo.icon().xsmall());
            let label = runners
                .iter()
                .map(|r| r.short_name())
                .collect::<Vec<_>>()
                .join(" · ");
            h_flex()
                .w(rems(grid::LIST_COLUMNS[grid::COL_STORE]))
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_xs()
                .text_color(muted)
                .children(mark)
                .child(div().min_w_0().truncate().child(label))
        });
        let cell = |w: f32, right: bool, tabular: bool, text: String| {
            let mono_font = mono.clone();
            div()
                .w(rems(w))
                .flex_shrink_0()
                .text_xs()
                .text_color(muted)
                .truncate()
                .when(right, |el| el.text_right())
                .when(tabular, |el| el.font_family(mono_font))
                .child(text)
        };
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        let row_size = self.list_row_size;
        let thumb_rem = grid::list_thumb_rem_at(row_size, self.density);
        let subtitle = (row_size != ListRowSize::Compact && !state.hidden)
            .then(|| {
                let mut parts: Vec<String> = game.genres.iter().take(2).cloned().collect();
                if let Some(year) = snapshot.release_date(&game).and_then(|d| d.get(..4))
                    && year.bytes().all(|b| b.is_ascii_digit())
                {
                    parts.push(year.to_string());
                }
                (!parts.is_empty()).then(|| parts.join(" · "))
            })
            .flatten();
        let row_inset = 0.5_f32;
        let inner_pad = (grid::EDGE_REM - row_inset).max(0.5);
        let row = h_flex().id(ElementId::Name(format!("row:{key}").into()));
        div()
            .w_full()
            .h(rems(self.frame.metrics.list_row_rem))
            .px(rems(row_inset))
            .py(px(1.))
            .border_b_1()
            .border_color(c.hairline)
            .child(
                crate::DraggedGame::attach(row, !selecting, &game, &self.images)
                    .size_full()
                    .px(rems(inner_pad))
                    .gap_4()
                    .rounded(rems(0.6))
                    .relative()
                    .hover(move |s| s.bg(hover_bg))
                    .when(selected, |el| {
                        el.bg(active_bg).child(
                            div()
                                .absolute()
                                .left_0()
                                .top_1()
                                .bottom_1()
                                .w(px(3.))
                                .rounded_full()
                                .bg(ring),
                        )
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.set_hovered(&hover_id, *hovered, cx)
                    }))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_game(&click_id, e.modifiers(), e.click_count(), window, cx)
                    }))
                    .when(picked, |el| el.bg(active_bg))
                    .when(selecting, |el| {
                        el.child(div().flex_shrink_0().child(pick_mark(picked, cx)))
                    })
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(thumb_rem))
                            .radius(cx.theme().radius * 0.65),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .map(|el| match row_size {
                                                ListRowSize::Compact => el.text_sm().font_medium(),
                                                ListRowSize::Medium => el.text_sm().font_semibold(),
                                                ListRowSize::Large => {
                                                    el.text_base().font_semibold()
                                                }
                                            })
                                            .truncate()
                                            .child(game.title.clone()),
                                    )
                                    .when(state.favourite, |el| {
                                        el.child(
                                            Icon::new(IconName::Star).xsmall().text_color(muted),
                                        )
                                    })
                                    .children(super::tile_overlays::list_ext_badges(&id, cx)),
                            )
                            .when(state.hidden, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(t("library.caption.hidden")),
                                )
                            })
                            .when_some(subtitle, |el, sub| {
                                el.child(div().text_xs().text_color(muted).truncate().child(sub))
                            }),
                    )
                    .when_some(store_cell, |el, store| el.child(store))
                    .when(shown[grid::COL_SIZE], |el| {
                        el.child(cell(
                            grid::LIST_COLUMNS[grid::COL_SIZE],
                            true,
                            true,
                            crate::format::install_size(&game).unwrap_or_else(dash),
                        ))
                    })
                    .when(shown[grid::COL_PLAYTIME], |el| {
                        el.child(cell(
                            grid::LIST_COLUMNS[grid::COL_PLAYTIME],
                            true,
                            true,
                            crate::format::playtime(minutes).unwrap_or_else(dash),
                        ))
                    })
                    .when(shown[grid::COL_LAST_PLAYED], |el| {
                        el.child(
                            cell(
                                grid::LIST_COLUMNS[grid::COL_LAST_PLAYED],
                                false,
                                false,
                                crate::format::last_played(last.as_deref(), now)
                                    .unwrap_or_else(dash),
                            )
                            .pl_2(),
                        )
                    })
                    .when(shown[grid::COL_STATUS], |el| {
                        el.child(
                            div()
                                .w(rems(grid::LIST_COLUMNS[grid::COL_STATUS]))
                                .flex_shrink_0()
                                .child(status_cell),
                        )
                    })
                    .when(shown[grid::COL_COMPAT], |el| {
                        el.child(
                            div()
                                .w(rems(grid::LIST_COLUMNS[grid::COL_COMPAT]))
                                .flex_shrink_0()
                                .child(crate::compat_badges::render_list_cell(compat_badge, cx)),
                        )
                    })
                    .when(shown[grid::COL_SCORE], |el| {
                        let score_val = score_provider.score_in(&snapshot, &game);
                        let score_text =
                            crate::format::format_score_in(&snapshot, &game, score_provider);
                        let score_cell: AnyElement = match (score_val, score_text) {
                            (Some(val), Some(label)) => {
                                let col = if val >= 75 {
                                    c.success
                                } else if val >= 50 {
                                    c.warning
                                } else {
                                    c.danger
                                };
                                h_flex()
                                    .w(rems(grid::LIST_COLUMNS[grid::COL_SCORE]))
                                    .flex_shrink_0()
                                    .justify_end()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(col.opacity(0.14))
                                            .border_1()
                                            .border_color(col.opacity(0.36))
                                            .text_xs()
                                            .font_semibold()
                                            .font_family(mono.clone())
                                            .text_color(col)
                                            .truncate()
                                            .child(label),
                                    )
                                    .into_any_element()
                            }
                            _ => cell(grid::LIST_COLUMNS[grid::COL_SCORE], true, true, dash())
                                .into_any_element(),
                        };
                        el.child(score_cell)
                    })
                    .child(
                        h_flex()
                            .w(rems(grid::LIST_COLUMNS[grid::COL_ACTIONS]))
                            .flex_shrink_0()
                            .justify_end()
                            .gap_1()
                            .when(active, |el| el.children(primary))
                            .child(
                                div()
                                    .opacity(if active { 1.0 } else { 0.4 })
                                    .child(self.more_button(&game, false, cx)),
                            ),
                    )
                    .context_menu(move |menu, window, cx| {
                        game_menu(menu, &view, &menu_game, false, window, cx)
                    }),
            )
            .into_any_element()
    }
}

/// The circle marking a game in selection mode: filled with a tick when
/// picked, empty otherwise. Sits at the top left of a cover, or leads a row.
pub(super) fn pick_mark(picked: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let mark = div()
        .size(rems(1.6))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2();
    if picked {
        mark.bg(c.primary)
            .border_color(c.bg.opacity(0.9))
            .text_color(cx.theme().primary_foreground)
            .child(Icon::new(IconName::Check).small())
    } else {
        mark.bg(c.bg.opacity(0.72))
            .border_color(gpui_kit::white().opacity(0.85))
    }
    .into_any_element()
}
