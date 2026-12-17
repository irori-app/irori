//! Single cover tile rendering (metadata computation, hover actions, and cover
//! composition); pure sub-renderers live in [`super::parts`].

use std::sync::Arc;

use gpui_kit::AnimationExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, ThemeStyled as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, linear_color_stop, linear_gradient, point, px, rems,
};
use irori_core::settings::{CoverCaption, CoverHover, CoverShape, LibraryLayout};
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::components::{GameCover, MAX_BADGES, StoreBadge, badge_row};
use irori_ui::models;
use irori_ui::motion::HOVER_SPRING;
use irori_ui::style::reduce_motion;

use super::TileLook;
use super::parts::{
    TileCaptionCtx, TileFooterBadges, TileHoverCtx, TileStatusSummary, render_tile_caption,
    render_tile_footer_badges, render_tile_markers, render_tile_status_overlay,
};
use crate::commands::{self, GameState};
use crate::filter::GroupKind;
use crate::format::{CardMetadata, CardMetadataOptions};
use crate::grid;
use crate::view::menus::game_menu;
use crate::view::render_list::pick_mark;
use crate::view::tile_overlays::{COVER_TAGS, cover_store_mark, tag_chips_overlay, tag_chips_row};
use crate::view::{LibraryView, caption, store_badges_shown};

/// How far a hovered or focused cover rises, in pixels. Rows leave
/// `grid::ROW_INSET_REM` above them, so this plus the focus ring must fit.
const TILE_LIFT_PX: f32 = 3.0;

impl LibraryView {
    fn compute_tile_card_meta(
        &self,
        game: &GameInfo,
        id: &GameId,
        key: &str,
        playtime_minutes: u64,
        width_rem: f32,
        cx: &Context<Self>,
    ) -> CardMetadata {
        let lib = models(cx).library.read(cx);
        let (sort, score_provider) = {
            let f = self.filters.read(cx).filter();
            (f.sort, f.score_provider)
        };
        let added = (sort == irori_services::LibrarySort::DateAdded)
            .then(|| {
                game.date_added
                    .as_deref()
                    .or_else(|| lib.user.first_seen.get(key).map(String::as_str))
            })
            .flatten();
        let backlog_grouped = self
            .frame
            .groups
            .first()
            .is_some_and(|g| matches!(g.kind, GroupKind::Status(_) | GroupKind::Playtime(_)));
        let last_played = lib.last_played(id);
        let now = crate::format::now();
        let mut meta = crate::format::card_metadata_in(
            &lib.snapshot,
            CardMetadataOptions {
                sort,
                score_provider,
                backlog_grouped,
                cover_playtime: !self.ui_prefs.cover_playtime,
                tile_width_rem: width_rem,
            },
            game,
            playtime_minutes,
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
            meta.playtime = crate::format::playtime_cover(playtime_minutes, width_rem);
        } else if self.ui_prefs.cover_playtime && meta.sorted_by.is_none() {
            // Playtime is on the cover pill; show last played under Full
            // so the second line stays useful without repeating playtime.
            meta.sorted_by = crate::format::last_played(last_played, now)
                .map(|when| (IconName::CalendarClock, when));
        }
        if self.ui_prefs.cover_playtime && sorted_by_playtime {
            // Explicit Playtime sort or backlog grouping already puts playtime
            // in the Full caption line, so keep it there without duplicating.
            meta.playtime = None;
        }
        meta
    }

    fn render_tile_hover_actions(
        &self,
        game: &Arc<GameInfo>,
        state: &GameState,
        ctx: TileHoverCtx,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = commands::primary(state).map(|command| {
            let label = command.label(state);
            let command_icon = command.icon(state);
            let click_id = ctx.id.clone();
            let primary_key = ctx.key.clone();
            let button = Button::new(ElementId::Name(format!("tile-primary:{}", ctx.key).into()))
                .debug_selector(move || format!("tile-primary:{primary_key}"))
                .w_full()
                .rounded_full()
                .shadow_md()
                .loading(state.launching)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run_command(&click_id, command.clone(), window, cx)
                }));
            let button = if ctx.banner {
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
        let scrim_h = if ctx.banner {
            if ctx.show_hover_title { 6.75 } else { 5.5 }
        } else if ctx.show_hover_title {
            6.0
        } else {
            4.75
        };
        let actions_scrim = linear_gradient(
            180.,
            linear_color_stop(ctx.bg.opacity(0.), 0.),
            linear_color_stop(ctx.bg.opacity(0.92), 1.),
        );
        v_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(rems(scrim_h))
            .rounded_b(ctx.radius)
            .bg(actions_scrim)
            .justify_end()
            .items_center()
            .gap_1p5()
            .when_else(ctx.banner, |el| el.p_3(), |el| el.p_2p5())
            .when(ctx.show_hover_title, |el| {
                el.child(
                    div()
                        .w_full()
                        .max_w(rems(if ctx.banner { 16.5 } else { 13.25 }))
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(game.title.clone()),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .max_w(rems(if ctx.banner { 16.5 } else { 13.25 }))
                    .min_w_0()
                    .when_else(ctx.banner, |el| el.gap_2p5(), |el| el.gap_2())
                    .items_center()
                    .justify_center()
                    .children(primary.map(|b| {
                        div()
                            .flex_1()
                            .max_w(rems(if ctx.banner { 13.25 } else { 10.5 }))
                            .min_w_0()
                            .child(b)
                    }))
                    .child(self.cover_more_button(game, ctx.in_recent, ctx.banner, cx)),
            )
            .into_any_element()
    }

    /// A cover tile with live status, markers, and Play/Install plus "…" on
    /// hover or keyboard focus.
    pub(super) fn render_tile(
        &self,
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
        let key: SharedString = id.key().into();
        let state = self.state_for(game, in_recent, cx);
        let (status, caption_text) = {
            let statuses = models(cx).statuses.read(cx);
            let raw = statuses.get(&id);
            let summary = TileStatusSummary {
                kind: raw.map(|s| s.kind),
                percent: raw.and_then(|s| s.progress.and_then(|p| p.percent)),
                busy: raw.is_some_and(|s| {
                    s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
                }),
            };
            (summary, caption(game, &state, raw))
        };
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
        let lifts = hover == CoverHover::Lift && !reduce_motion(cx);
        let (playtime_minutes, copies) = {
            let lib = models(cx).library.read(cx);
            (lib.playtime_minutes(&id), lib.snapshot.copies_of(&id).len())
        };
        let keyboard = self.focused.as_ref() == Some(&id)
            && self.grid_focus.contains_focused(window, cx)
            && !self
                .nav_focus
                .band(crate::view::gamepad_nav::Band::TopRow)
                .contains_focused(window, cx);
        let active =
            keyboard || self.hovered.as_ref() == Some(&id) || self.menu_open.as_ref() == Some(&id);
        let selected = !in_recent && self.focused.as_ref() == Some(&id);
        let panel_selected = selected && self.panel_kind().is_some();
        let queue_place = models(cx).downloads.read(cx).queue.queue_place(&id);

        let theme = cx.theme();
        let bg = theme.background;
        let scrim = bg.opacity(0.88);
        let fg = theme.foreground;
        let primary_color = theme.primary;
        let cover_edge = if theme.mode.is_dark() {
            gpui_kit::white().opacity(0.09)
        } else {
            gpui_kit::black().opacity(0.07)
        };
        let muted = self.frame.muted_ink.unwrap_or(theme.muted_foreground);
        let radius = irori_ui::components::cover_radius(corners, cx);

        let selecting = self.selection.is_active();
        let picked = self.selection.contains(&id);
        let draw_badges = show_badges && (active || badges_always) && !selecting;
        let show_copies_badge =
            copies > 1 && draw_badges && self.active_tab == Some(crate::views::TabKey::All);
        let markers = render_tile_markers(&state, copies, show_copies_badge, favourite_star, scrim);

        let busy_more = (active && status.busy)
            .then(|| self.more_button(game, in_recent, cx).into_any_element());
        let status_overlay =
            render_tile_status_overlay(status, queue_place, busy_more, &key, scrim);

        let compat_enabled = self.ui_prefs.cover_compat_badges && !focus_view;
        let compat_badge = (compat_enabled && !active && !selecting && status_overlay.is_none())
            .then(|| self.compat.get(&id))
            .flatten();

        let card_meta = if caption_kind == CoverCaption::Full {
            self.compute_tile_card_meta(game, &id, &key, playtime_minutes, width.0, cx)
        } else {
            CardMetadata::default()
        };
        let playtime_in_caption = caption_kind == CoverCaption::Full
            && (card_meta.playtime.is_some()
                || card_meta
                    .sorted_by
                    .as_ref()
                    .is_some_and(|(icon, _)| *icon == IconName::Clock));
        let cover_playtime_text = (self.ui_prefs.cover_playtime
            && !playtime_in_caption
            && !active
            && !selecting
            && status_overlay.is_none())
        .then(|| crate::format::playtime_cover(playtime_minutes, width.0))
        .flatten();

        let show_hover_title =
            caption_kind == CoverCaption::Hover && active && !(focus_view && selected);
        let banner = cover_shape == CoverShape::Banner;
        let actions = (active && !status.busy && !selecting && !focus_view).then(|| {
            self.render_tile_hover_actions(
                game,
                &state,
                TileHoverCtx {
                    id: id.clone(),
                    key: key.clone(),
                    banner,
                    show_hover_title,
                    in_recent,
                    radius,
                    bg,
                },
                window,
                cx,
            )
        });

        let footer_overlay = (actions.is_none() && status_overlay.is_none() && !selecting)
            .then(|| {
                let has_art = irori_ui::components::cover_art_for(game, cover_shape).is_some();
                let (top_tags, foot_tags) = if cover_categories && !focus_view {
                    let lib = models(cx).library.read(cx);
                    let store_tags = lib.snapshot.store_tags(game);
                    let mut tag_refs: [&str; COVER_TAGS] = [""; COVER_TAGS];
                    let mut len = 0usize;
                    if !store_tags.is_empty() {
                        for tag in store_tags.iter().take(COVER_TAGS) {
                            if let Some(slot) = tag_refs.get_mut(len) {
                                *slot = tag.as_ref();
                                len += 1;
                            }
                        }
                    } else {
                        for genre in game.genres.iter().take(COVER_TAGS) {
                            if let Some(slot) = tag_refs.get_mut(len) {
                                *slot = genre.as_str();
                                len += 1;
                            }
                        }
                    }
                    let shown_tags = tag_refs.get(..len).unwrap_or(&[]);
                    if shown_tags.is_empty() {
                        (None, None)
                    } else if has_art {
                        (None, Some(tag_chips_row(shown_tags, scrim, fg)))
                    } else {
                        (Some(tag_chips_overlay(shown_tags, false, scrim, fg)), None)
                    }
                } else {
                    (None, None)
                };
                render_tile_footer_badges(
                    TileFooterBadges {
                        top_tags,
                        foot_tags,
                        compat_badge,
                        playtime_text: cover_playtime_text,
                        width_rem: width.0,
                    },
                    &key,
                    scrim,
                    cx,
                )
            })
            .flatten();

        let dim = !state.installed && !active && status.kind.is_none();
        let hover_glow = (active && lifts).then(|| BoxShadow {
            color: gpui_kit::black().opacity(0.48),
            offset: point(px(0.), px(10.)),
            blur_radius: px(24.),
            spread_radius: px(-4.),
            inset: false,
        });
        let hover_caption = (show_hover_title && actions.is_none()).then(|| {
            let fade = linear_gradient(
                180.,
                linear_color_stop(bg.opacity(0.0), 0.0),
                linear_color_stop(bg.opacity(0.9), 1.0),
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
                let row = badge_row(irori_ui::copies::badge_marks(game, cx), MAX_BADGES);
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
                            el.child(
                                div()
                                    .rounded_md()
                                    .bg(scrim)
                                    .child(StoreBadge::more(row.more)),
                            )
                        }),
                )
            })
            .child(markers)
            .children(footer_overlay)
            .when(actions.is_none(), |el| el.children(status_overlay))
            .children(actions)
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
        let click_id = id;
        let lift_key: SharedString = format!("tile-lift:{key}").into();
        let tile_id = ElementId::Name(format!("tile:{key}").into());
        let caption_el = render_tile_caption(
            &game.title,
            TileCaptionCtx {
                caption_kind,
                caption_text,
                card_meta,
                dim,
                muted,
                key,
            },
        );
        v_flex()
            .id(tile_id)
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
            .child({
                let cover = cover.with_spring(
                    lift_key,
                    SpringAnimation::new(HOVER_SPRING).to(if active && lifts { 1.0 } else { 0.0 }),
                    |el, lift: f32| el.top(px(-TILE_LIFT_PX * lift)),
                );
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
            .children(caption_el)
            .context_menu(move |menu, window, cx| {
                game_menu(menu, &view, &menu_game, in_recent, window, cx)
            })
            .into_any_element()
    }
}
