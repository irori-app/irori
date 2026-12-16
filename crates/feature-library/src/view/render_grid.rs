//! Grid, Focus, and top-row rendering: cover tiles, "Continue playing" cards,
//! and category chips.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::AnimationExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, ThemeStyled as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, linear_color_stop, linear_gradient, point, px, rems,
};
use irori_core::GameInfo;
use irori_core::StatusKind;
use irori_core::settings::{CoverCaption, CoverFit, CoverHover, CoverShape, LibraryLayout};
use irori_ui::components::{GameCover, MAX_BADGES, StoreBadge, badge_row};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::{HOVER_SPRING, gliding_progress};
use irori_ui::style::reduce_motion;

use super::menus::game_menu;
use super::render_list::pick_mark;
use super::tile_overlays::{COVER_TAGS, cover_store_mark, tag_chips_overlay, tag_chips_row};
use super::{FAVOURITE_REM, Item, LibraryView, caption, item_rem, store_badges_shown};
use crate::commands;
use crate::filter::GroupKind;
use crate::grid;
use crate::top::TopKind;

/// How far a hovered or focused cover rises, in pixels. Rows leave
/// `grid::ROW_INSET_REM` above them, so this plus the focus ring must fit.
const TILE_LIFT_PX: f32 = 3.0;

/// How a tile draws its cover: its width, its shape, and with art drawn
/// whole, the picture's own size in rem inside its cell.
#[derive(Debug, Clone, Copy)]
struct TileLook {
    width: Rems,
    cover: CoverShape,
    whole: Option<(f32, f32)>,
}

impl LibraryView {
    pub(super) fn render_grid_row(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metrics = self.frame.metrics;
        let end = range.end.min(self.frame.games.len());
        let games: Vec<_> = self.frame.games[range.start.min(end)..end].to_vec();
        // Focus keeps its column of boxes; the grid takes the chosen shape,
        // and only boxes can be drawn whole in their cells.
        let cover = match self.layout {
            LibraryLayout::Grid => self.cover_shape,
            _ => CoverShape::Portrait,
        };
        let shapes = (cover == CoverShape::Portrait)
            .then(|| self.whole_shapes(&games, metrics.tile_rem, cx))
            .flatten();
        h_flex()
            .items_start()
            .h(rems(metrics.row_rem))
            .pt(rems(grid::ROW_INSET_REM))
            .px(rems(grid::EDGE_REM))
            .gap(rems(metrics.gap_rem))
            .children(games.iter().enumerate().map(|(ix, g)| {
                let shape = shapes.as_ref().and_then(|s| s.get(ix).copied());
                let look = TileLook {
                    width: rems(metrics.tile_rem),
                    cover,
                    whole: shape,
                };
                self.render_tile(g, look, false, window, cx)
            }))
            .into_any_element()
    }

    /// With covers drawn whole, each one's size in rem inside its cell
    /// ([`grid::whole_sizes`]) for one row of `games`; `None` while they are
    /// cropped to 2:3.
    fn whole_shapes(
        &self,
        games: &[Arc<GameInfo>],
        tile_rem: f32,
        cx: &mut Context<Self>,
    ) -> Option<Vec<(f32, f32)>> {
        if self.ui_prefs.cover_fit != CoverFit::Whole {
            return None;
        }
        let aspects: Vec<Option<f32>> = games
            .iter()
            .map(|g| g.cover_art().and_then(|url| irori_ui::art::aspect(url, cx)))
            .collect();
        Some(grid::whole_sizes(&aspects, tile_rem))
    }

    /// A cover tile with live status, markers, and Play/Install plus "…" on
    /// hover or keyboard focus.
    fn render_tile(
        &mut self,
        game: &Arc<GameInfo>,
        look: TileLook,
        in_recent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let TileLook {
            width,
            cover: cover_shape,
            whole: shape,
        } = look;
        let id = game.id();
        let key = id.key();
        let state = self.state_for(game, in_recent, cx);
        let status = models(cx).statuses.read(cx).get(&id).cloned();
        let (show_badges, badges_always, cover_categories) = {
            let ui = &models(cx).settings.read(cx).app.ui;
            (
                store_badges_shown(ui, self.frame.one_store),
                ui.store_badges_always,
                ui.cover_categories,
            )
        };
        let focus_view = self.layout == LibraryLayout::Focus;
        let (corners, caption_kind, hover, favourite_star) = (
            self.ui_prefs.cover_corners,
            if focus_view {
                self.ui_prefs.focus_cover_caption()
            } else {
                self.ui_prefs.cover_caption
            },
            self.ui_prefs.cover_hover,
            self.ui_prefs.cover_favourite,
        );
        let reduced = reduce_motion(cx);
        let lifts = hover == CoverHover::Lift && !reduced;
        // Primary Steam store tags (falling back to genres) shown on covers.
        let cover_tags: Option<Vec<String>> = (cover_categories && !focus_view)
            .then(|| {
                let lib = models(cx).library.read(cx);
                let store_tags = lib.snapshot.store_tags(game);
                if !store_tags.is_empty() {
                    store_tags
                        .iter()
                        .take(COVER_TAGS)
                        .map(|t| t.to_string())
                        .collect::<Vec<_>>()
                } else {
                    game.genres
                        .iter()
                        .take(COVER_TAGS)
                        .cloned()
                        .collect::<Vec<_>>()
                }
            })
            .filter(|t| !t.is_empty());
        let playtime_minutes = models(cx).library.read(cx).playtime_minutes(&id);
        let keyboard = self.focused.as_ref() == Some(&id)
            && self.grid_focus.contains_focused(window, cx)
            && !self
                .nav_focus
                .band(super::gamepad_nav::Band::TopRow)
                .contains_focused(window, cx);
        let active =
            keyboard || self.hovered.as_ref() == Some(&id) || self.menu_open.as_ref() == Some(&id);
        // The clicked/selected game keeps its ring so it clearly anchors the
        // details drawer, Focus pane, or selected-game blurred background.
        let selected = !in_recent && self.focused.as_ref() == Some(&id);
        let panel_selected = selected && self.panel_kind().is_some();
        let queue_place = models(cx).downloads.read(cx).queue.queue_place(&id);
        let busy = status.as_ref().filter(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        });
        let theme = cx.theme();
        let bg = theme.background;
        let scrim = bg.opacity(0.88);
        let muted = self.frame.muted_ink.unwrap_or(theme.muted_foreground);
        let radius = irori_ui::components::cover_radius(corners, cx);

        let selecting = self.selection.is_active();
        let picked = self.selection.contains(&id);
        let draw_badges = show_badges && (active || badges_always) && !selecting;

        // Multi-store copy count only shows in `All` when store badges are shown,
        // keeping collections and clean poster walls free of copy counters.
        let copies = models(cx).library.read(cx).snapshot.copies_of(&id).len();
        let show_copies_badge =
            copies > 1 && draw_badges && self.active_tab == Some(crate::views::TabKey::All);
        let markers = h_flex()
            .absolute()
            .top_2()
            .right_2()
            .gap_1()
            .when(show_copies_badge, |el| {
                el.child(
                    h_flex()
                        .gap_0p5()
                        .px_1()
                        .py_0p5()
                        .rounded_full()
                        .bg(scrim)
                        .text_xs()
                        .child(Icon::new(IconName::Layers).xsmall())
                        .child(copies.to_string()),
                )
            })
            .when(
                state.has_update && state.installed && !state.sideload,
                |el| {
                    el.child(
                        div()
                            .p_1()
                            .rounded_full()
                            .bg(scrim)
                            .child(Icon::new(IconName::CircleArrowDown).xsmall()),
                    )
                },
            )
            .when(state.favourite && favourite_star, |el| {
                el.child(
                    div()
                        .p_1()
                        .rounded_full()
                        .bg(scrim)
                        .child(Icon::new(IconName::Star).xsmall()),
                )
            });

        let busy_more = (active && busy.is_some()).then(|| self.more_button(game, in_recent, cx));
        let status_overlay = status.as_ref().and_then(|s| match s.kind {
            StatusKind::Playing => Some(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .child(Tag::success().xsmall().child(t("library.status.playing")))
                    .into_any_element(),
            ),
            StatusKind::Queued => Some(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .child(
                        Tag::secondary()
                            .xsmall()
                            .child(crate::i18n::queued_label(queue_place)),
                    )
                    .into_any_element(),
            ),
            kind if kind.is_busy() => {
                let pct = s.progress.and_then(|p| p.percent);
                Some(
                    v_flex()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .p_2()
                        .gap_1()
                        .bg(scrim)
                        .child(
                            h_flex()
                                .gap_2()
                                .text_xs()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(crate::i18n::status_label(kind)),
                                )
                                .children(pct.map(|p| {
                                    t_args(
                                        "library.status.percent",
                                        &[("percent", &format!("{p:.0}"))],
                                    )
                                }))
                                .children(busy_more),
                        )
                        .child(gliding_progress(
                            ElementId::Name(format!("progress:{key}").into()),
                            pct,
                        ))
                        .into_any_element(),
                )
            }
            _ => None,
        });

        let actions_scrim = linear_gradient(
            180.,
            linear_color_stop(bg.opacity(0.), 0.),
            linear_color_stop(bg.opacity(0.92), 1.),
        );
        let compat_enabled = self.ui_prefs.cover_compat_badges && !focus_view;
        if compat_enabled {
            self.request_compat(game, true, cx);
        }
        let compat_badge = (compat_enabled && !active && !selecting && status_overlay.is_none())
            .then(|| self.compat.get(&id))
            .flatten();
        // The caption names the value the library is sorted by, so the order
        // reads at a glance; sections by play status or playtime read as a
        // backlog, so there each cover says how long it has been played.
        // In `Under covers: Full`, playtime always shows below the title when
        // `On covers -> Playtime` is off; when `On covers -> Playtime` is on,
        // playtime sits on the cover and the Full line falls back to last played
        // instead of duplicating playtime twice.
        let mut card_meta = if caption_kind == CoverCaption::Full {
            let lib = models(cx).library.read(cx);
            let minutes = playtime_minutes;
            let (sort, score_provider) = {
                let f = self.filters.read(cx).filter();
                (f.sort, f.score_provider)
            };
            let added = (sort == irori_services::LibrarySort::DateAdded)
                .then(|| {
                    game.date_added
                        .as_deref()
                        .or_else(|| lib.user.first_seen.get(&key).map(String::as_str))
                })
                .flatten();
            let backlog_grouped =
                self.frame.groups.first().is_some_and(|g| {
                    matches!(g.kind, GroupKind::Status(_) | GroupKind::Playtime(_))
                });
            let last_played = lib.last_played(&id);
            let now = crate::format::now();
            let mut meta = crate::format::card_metadata_in(
                &lib.snapshot,
                crate::format::CardMetadataOptions {
                    sort,
                    score_provider,
                    backlog_grouped,
                    cover_playtime: !self.ui_prefs.cover_playtime,
                    tile_width_rem: width.0,
                },
                game,
                minutes,
                last_played,
                added,
                now,
            );
            let sorted_by_playtime = meta
                .sorted_by
                .as_ref()
                .is_some_and(|(icon, _)| *icon == IconName::Clock);
            if !self.ui_prefs.cover_playtime && meta.playtime.is_none() && !sorted_by_playtime {
                // Keep Full showing compact playtime below narrow covers too.
                meta.playtime = crate::format::playtime_cover(minutes, width.0);
            } else if self.ui_prefs.cover_playtime && meta.sorted_by.is_none() {
                // Playtime is on the cover pill; show last played under Full
                // so the second line stays useful without repeating playtime.
                meta.sorted_by = crate::format::last_played(last_played, now)
                    .map(|when| (IconName::CalendarClock, when));
            }
            meta
        } else {
            crate::format::CardMetadata::default()
        };
        if caption_kind == CoverCaption::Full
            && self.ui_prefs.cover_playtime
            && card_meta
                .sorted_by
                .as_ref()
                .is_some_and(|(icon, _)| *icon == IconName::Clock)
        {
            // Explicit Playtime sort or backlog grouping already puts playtime
            // in the Full caption line, so keep it there without duplicating.
            card_meta.playtime = None;
        }
        let playtime_in_caption = caption_kind == CoverCaption::Full
            && (card_meta.playtime.is_some()
                || card_meta
                    .sorted_by
                    .as_ref()
                    .is_some_and(|(icon, _)| *icon == IconName::Clock));
        // `On covers -> Playtime` draws a compact bottom-right pill on the cover
        // across all caption modes, skipping only when the Full caption already
        // displays playtime via Playtime sort or backlog grouping.
        let cover_playtime_text = (self.ui_prefs.cover_playtime
            && !playtime_in_caption
            && !active
            && !selecting
            && status_overlay.is_none())
        .then(|| crate::format::playtime_cover(playtime_minutes, width.0))
        .flatten();
        let show_hover_title =
            caption_kind == CoverCaption::Hover && active && !(focus_view && selected);
        // Focus covers are small, and the page beside them has the actions.
        // Wide banners span much more horizontal space than portrait or square
        // covers, so their hover buttons step up slightly to stay proportional.
        let banner = cover_shape == CoverShape::Banner;
        let actions = (active && busy.is_none() && !selecting && !focus_view).then(|| {
            let primary = commands::primary(&state).map(|command| {
                let label = command.label(&state);
                let command_icon = command.icon(&state);
                let id = id.clone();
                let primary_key = key.clone();
                let button = Button::new(ElementId::Name(format!("tile-primary:{key}").into()))
                    .debug_selector(move || format!("tile-primary:{primary_key}"))
                    .w_full()
                    .rounded_full()
                    .shadow_md()
                    .loading(state.launching)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.run_command(&id, command.clone(), window, cx)
                    }));
                let button = if banner {
                    let icon = if state.launching {
                        Spinner::new()
                            .with_size(Size::Size(window.rem_size() * 1.25))
                            .into_any_element()
                    } else {
                        Icon::new(command_icon).size_5().into_any_element()
                    };
                    button
                        .large()
                        .h(rems(2.5))
                        .px_5()
                        .accessibility_label(label.clone())
                        .child(icon)
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(label),
                        )
                } else {
                    button.px_4().icon(command_icon).label(label)
                };
                if matches!(state.status, Some(StatusKind::Playing)) {
                    button
                } else {
                    button.primary()
                }
            });
            let scrim_h = if banner {
                if show_hover_title { 6.75 } else { 5.5 }
            } else if show_hover_title {
                6.0
            } else {
                4.75
            };
            v_flex()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(rems(scrim_h))
                .rounded_b(radius)
                .bg(actions_scrim)
                .justify_end()
                .items_center()
                .gap_1p5()
                .when_else(banner, |el| el.p_3(), |el| el.p_2p5())
                .when(show_hover_title, |el| {
                    el.child(
                        div()
                            .w_full()
                            .max_w(rems(if banner { 16.5 } else { 13.25 }))
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(game.title.clone()),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .max_w(rems(if banner { 16.5 } else { 13.25 }))
                        .min_w_0()
                        .when_else(banner, |el| el.gap_2p5(), |el| el.gap_2())
                        .items_center()
                        .justify_center()
                        .children(primary.map(|b| {
                            div()
                                .flex_1()
                                .max_w(rems(if banner { 13.25 } else { 10.5 }))
                                .min_w_0()
                                .child(b)
                        }))
                        .child(self.cover_more_button(game, in_recent, banner, cx)),
                )
        });

        // Uninstalled games are dimmed until pointed at, so installed ones stand out.
        let dim = !state.installed && !active && status.is_none();
        let primary_color = cx.theme().primary;
        let bg_color = cx.theme().background;
        // Consistent theme accent keeps rapid cover hovering instant with zero
        // colour-swap flash and avoids generating *-ambient.jpg blur files on disk.
        let hover_glow = (active && lifts).then(|| BoxShadow {
            color: gpui_kit::black().opacity(0.48),
            offset: point(px(0.), px(10.)),
            blur_radius: px(24.),
            spread_radius: px(-4.),
            inset: false,
        });
        // When cover actions are absent (e.g. Focus covers or busy tiles), keep
        // the hover title at the bottom over a dark bottom-up fade so it never
        // collides with top badges or cover title logos.
        let hover_caption = (show_hover_title && actions.is_none()).then(|| {
            let fade = linear_gradient(
                180.,
                linear_color_stop(bg_color.opacity(0.0), 0.0),
                linear_color_stop(bg_color.opacity(0.9), 1.0),
            );
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .rounded_b(radius)
                .bg(fade)
                .pt_6()
                .pb_2()
                .px_2()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(game.title.clone()),
                )
        });
        let cover_edge = if cx.theme().mode.is_dark() {
            gpui_kit::white().opacity(0.09)
        } else {
            gpui_kit::black().opacity(0.07)
        };
        let picked_glow = picked.then(|| BoxShadow {
            color: primary_color.opacity(0.36),
            offset: point(px(0.), px(6.)),
            blur_radius: px(20.),
            spread_radius: px(-2.),
            inset: false,
        });
        let cover_dim = if selecting {
            if picked { 1.0 } else { 0.65 }
        } else if dim {
            0.45
        } else {
            1.0
        };
        let cover = div()
            .relative()
            .rounded(radius)
            .when_some(picked_glow.or(hover_glow), |el, glow| el.shadow(vec![glow]))
            .when(keyboard, |el| el.focus_ring_style(window, cx))
            .child(div().opacity(cover_dim).child({
                let cover = GameCover::new(game.clone())
                    .shape(cover_shape)
                    .radius(radius);
                match shape {
                    Some((w, h)) => cover.width(rems(w)).height(rems(h)),
                    None => cover.width(width),
                }
            }))
            .children(hover_caption)
            // Crisp 1px inner glass edge when resting; vivid primary ring when active or selected.
            .when_else(
                active || selected,
                |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(radius)
                            .border_2()
                            .border_color(primary_color.opacity(if panel_selected {
                                1.
                            } else if active {
                                0.9
                            } else {
                                0.72
                            })),
                    )
                },
                |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(radius)
                            .border_1()
                            .border_color(cover_edge),
                    )
                },
            )
            .when(draw_badges, |el| {
                // An entry of several stores' copies names every store,
                // the first few and a count of the rest.
                let row = badge_row(irori_ui::copies::badge_marks(game, cx), MAX_BADGES);
                let pill = |b: StoreBadge| div().rounded_md().bg(scrim).child(b);
                let badge_key = key.clone();
                el.child(
                    h_flex()
                        .debug_selector(move || format!("tile-badges:{badge_key}"))
                        .absolute()
                        .top_2()
                        .left_2()
                        .right_2()
                        .gap_1p5()
                        .items_center()
                        .flex_wrap()
                        .children(
                            row.shown
                                .into_iter()
                                .map(|mark| cover_store_mark(mark, scrim)),
                        )
                        .when(row.more > 0, |el| {
                            el.child(pill(StoreBadge::more(row.more)))
                        }),
                )
            })
            .child(markers)
            .when(actions.is_none() && status_overlay.is_none() && !selecting, |el| {
                // A cover Irori draws itself has the title at its foot, so tags go at the top.
                let has_art =
                    irori_ui::components::cover_art_for(game, cover_shape).is_some();
                let top_tags = (!has_art).then_some(cover_tags.as_ref()).flatten();
                let foot_tags = has_art.then_some(cover_tags.as_ref()).flatten();
                let has_foot_row = compat_badge.is_some() || cover_playtime_text.is_some();
                let stack_foot =
                    compat_badge.is_some() && cover_playtime_text.is_some() && width.0 < 14.0;
                let fg = cx.theme().foreground;
                let playtime_key = key.clone();
                let render_playtime_pill = |playtime: String| {
                    let debug_key = playtime_key.clone();
                    h_flex()
                        .debug_selector(move || format!("cover-playtime:{debug_key}"))
                        .max_w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .gap_1()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(scrim)
                        .text_xs()
                        .font_semibold()
                        .text_color(fg)
                        .child(Icon::new(IconName::Clock).xsmall().flex_none())
                        .child(div().min_w_0().truncate().child(playtime))
                };
                el.children(top_tags.map(|names| tag_chips_overlay(names, false, scrim, fg)))
                    .when(foot_tags.is_some() || has_foot_row, |el| {
                        el.child(
                            v_flex()
                                .absolute()
                                .bottom_2()
                                .left_2()
                                .right_2()
                                .gap_1()
                                .children(
                                    foot_tags.map(|names| tag_chips_row(names, scrim, fg)),
                                )
                                .when(has_foot_row && stack_foot, |el| {
                                    el.when_some(compat_badge, |el, badge| {
                                        el.child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .items_center()
                                                .child(
                                                    crate::compat_badges::render_cover_pill_sized(
                                                        badge,
                                                        scrim,
                                                        width.0 < 10.0,
                                                        cx,
                                                    ),
                                                ),
                                        )
                                    })
                                    .when_some(cover_playtime_text.clone(), |el, playtime| {
                                        el.child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .justify_end()
                                                .child(render_playtime_pill(playtime)),
                                        )
                                    })
                                })
                                .when(has_foot_row && !stack_foot, |el| {
                                    el.child(
                                        h_flex()
                                            .w_full()
                                            .min_w_0()
                                            .items_center()
                                            .gap_1()
                                            .when_some(compat_badge, |el, badge| {
                                                el.child(
                                                    div()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .child(
                                                            crate::compat_badges::render_cover_pill_sized(
                                                                badge,
                                                                scrim,
                                                                width.0 < 10.0,
                                                                cx,
                                                            ),
                                                        ),
                                                )
                                            })
                                            .when_some(cover_playtime_text, |el, playtime| {
                                                el.child(
                                                    div()
                                                        .ml_auto()
                                                        .max_w_full()
                                                        .min_w_0()
                                                        .flex_shrink_0()
                                                        .child(render_playtime_pill(playtime)),
                                                )
                                            }),
                                    )
                                }),
                        )
                    })
            })
            .when(actions.is_none(), |el| el.children(status_overlay))
            .children(actions)
            // Selection mode: a subtle tinted veil + crisp primary ring on picked
            // covers, and the floating pick badge pinned inside the top-left corner.
            .when(picked, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(radius)
                        .bg(primary_color.opacity(0.14))
                        .border_3()
                        .border_color(primary_color),
                )
            })
            .when(selecting, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_2p5()
                        .left_2p5()
                        .rounded_full()
                        .shadow_md()
                        .child(pick_mark(picked, cx)),
                )
            });

        let view = cx.entity().downgrade();
        let menu_game = game.clone();
        let hover_id = id.clone();
        let click_id = id.clone();
        let caption_text = caption(game, &state, status.as_ref());
        v_flex()
            .id(ElementId::Name(format!("tile:{key}").into()))
            .w(width)
            .gap_2()
            .when(focus_view, |el| {
                let title: SharedString = game.title.clone().into();
                el.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                })
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_hovered(&hover_id, *hovered, cx)
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.click_game(&click_id, e.modifiers(), e.click_count(), window, cx)
            }))
            // Pointed-at and focused covers rise a little off the grid,
            // unless the user keeps them in place.
            .child({
                let cover = cover.with_spring(
                    SharedString::from(format!("tile-lift:{key}")),
                    SpringAnimation::new(HOVER_SPRING).to(if active && lifts { 1.0 } else { 0.0 }),
                    |el, lift: f32| el.top(px(-TILE_LIFT_PX * lift)),
                );
                // A cover drawn whole stands on its cell's foot, so the
                // captions of a row stay on one line.
                match shape {
                    Some(_) => v_flex()
                        .w(width)
                        .h(rems(width.0 * grid::COVER_RATIO))
                        .justify_end()
                        .items_center()
                        .child(cover)
                        .into_any_element(),
                    None => cover.into_any_element(),
                }
            })
            .when(
                !matches!(caption_kind, CoverCaption::None | CoverCaption::Hover),
                |tile| {
                    tile.child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .when(dim, |el| el.text_color(muted))
                                    .child(game.title.clone()),
                            )
                            .when(
                                caption_kind == CoverCaption::Full
                                    && (!caption_text.is_empty()
                                        || card_meta.sorted_by.is_some()
                                        || card_meta.playtime.is_some()),
                                |el| {
                                    let has_playtime = card_meta.playtime.is_some();
                                    let has_caption = !caption_text.is_empty();
                                    el.child(
                                        h_flex()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .gap_1()
                                            .text_xs()
                                            .text_color(muted)
                                            .when_some(card_meta.sorted_by, |el, (icon, value)| {
                                                el.child(Icon::new(icon).xsmall().flex_none())
                                                    .child(div().min_w_0().truncate().child(value))
                                                    .when(has_playtime || has_caption, |el| {
                                                        el.child(div().flex_none().child("·"))
                                                    })
                                            })
                                            .when_some(card_meta.playtime, |el, playtime| {
                                                el.child(
                                                    h_flex()
                                                        .debug_selector(move || {
                                                            format!("tile-playtime:{key}")
                                                        })
                                                        .min_w_0()
                                                        .gap_1()
                                                        .child(
                                                            Icon::new(IconName::Clock)
                                                                .xsmall()
                                                                .flex_none(),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(playtime),
                                                        ),
                                                )
                                                .when(has_caption, |el| {
                                                    el.child(div().flex_none().child("·"))
                                                })
                                            })
                                            .when(has_caption, |el| {
                                                el.child(
                                                    div().min_w_0().truncate().child(caption_text),
                                                )
                                            }),
                                    )
                                },
                            ),
                    )
                },
            )
            .context_menu(move |menu, window, cx| {
                game_menu(menu, &view, &menu_game, in_recent, window, cx)
            })
            .into_any_element()
    }

    pub(super) fn render_top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((kind, games)) = self.frame.top.clone() else {
            return div().into_any_element();
        };
        let card_widths = self.frame.top_card_widths.clone();
        let card_height_rem = self.frame.top_card_height_rem;
        let collapsed = self.ui_prefs.library_top_collapsed;
        let cards: Vec<AnyElement> = if collapsed {
            Vec::new()
        } else {
            match kind {
                TopKind::ContinuePlaying => games
                    .iter()
                    .zip(card_widths.iter())
                    .enumerate()
                    .map(|(ix, (g, &width_rem))| {
                        self.render_card(g, ix == 0, width_rem, card_height_rem, window, cx)
                    })
                    .collect(),
                TopKind::Favourites => games
                    .iter()
                    .map(|g| {
                        let shape = self
                            .whole_shapes(std::slice::from_ref(g), FAVOURITE_REM, cx)
                            .and_then(|s| s.first().copied());
                        let look = TileLook {
                            width: rems(FAVOURITE_REM),
                            cover: CoverShape::Portrait,
                            whole: shape,
                        };
                        self.render_tile(g, look, false, window, cx)
                    })
                    .collect(),
            }
        };
        let show_actions = !self.toolbar.sticky_actions;
        let actions = show_actions.then(|| self.render_header_actions(cx));
        v_flex()
            .w_full()
            .h(rems(item_rem(
                Item::Top,
                Some(kind),
                card_height_rem,
                collapsed,
                &self.frame.metrics,
            )))
            .child(
                h_flex()
                    .id("library-top-heading")
                    .debug_selector(|| "library-top-heading".into())
                    .w_full()
                    .h(rems(grid::HEADING_REM))
                    .px(rems(grid::EDGE_REM))
                    .pt_3()
                    .pb_2()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .when(show_actions, |el| {
                        el.track_focus(self.nav_focus.band(super::gamepad_nav::Band::Header))
                            .on_key_down(cx.listener(|this, e, window, cx| {
                                this.on_band_key_down(
                                    super::gamepad_nav::Band::Header,
                                    e,
                                    window,
                                    cx,
                                );
                            }))
                    })
                    .child(self.render_top_collapse_trigger(kind.title(), collapsed, cx))
                    .children(actions),
            )
            .when(!collapsed, |el| {
                el.child(
                    h_flex()
                        .id("library-top-row")
                        .track_focus(self.nav_focus.band(super::gamepad_nav::Band::TopRow))
                        .on_key_down(cx.listener(|this, e, window, cx| {
                            this.on_band_key_down(super::gamepad_nav::Band::TopRow, e, window, cx);
                        }))
                        .items_start()
                        .when(kind == TopKind::Favourites, |el| el.overflow_x_scroll())
                        .pt(rems(grid::ROW_INSET_REM))
                        .px(rems(grid::EDGE_REM))
                        .gap(rems(grid::GAP_REM))
                        .children(cards),
                )
            })
            .into_any_element()
    }
}
