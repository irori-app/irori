//! Single cover tile rendering (metadata computation, hover actions, and cover
//! composition); pure sub-renderers live in [`super::parts`].

use std::sync::Arc;

use gpui_kit::AnimationExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, ThemeStyled as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    linear_color_stop, linear_gradient, point, px, rems,
};
use irori_core::settings::{CoverCaption, CoverShape, LibraryLayout};
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::components::{GameCover, MAX_BADGES, StoreBadge, badge_row};
use irori_ui::models;
use irori_ui::motion::emphasis;
use irori_ui::pack_theme::{
    scene,
    scenes::{
        Kind, LibraryDetails,
        motion::{Event, Playback},
    },
};
use irori_ui::theme::UiColors;

use super::TileLook;
use super::parts::{
    TileCaptionCtx, TileFooterBadges, TileHoverCtx, TileStatusSummary, render_physical_media_stage,
    render_tile_caption, render_tile_footer_badges, render_tile_markers,
    render_tile_status_overlay,
};
use crate::commands::{self, GameState};
use crate::filter::GroupKind;
use crate::format::{CardMetadata, CardMetadataOptions};
use crate::grid;
use crate::view::menus::game_menu;
use crate::view::render_list::pick_mark;
use crate::view::tile_overlays::{
    COVER_TAGS, cover_store_mark, tag_chips_overlay, tag_chips_row, tile_ext_badges,
};
use crate::view::{LibraryView, caption, store_badges_shown};

/// Returns `(show_label, pad, gap, btn_px, max_w, pri_max)` in rem for a tile's
/// hover action bar so narrow covers tighten padding or switch to icon-only.
fn tile_action_metrics(
    cover_w: f32,
    banner: bool,
    label_w: f32,
) -> (bool, f32, f32, f32, f32, f32) {
    let compact = cover_w < if banner { 13.0 } else { 10.0 };
    let (pad, max_w, more_w, gap, pri_max, btn_px, icon_w) = match (banner, compact) {
        (true, false) => (0.75, 16.5, 2.625, 0.625, 13.25, 1.25, 1.25),
        (true, true) => (0.5, 16.5, 2.625, 0.5, 13.25, 0.75, 1.25),
        (false, false) => (0.625, 13.25, 2.125, 0.5, 10.5, 0.75, 1.0),
        (false, true) => (0.5, 13.25, 2.125, 0.375, 10.5, 0.625, 1.0),
    };
    let row_w = (cover_w - pad * 2.0).max(0.0).min(max_w);
    let pri_w = (row_w - more_w - gap).max(0.0).min(pri_max);
    let avail = (pri_w - btn_px * 2.0 - icon_w - 0.5).max(0.0);
    (label_w + 0.25 <= avail, pad, gap, btn_px, max_w, pri_max)
}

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
        let f = self.filters.read(cx).filter();
        let added = (f.sort == irori_services::LibrarySort::DateAdded)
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
        let (last_played, now) = (lib.last_played(id), crate::format::now());
        let opts = CardMetadataOptions {
            sort: f.sort,
            score_provider: f.score_provider,
            backlog_grouped,
            cover_playtime: !self.ui_prefs.cover_playtime,
            tile_width_rem: width_rem,
        };
        let mut meta = crate::format::card_metadata_in(
            &lib.snapshot,
            opts,
            game,
            playtime_minutes,
            last_played,
            added,
            now,
        );
        let sorted_by_playtime = meta
            .sorted_by
            .as_ref()
            .is_some_and(|(i, _)| *i == IconName::Clock);
        if !self.ui_prefs.cover_playtime && meta.playtime.is_none() && !sorted_by_playtime {
            meta.playtime = crate::format::playtime_cover(playtime_minutes, width_rem);
        } else if self.ui_prefs.cover_playtime && meta.sorted_by.is_none() {
            meta.sorted_by = crate::format::last_played(last_played, now)
                .map(|when| (IconName::CalendarClock, when));
        }
        if self.ui_prefs.cover_playtime && sorted_by_playtime {
            meta.playtime = None;
        }
        meta
    }

    fn render_tile_hover_actions(
        &self,
        game: &Arc<GameInfo>,
        state: &GameState,
        ctx: TileHoverCtx,
        cover_w: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary_cmd = commands::primary(state);
        let primary_label = primary_cmd.as_ref().map(|c| c.label(state));
        let rem = f32::from(window.rem_size());
        let label_rem = primary_label
            .as_deref()
            .filter(|_| rem > 0.0)
            .map_or(0.0, |l| {
                let run = window.text_style().to_run(l.len());
                let sz = window.rem_size() * if ctx.banner { 1.0 } else { 0.875 };
                f32::from(
                    window
                        .text_system()
                        .shape_line(l.to_owned().into(), sz, &[run], None)
                        .width,
                ) / rem
            });
        let (show_label, pad, gap, btn_px, max_w, pri_max) =
            tile_action_metrics(cover_w, ctx.banner, label_rem);

        let primary = primary_cmd.zip(primary_label).map(|(command, label)| {
            let icon_name = command.icon(state);
            let (click_id, pkey, lkey) = (ctx.id.clone(), ctx.key.clone(), ctx.key.clone());
            let base = Button::new(ElementId::Name(format!("tile-primary:{}", ctx.key).into()))
                .debug_selector(move || format!("tile-primary:{pkey}"))
                .w_full()
                .rounded_full()
                .shadow_md()
                .loading(state.launching)
                .accessibility_label(label.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.run_command(&click_id, command.clone(), window, cx)
                }));
            let label_el = |text: String| {
                div()
                    .debug_selector(move || format!("tile-primary-label:{lkey}"))
                    .whitespace_nowrap()
                    .child(text)
            };
            let btn = if ctx.banner {
                let icon = if state.launching {
                    Spinner::new()
                        .with_size(Size::Size(window.rem_size() * 1.25))
                        .into_any_element()
                } else {
                    Icon::new(icon_name).size_5().into_any_element()
                };
                let btn = base.large().h(rems(2.5)).child(icon);
                if show_label {
                    btn.px(rems(btn_px)).child(label_el(label))
                } else {
                    btn.px_0().tooltip(label)
                }
            } else if show_label {
                base.px(rems(btn_px)).icon(icon_name).child(label_el(label))
            } else {
                base.px_0().icon(icon_name).tooltip(label)
            };
            if matches!(state.status, Some(StatusKind::Playing)) {
                btn
            } else {
                btn.primary()
            }
        });
        let scrim_h =
            if ctx.banner { 5.5 } else { 4.75 } + if ctx.show_hover_title { 1.25 } else { 0.0 };
        let scrim = linear_gradient(
            180.,
            linear_color_stop(ctx.bg.opacity(0.), 0.),
            linear_color_stop(ctx.bg.opacity(0.92), 1.),
        );
        let actions = v_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(rems(scrim_h))
            .rounded_b(ctx.radius)
            .bg(scrim)
            .justify_end()
            .items_center()
            .gap_1p5()
            .p(rems(pad))
            .when(ctx.show_hover_title, |el| {
                el.child(
                    div()
                        .w_full()
                        .max_w(rems(max_w))
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .child(game.title.clone()),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .max_w(rems(max_w))
                    .min_w_0()
                    .gap(rems(gap))
                    .items_center()
                    .justify_center()
                    .children(
                        primary.map(|b| div().flex_1().max_w(rems(pri_max)).min_w_0().child(b)),
                    )
                    .child(self.cover_more_button(game, ctx.in_recent, ctx.banner, cx)),
            );
        irori_ui::motion::content_in("tile-actions", actions)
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
        let (width, cover_shape, shape) = (look.width, look.cover, look.whole);
        let id = game.id();
        let key: SharedString = id.key().into();
        let state = self.state_for(game, in_recent, cx);
        let (status, caption_text) = tile_status(game, &state, &id, cx);
        let (show_badges, badges_always, cover_categories) = tile_badges(self.frame.one_store, cx);
        let focus_view = self.layout == LibraryLayout::Focus;
        let p = &self.ui_prefs;
        let caption_kind = self.frame.caption;
        let favourite_star = p.cover_favourite;
        let (radius, lift_px) = irori_ui::pack_theme::cover_geometry(p, cx);
        let lifts = lift_px > 0.;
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

        let c = UiColors::of(cx);
        let (scrim, muted) = (c.bg.opacity(0.88), self.frame.muted_ink.unwrap_or(c.muted));
        let cover_edge = irori_ui::surface::grid_cover_edge(cx);
        let (selecting, picked) = (self.selection.is_active(), self.selection.contains(&id));
        let (details, pulse) = self.tile_scene(game, &key, (selected, active), window, cx);
        let draw_badges = details.badges && show_badges && (active || badges_always) && !selecting;
        let show_copies_badge =
            copies > 1 && draw_badges && self.active_tab == Some(crate::views::TabKey::All);
        use irori_ui::pack_theme::scenes::Legend;
        let mirrored = self.board.style.mirror == Some(true);
        let markers = render_tile_markers(
            &state,
            copies,
            show_copies_badge,
            favourite_star,
            scrim,
            mirrored,
        );

        let busy_more = (active && status.busy)
            .then(|| self.more_button(game, in_recent, cx).into_any_element());
        let status_overlay =
            render_tile_status_overlay(status, queue_place, busy_more, &key, scrim);

        let compat_enabled = details.badges && self.ui_prefs.cover_compat_badges && !focus_view;
        let compat_badge = (compat_enabled && !active && !selecting && status_overlay.is_none())
            .then(|| self.compat.get(&id))
            .flatten();

        let card_meta = if details.information && caption_kind == CoverCaption::Full {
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
        let cover_playtime_text = (details.information
            && self.ui_prefs.cover_playtime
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
            let hover_ctx = TileHoverCtx {
                id: id.clone(),
                key: key.clone(),
                banner,
                show_hover_title,
                in_recent,
                radius,
                bg: c.bg,
            };
            let cover_w = shape.map_or(width.0, |(w, _)| w);
            self.render_tile_hover_actions(game, &state, hover_ctx, cover_w, window, cx)
        });

        let physical_img = resolve_tile_physical_media(game, look, window, cx);
        let footer_overlay = (actions.is_none() && status_overlay.is_none() && !selecting)
            .then(|| {
                let has_art = physical_img.is_some()
                    || irori_ui::components::cover_art_for(game, cover_shape).is_some();
                let (top_tags, foot_tags) = if details.badges && cover_categories && !focus_view {
                    let lib = models(cx).library.read(cx);
                    let store_tags = lib.snapshot.store_tags(game);
                    let mut tag_refs = [""; COVER_TAGS];
                    let len = if !store_tags.is_empty() {
                        itertools_tags(store_tags.iter().map(AsRef::as_ref), &mut tag_refs)
                    } else {
                        itertools_tags(game.genres.iter().map(String::as_str), &mut tag_refs)
                    };
                    let shown_tags = tag_refs.get(..len).unwrap_or(&[]);
                    if shown_tags.is_empty() {
                        (None, None)
                    } else if has_art {
                        (None, Some(tag_chips_row(shown_tags, scrim, c.fg)))
                    } else {
                        (
                            Some(tag_chips_overlay(shown_tags, false, scrim, c.fg)),
                            None,
                        )
                    }
                } else {
                    (None, None)
                };
                render_tile_footer_badges(
                    TileFooterBadges {
                        top_tags,
                        mirrored,
                        foot_tags,
                        compat_badge,
                        playtime_text: cover_playtime_text,
                        ext_badges: if details.badges {
                            tile_ext_badges(&id, focus_view, cx)
                        } else {
                            Vec::new()
                        },
                        width_rem: width.0,
                    },
                    &key,
                    scrim,
                    cx,
                )
            })
            .flatten();

        let dim = !state.installed && !active && status.kind.is_none();
        let is_physical = physical_img.is_some();
        let is_contained_emulated = !is_physical
            && look.whole.is_none()
            && irori_ui::components::is_contained_emulated_cover(game, cover_shape, cx);
        let transparent_stage = is_physical || is_contained_emulated;
        let hover_caption = ((show_hover_title
            || (self.board.legend() == Legend::Overlay
                && game.wide_cover_art().is_some()
                && footer_overlay.is_none()
                && status_overlay.is_none()))
            && actions.is_none())
        .then(|| render_hover_caption(&game.title, radius, c.bg));
        let picked_glow = picked.then(|| glow(c.primary.opacity(0.36), 6., 20., -2.));
        let cover_dim = tile_opacity(selecting, picked, dim);
        let border_ring = (!transparent_stage || active || selected).then(|| {
            div().absolute().inset_0().rounded(radius).when_else(
                active || selected,
                |el| {
                    el.border_2()
                        .border_color(c.primary.opacity(if panel_selected {
                            1.
                        } else if active {
                            0.9
                        } else {
                            0.72
                        }))
                },
                |el| el.border_1().border_color(cover_edge),
            )
        });
        let cover = div()
            .relative()
            .rounded(radius)
            .when_some(picked_glow, |el, glow| el.shadow(vec![glow]))
            .when(keyboard, |el| el.focus_ring_style(window, cx))
            .child(div().opacity(cover_dim).child(render_tile_media(
                game,
                look,
                physical_img,
                radius,
                active || selected,
                (!in_recent).then_some(&key),
                cx,
            )))
            .children(hover_caption)
            .children(selection_glow(&key, radius, pulse, cx))
            .children(border_ring)
            .when(draw_badges, |el| {
                let row = badge_row(irori_ui::copies::badge_marks(game, cx), MAX_BADGES);
                let badge_key = key.clone();
                el.child(
                    h_flex()
                        .debug_selector(move || format!("tile-badges:{badge_key}"))
                        .when(mirrored, |d| d.justify_end())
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
                        .inset_0()
                        .rounded(radius)
                        .bg(c.primary.opacity(0.14))
                        .border_3()
                        .border_color(c.primary),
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

        let (view, menu_game, hover_id, click_id) =
            (cx.entity().downgrade(), game.clone(), id.clone(), id);
        let lift_key: SharedString = format!("tile-lift:{key}").into();
        let tile_sel: SharedString = format!("tile:{key}").into();
        let caption_el = render_tile_caption(
            &game.title,
            TileCaptionCtx {
                caption_kind,
                caption_text: if details.information {
                    caption_text
                } else {
                    Default::default()
                },
                card_meta,
                dim,
                muted,
                key,
            },
        );
        v_flex()
            .id(ElementId::Name(tile_sel.clone()))
            .debug_selector(move || tile_sel.to_string())
            .map(|el| crate::DraggedGame::attach(el, !selecting, game, &self.images))
            .w(width)
            .when(self.board.legend() == Legend::Above, |d| {
                d.flex_col_reverse()
            })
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
            .child(wrap_tile_cover(
                cover.with_spring(lift_key, emphasis(active && lifts), move |el, lift: f32| {
                    el.top(px(-lift_px * lift)).when(
                        !keyboard && !picked && !transparent_stage && lift > 0.0,
                        |el| {
                            el.shadow(vec![glow(
                                gpui_kit::black().opacity(0.48 * lift),
                                10.0 * lift,
                                24.,
                                -4.,
                            )])
                        },
                    )
                }),
                shape.is_some(),
                width,
            ))
            .children(caption_el)
            .context_menu(move |menu, window, cx| {
                game_menu(menu, &view, &menu_game, in_recent, window, cx)
            })
            .into_any_element()
    }
}

fn glow(color: gpui_kit::Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

fn render_hover_caption(
    title: &str,
    radius: gpui_kit::Pixels,
    bg: gpui_kit::Hsla,
) -> gpui_kit::Div {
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
                .child(title.to_owned()),
        )
}

fn tile_slot_dims(look: TileLook) -> (gpui_kit::Rems, gpui_kit::Rems) {
    match look.whole {
        Some((w, h)) => (rems(w), rems(h)),
        None => (look.width, rems(look.width.0 * look.cover.ratio())),
    }
}

fn resolve_tile_physical_media(
    game: &GameInfo,
    look: TileLook,
    window: &Window,
    cx: &mut gpui_kit::App,
) -> Option<gpui_kit::Img> {
    if !look.physical_media
        || game.runner() != irori_core::Runner::Emulation
        || game.art_media.is_empty()
    {
        return None;
    }
    let (slot_w, slot_h) = tile_slot_dims(look);
    let target_px = irori_ui::components::physical_width(slot_w, window)
        .max(irori_ui::components::physical_width(slot_h, window));
    irori_ui::art::physical_art_img(&game.art_media, target_px, cx)
}

fn render_tile_media(
    game: &Arc<GameInfo>,
    look: TileLook,
    physical_img: Option<gpui_kit::Img>,
    radius: gpui_kit::Pixels,
    animated_active: bool,
    key: Option<&SharedString>,
    cx: &gpui_kit::App,
) -> AnyElement {
    if let Some(media_img) = physical_img {
        let (slot_w, slot_h) = tile_slot_dims(look);
        let pad = rems((slot_w.0.min(slot_h.0) * 0.10).clamp(0.45, 1.0));
        return render_physical_media_stage(
            media_img,
            slot_w,
            slot_h,
            radius,
            pad,
            key.map(|key| SharedString::from(format!("tile-physical-media:{key}"))),
            cx,
        );
    }
    let cover = GameCover::new(game.clone())
        .shape(look.cover)
        .radius(radius)
        .animated_active(animated_active)
        .when(
            key.is_some() && animated_active && look.whole.is_none(),
            |cover| cover.shared(false),
        );
    match look.whole {
        Some((w, h)) => cover.width(rems(w)).height(rems(h)),
        None => cover.width(look.width),
    }
    .into_any_element()
}
fn wrap_tile_cover(cover: impl IntoElement, has_shape: bool, width: gpui_kit::Rems) -> AnyElement {
    if !has_shape {
        return cover.into_any_element();
    }
    v_flex()
        .w(width)
        .h(rems(width.0 * grid::COVER_RATIO))
        .justify_end()
        .items_center()
        .child(cover)
        .into_any_element()
}

fn itertools_tags<'a>(
    iter: impl Iterator<Item = &'a str>,
    out: &mut [&'a str; COVER_TAGS],
) -> usize {
    let mut len = 0;
    for (slot, tag) in out.iter_mut().zip(iter) {
        *slot = tag;
        len += 1;
    }
    len
}

impl LibraryView {
    /// Only visible tiles reach this path. Keep metadata and motion on the
    /// same snapshot, including when two adjacent games have different art.
    fn tile_scene(
        &self,
        game: &GameInfo,
        key: &str,
        state: (bool, bool),
        window: &Window,
        cx: &gpui_kit::App,
    ) -> (LibraryDetails, Option<Playback>) {
        let Some((s, p)) = scene::desktop("desktop.library", cx) else {
            return Default::default();
        };
        let (selected, active) = state;
        let mut facts = Self::game_card_facts(self.card_facts(window), game, key, cx);
        facts.focused = Some(active);
        facts.selected = Some(selected);
        let pulse = if p.motion && (selected || active) {
            let event = if selected { Event::Select } else { Event::Move };
            s.playback(
                p,
                Some(Kind::Cards),
                event,
                facts,
                scene::safety(window, cx),
            )
        } else {
            None
        };
        (s.library_details(p, facts), pulse)
    }
}

fn selection_glow(
    key: &SharedString,
    radius: gpui_kit::Pixels,
    pulse: Option<Playback>,
    cx: &gpui_kit::App,
) -> Option<AnyElement> {
    let c = UiColors::of(cx);
    pulse.map(|play| {
        let ms = play.total_ms();
        div()
            .absolute()
            .inset_0()
            .rounded(radius)
            .with_animation(
                SharedString::from(format!("library-select-{key}")),
                gpui_kit::Animation::new(std::time::Duration::from_millis(u64::from(ms))),
                move |d, t| {
                    let f = play.sample((t * f32::from(ms)).round() as u64);
                    d.bg(c
                        .primary
                        .opacity(f.tint.max(f.y_rem.abs() * 0.5).max((f.scale - 1.) * 4.)))
                },
            )
            .into_any_element()
    })
}

fn tile_opacity(selecting: bool, picked: bool, dim: bool) -> f32 {
    match (selecting, picked, dim) {
        (true, true, _) => 1.0,
        (true, false, _) => 0.65,
        (false, _, true) => 0.45,
        _ => 1.0,
    }
}

fn tile_status(
    game: &GameInfo,
    state: &GameState,
    id: &GameId,
    cx: &gpui_kit::App,
) -> (TileStatusSummary, String) {
    let statuses = models(cx).statuses.read(cx);
    let raw = statuses.get(id);
    let summary = TileStatusSummary {
        kind: raw.map(|s| s.kind),
        percent: raw.and_then(|s| s.progress.and_then(|p| p.percent)),
        busy: raw.is_some_and(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        }),
    };
    (summary, caption(game, state, raw))
}
fn tile_badges(one_store: bool, cx: &gpui_kit::App) -> (bool, bool, bool) {
    let ui = &models(cx).settings.read(cx).app.ui;
    (
        store_badges_shown(ui, one_store),
        ui.store_badges_always,
        ui.cover_categories,
    )
}
