//! A game's cover as Big Picture shows it on shelves and in the grid. The
//! focused cover grows, lifts and glows on a spring; uninstalled games are
//! dimmed; running operations show their progress across the bottom.
//!
//! With the mouse, a click opens a cover's page; the cover under the pointer
//! offers Play or Install across its bottom (the same command as Alt).

use irori_ui_bigpicture::composition;
use std::sync::Arc;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, App, BoxShadow, ClickEvent, Context, Div, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, rems,
};
use irori_core::{GameId, GameInfo, Runner, StatusKind};
use irori_ui::components::{
    ArtImage, art_image, art_image_cover, physical_width, program_icon_img,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::{content_in, emphasis};
use irori_ui_bigpicture::animated_art::{BpTileArt, render_bp_tile_art};

use super::row_helpers::bp_subtext;
use super::{BigPictureView, Colors, LibraryFocus};
use crate::model::{click_acts, cover_action};
use crate::text::status_with_percent;
use crate::theme::CoverShape;

/// How far the focused cover rises, in rem.
const LIFT: f32 = 0.5;

/// A cover to draw.
pub(super) struct Cover {
    pub(crate) game: Arc<GameInfo>,
    /// Unique among the covers on screen (shelf or grid, and the game).
    pub(crate) id: SharedString,
    /// Width at rest, in rem.
    pub(crate) width: f32,
    /// Scale when focused.
    pub(crate) scale: f32,
    /// The art's shape; the cover is `width × ratio` tall.
    pub(crate) shape: CoverShape,
    /// Optional aspect ratio override (`height / width`), used by
    /// `CoverShape::Auto` for authentic console box-art proportions.
    pub(crate) ratio_override: Option<f32>,
    /// When true (Shelves with `expand_focused_cover`), smoothly expand the
    /// focused cover toward a 16:9 banner when wide/hero art exists.
    pub(crate) expand_wide: bool,
    /// Space around the cover in its slot, in rem.
    pub(crate) gap: f32,
    pub(crate) focused: bool,
    /// Where it sits, so a click can focus it.
    pub(crate) slot: CoverSlot,
}

impl Cover {
    pub(crate) fn effective_ratio(&self) -> f32 {
        self.ratio_override.unwrap_or_else(|| self.shape.ratio())
    }
}

/// `height / width` of `game`'s wide art once its thumbnail told it.
fn wide_art_aspect(game: &GameInfo, cx: &App) -> Option<f32> {
    game.wide_cover_art()
        .and_then(|url| irori_ui::art::cached_aspect(url, cx))
}

/// `height / width` of a wide cover sized to `game`'s art.
pub(super) fn wide_ratio(game: &GameInfo, cx: &App) -> f32 {
    crate::theme::cover_aspect::wide_cover_ratio(wide_art_aspect(game, cx))
}

/// Whether a wide cover of `ratio` would cut the sides off `game`'s art.
pub(super) fn wide_art_is_cut(game: &GameInfo, ratio: f32, cx: &App) -> bool {
    crate::theme::cover_aspect::wide_art_is_cut(wide_art_aspect(game, cx), ratio)
}

/// Where a cover sits: a shelf on Home, or the Library grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CoverSlot {
    Shelf { row: usize, col: usize },
    Grid(usize),
}

impl BigPictureView {
    /// Move the focus to the cover at `slot`, as the controller would.
    fn focus_cover(&mut self, slot: CoverSlot, cx: &mut Context<Self>) {
        match slot {
            CoverSlot::Shelf { row, col } => {
                let lens = self.lens();
                self.grid.set(row, col, &lens);
            }
            CoverSlot::Grid(ix) => {
                if ix >= self.library.games.len() {
                    return;
                }
                self.library.ix = ix;
                self.library.focus = LibraryFocus::Grid;
            }
        }
        self.after_focus_change(cx);
    }

    /// A click on a cover focuses it and opens its game page, as Enter does.
    pub(super) fn click_cover(
        &mut self,
        slot: CoverSlot,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        if !click_acts(click_count) {
            return;
        }
        self.focus_cover(slot, cx);
        if let Some(id) = self.tab_game().map(|g| g.id()) {
            self.open_page(id, cx);
        }
    }

    /// Focus the cover at `slot` and return its game when it is still `id`,
    /// the game drawn there: a button acts on the game it was drawn on, never
    /// on one focused earlier or moved into its place since.
    pub(super) fn select_cover_game(
        &mut self,
        slot: CoverSlot,
        id: &GameId,
        cx: &mut Context<Self>,
    ) -> Option<Arc<GameInfo>> {
        self.focus_cover(slot, cx);
        self.tab_game().filter(|g| g.id() == *id).cloned()
    }

    fn set_hovered_cover(&mut self, id: SharedString, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.hovered_cover = Some(id);
        } else if self.hovered_cover.as_ref() == Some(&id) {
            self.hovered_cover = None;
        } else {
            return;
        }
        cx.notify();
    }
}

impl BigPictureView {
    pub(super) fn shelves_expand_wide(&self) -> bool {
        self.look.layout() == crate::layout::HomeLayout::Shelves && self.look.expand_focused_cover()
    }

    /// Resolve `(effective_shape, ratio)` for a Home shelf row.
    ///
    /// Explicit shapes (`Portrait`, `Square`, `Landscape`) always apply.
    /// Under `CoverShape::Auto`, homogeneous retro console shelves use their
    /// authentic hardware box ratio while mixed/PC shelves keep `fallback`.
    pub(super) fn resolve_row_cover_shape(
        &self,
        row_ix: usize,
        shape: CoverShape,
        fallback: CoverShape,
        cx: &gpui_kit::App,
    ) -> (CoverShape, f32) {
        if shape != CoverShape::Auto {
            return (shape, shape.ratio());
        }
        let system = self.rows.get(row_ix).and_then(|row| match row.kind {
            crate::model::RowKind::System(id) => Some(id),
            _ => None,
        });
        let games = self.home_games(row_ix);
        let (ratio, is_console) = crate::theme::cover_aspect::console_cover_ratio_or(
            games,
            system,
            fallback.ratio(),
            |url| irori_ui::art::cached_aspect(url, cx),
        );
        if is_console {
            (CoverShape::Auto, ratio)
        } else {
            (fallback, fallback.ratio())
        }
    }

    /// Resolve `(tile_width, ratio_override)` for a Home shelf strip. When
    /// `shape == CoverShape::Auto` and the shelf represents a single emulated
    /// system, returns authentic console box-art proportions while keeping
    /// cover height within the shelf's uniform baseline.
    pub(super) fn row_cover_dims(
        &self,
        row_ix: usize,
        base_tile: f32,
        shape: CoverShape,
        m: crate::layout::Metrics,
        cx: &gpui_kit::App,
    ) -> (f32, Option<f32>) {
        if shape != CoverShape::Auto {
            return (base_tile, None);
        }
        let Some(row) = self.rows.get(row_ix) else {
            return (base_tile, None);
        };
        let system = match row.kind {
            crate::model::RowKind::System(id) => Some(id),
            _ => None,
        };
        let games = self.home_games(row_ix);
        let ratio = crate::theme::cover_aspect::console_cover_ratio(games, system, |url| {
            irori_ui::art::cached_aspect(url, cx)
        });
        let max_w =
            ((m.width - m.gutter) / 2.0 - crate::layout::TILE_GAP) / crate::layout::FOCUS_SCALE;
        let (w, r) = crate::theme::cover_aspect::auto_strip_tile_size(base_tile, ratio, max_w);
        (w, Some(r))
    }

    /// Resolve optional `ratio_override` for the Library grid when
    /// `CoverShape::Auto` is active on a homogeneous console view.
    pub(super) fn library_cover_ratio(&self, shape: CoverShape, cx: &gpui_kit::App) -> Option<f32> {
        if shape != CoverShape::Auto {
            return None;
        }
        let games = &self.library.games;
        let sys = crate::theme::cover_aspect::homogeneous_system(games)?;
        Some(crate::theme::cover_aspect::console_cover_ratio(
            games,
            Some(sys),
            |url| irori_ui::art::cached_aspect(url, cx),
        ))
    }

    /// The cover in a slot sized for its focused scale, so neighbours never
    /// move when it grows.
    pub(super) fn render_cover(
        &self,
        cover: Cover,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus_style = self.look.effective_focus_style();
        let scale = if (cover.scale - crate::layout::FOCUS_SCALE).abs() < 0.001 {
            focus_style.scale
        } else {
            cover.scale
        };
        let (width, ratio, gap) = (cover.width, cover.effective_ratio(), cover.gap);
        let id = cover.id.clone();
        let focused = cover.focused;
        let can_expand = cover.expand_wide
            && ratio > 0.72
            && (cover.game.wide_cover_art().is_some() || cover.game.hero_art().is_some());
        let expanded_w = if can_expand {
            (width * ratio / 0.5625).min(width * 1.65)
        } else {
            width
        };
        let playing = Self::game_state(&cover.game, cx).playing;
        let tile = self.cover_tile(&cover, c, window, cx);
        let home = self.tab == super::Tab::Home;
        let layout = self.look.layout();
        let cinema = home && layout == crate::layout::HomeLayout::Cinema;
        let lift = match layout {
            crate::layout::HomeLayout::Wall if home => 0.18,
            crate::layout::HomeLayout::Tiles if home => 0.,
            _ => LIFT,
        };
        let lifted = tile.with_spring(
            SharedString::from(format!("{id}-focus")),
            if home {
                composition::emphasis(layout, focused)
            } else {
                emphasis(focused)
            },
            move |el, f: f32| {
                let base_w = width + (expanded_w - width) * f;
                let w = base_w * (1.0 + (scale - 1.0) * f);
                let h = width * ratio * (1.0 + (scale - 1.0) * f);
                let frame = irori_ui_bigpicture::pack_runtime::focus_frame_styled(
                    el.w(rems(w)).h(rems(h)).top(rems(-lift * f)),
                    c,
                    // Selection is authoritative on the first key frame.
                    // Only elevation and the tail of the glow ease into place.
                    if focused { 0.8 + 0.2 * f } else { 0.0 },
                    focus_style,
                );
                if playing && !focused {
                    frame
                        .border_color(c.green.opacity(0.92))
                        .shadow(vec![drop_shadow(c.green.opacity(0.32), 0., 12., 1.)])
                } else {
                    frame.when(cinema, |d| d.opacity(0.70 + 0.30 * f.clamp(0., 1.)))
                }
            },
        );
        let hovered = self.hovered_cover.as_ref() == Some(&id);
        let theater_dim = !focused && !hovered && self.theater_dim_active(cx);
        let rest_slot_w = width * scale + gap;
        let focus_slot_w = expanded_w * scale + gap;
        let slot_el = div()
            .h(rems(width * ratio * scale + gap))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(lifted)
            .map(|d| {
                if can_expand {
                    d.with_spring(
                        SharedString::from(format!("{id}-slot")),
                        if home {
                            composition::emphasis(layout, focused)
                        } else {
                            emphasis(focused)
                        },
                        move |el, f: f32| {
                            el.w(rems(rest_slot_w + (focus_slot_w - rest_slot_w) * f))
                        },
                    )
                    .into_any_element()
                } else {
                    d.w(rems(rest_slot_w)).into_any_element()
                }
            });
        super::ambient::theater_fade(
            div().child(slot_el),
            theater_dim,
            super::ambient::THEATER_TILE_OPACITY,
            SharedString::from(format!("{id}-theater")),
            cx,
        )
    }

    // Compare only the preceding card. Keep the active cover and use a local
    // title jacket when adjacent games share a placeholder image.
    fn repeated_jacket(&self, cover: &Cover, url: &str, cx: &App) -> bool {
        let CoverSlot::Shelf { row, col } = cover.slot else {
            return false;
        };
        !cover.focused
            && col > 0
            && self.tab == super::Tab::Home
            && self.look.layout() == crate::layout::HomeLayout::Tiles
            && self.home_games(row).get(col - 1).is_some_and(|prev| {
                cover
                    .shape
                    .art_for_ratio(prev, cover.effective_ratio(), |u| {
                        irori_ui::art::cached_aspect(u, cx)
                    })
                    == Some(url)
            })
    }

    /// A cover without its size: art (or the title on a stand-in), badges,
    /// progress and the button under the pointer, and what a click does.
    pub(super) fn cover_tile(
        &self,
        cover: &Cover,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Cover {
            game,
            id,
            width,
            scale,
            shape,
            focused,
            slot,
            ..
        } = cover;
        let (game, id, focused, slot) = (game.clone(), id.clone(), *focused, *slot);
        let state = Self::game_state(&game, cx);
        let status = models(cx).statuses.read(cx).get(&game.id()).cloned();
        let use_wide = cover.expand_wide
            && focused
            && cover.effective_ratio() > 0.72
            && (game.wide_cover_art().is_some() || game.hero_art().is_some());
        let ratio = cover.effective_ratio();
        let tile_w = if use_wide {
            (width * ratio / 0.5625).min(width * 1.65) * scale
        } else {
            width * scale
        };
        let tile_h = width * scale * ratio;
        let art_url = if use_wide {
            game.wide_cover_art().or_else(|| game.hero_art())
        } else {
            shape.art_for_ratio(&game, ratio, |u| irori_ui::art::cached_aspect(u, cx))
        };
        let art_url = art_url.filter(|url| !self.repeated_jacket(cover, url, cx));
        let (w_px, h_px) = (
            physical_width(rems(tile_w), window),
            physical_width(rems(tile_h), window),
        );
        // A strip sizes its covers to their art; a grid's are all alike.
        let whole =
            !use_wide && *shape == CoverShape::Landscape && wide_art_is_cut(&game, ratio, cx);
        let contain = !use_wide
            && !whole
            && art_url
                .and_then(|u| irori_ui::art::cached_aspect(u, cx))
                .is_some_and(|aspect| {
                    crate::theme::cover_aspect::should_contain_cover(
                        ratio,
                        aspect,
                        game.runner() == Runner::Emulation,
                    )
                });
        let image = match art_url {
            Some(url) if contain => art_image(url, w_px.max(h_px), false, cx),
            Some(url) => art_image_cover(url, w_px, h_px, false, cx),
            None => ArtImage::Missing,
        };
        let transparent_contain = contain && matches!(image, ArtImage::Ready(_));
        let icon = matches!(image, ArtImage::Missing)
            .then(|| program_icon_img(&game, rems(width * scale), ratio, window, cx))
            .flatten();

        let badge = Self::cover_badge(&game, state, c, cx);
        // Uninstalled games are dimmed instead of badged, so installed ones
        // stand out; the focused one shows in full.
        let dim = !state.installed && !state.in_queue && !focused && state.busy.is_none();
        let progress = status
            .filter(|s| s.kind.is_busy() && s.kind != StatusKind::Playing)
            .map(|s| {
                let pct = s.progress.and_then(|p| p.percent);
                (status_with_percent(s.kind, pct), pct)
            });
        // The button under the pointer; a running operation's progress
        // takes its place.
        let tile_hovered = self.hovered_cover.as_ref() == Some(&id);
        let action = cover_action(state).filter(|_| progress.is_none() && tile_hovered);
        let label = cover_label(&game, state.installed);
        let layout = (self.tab == super::Tab::Home).then(|| self.look.layout());
        let caption = layout == Some(crate::layout::HomeLayout::Tiles)
            && *width >= 7.
            && tile_h >= 4.5
            && !contain
            && !whole
            && art_url.is_some()
            && progress.is_none()
            && action.is_none()
            && matches!(image, ArtImage::Ready(_));
        let art_el = tile_art(
            layout,
            BpTileArt {
                image,
                art_url,
                px_size: (w_px, h_px),
                active_anim: focused || tile_hovered,
                dim,
                contain,
                ambient_bg: None,
                icon,
                game: &game,
                dims: (rems(width * scale), ratio),
                whole,
            },
            c,
            cx,
        );
        div()
            .id(id.clone())
            .debug_selector({
                let id = id.clone();
                move || id.to_string()
            })
            .group(id.clone())
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .relative()
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(c.radius_lg)
            .when(!transparent_contain, |d| d.bg(c.muted))
            .border_2()
            .cursor_pointer()
            .child(
                div()
                    .size_full()
                    .when(focused, |d| {
                        d.debug_selector(|| "bp-cover-focused".to_owned())
                    })
                    .child(art_el)
                    .when(caption, |d| d.child(composition::caption(c, &game.title))),
            )
            .when_some(badge, |d, badge| {
                d.child(
                    cover_band(true)
                        .flex()
                        .min_w_0()
                        .overflow_hidden()
                        .child(badge),
                )
            })
            .when_some(progress, |d, (label, pct)| {
                d.child(
                    cover_band(false)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .bg(c.background.opacity(0.85))
                        .child(bp_subtext(label, c.foreground))
                        .child(irori_ui::motion::gliding_progress(
                            SharedString::from(format!("{id}-progress")),
                            pct,
                        )),
                )
            })
            .when_some(action, |d, action| {
                let game_id = game.id();
                let button = Button::new(SharedString::from(format!("{id}-action")))
                    .primary()
                    .w_full()
                    .icon(action.icon())
                    .label(action.label())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        // The cover under the button must not take this click too.
                        cx.stop_propagation();
                        if let Some(game) = this.select_cover_game(slot, &game_id, cx) {
                            this.cover_command(game, window, cx);
                        }
                        this.focus.focus(window, cx);
                    }));
                // Drawn (and clickable) only while the pointer is really over
                // the cover: the hover callback doesn't fire for a cover that
                // scrolled away or was hidden by the page while hovered.
                d.child(
                    cover_band(false)
                        .invisible()
                        .group_hover(id.clone(), |s| s.visible())
                        .child(content_in(
                            SharedString::from(format!("{id}-action-in")),
                            button,
                        )),
                )
            })
            .on_hover(cx.listener({
                let id = id.clone();
                move |this, hovered: &bool, _, cx| this.set_hovered_cover(id.clone(), *hovered, cx)
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.click_cover(slot, event.click_count(), cx);
                this.focus.focus(window, cx);
            }))
    }

    fn cover_badge(
        game: &GameInfo,
        state: crate::model::GameState,
        c: Colors,
        cx: &App,
    ) -> Option<AnyElement> {
        if state.playing {
            Some(super::row_helpers::playing_badge(
                Self::live_playing_label(&game.id(), cx),
                c.background.opacity(0.84),
                0.85,
                true,
                c.green,
                c.foreground,
            ))
        } else if state.has_update {
            Some(
                Tag::secondary()
                    .small()
                    .child(t("bigpicture.badge.update"))
                    .into_any_element(),
            )
        } else {
            None
        }
    }
}

// A narrow strip has no room for whole words. Keep the complete name
// in the focus heading and the button label even on the smallest tile.
fn tile_art(
    layout: Option<crate::layout::HomeLayout>,
    input: BpTileArt<'_>,
    c: Colors,
    cx: &mut App,
) -> AnyElement {
    let (width, ratio) = input.dims;
    let height = width.0 * ratio;
    if input.icon.is_none() && matches!(input.image, ArtImage::Missing) {
        let title = input.game.title.as_str();
        if let Some(layout) = layout
            && crate::layout::HomeLayout::VISIBLE.contains(&layout)
        {
            return composition::cover(c, title, layout, width.0, height).into_any_element();
        }
        let jacket = irori_ui_bigpicture::hearth::edition(c, title);
        if width.0 < 6.25 || height < 4.5 {
            return jacket
                .poster(title, gpui_kit::Empty, width.0, height)
                .into_any_element();
        }
        if !c.hearth {
            return jacket
                .render(title, gpui_kit::Empty, width.0, height)
                .into_any_element();
        }
    }
    render_bp_tile_art(input, c, cx)
}

fn cover_label(game: &GameInfo, installed: bool) -> SharedString {
    if installed {
        SharedString::from(game.title.clone())
    } else {
        t_args(
            "bigpicture.tile.not_installed",
            &[("title", game.title.as_str())],
        )
    }
}

fn cover_band(top: bool) -> Div {
    let base = div().absolute().left_0().right_0().p_2();
    if top { base.top_0() } else { base.bottom_0() }
}

pub(super) fn drop_shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// The focused cover's edge and crisp elevation shadow, `f` of the way in
/// (0 at rest, so a cover at rest draws no shadow).
pub(super) fn focus_frame(el: Stateful<Div>, c: Colors, f: f32) -> Stateful<Div> {
    irori_ui_bigpicture::pack_runtime::focus_frame_styled(el, c, f, Default::default())
}
