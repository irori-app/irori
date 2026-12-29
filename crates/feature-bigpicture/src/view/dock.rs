//! Home's Dock layout: a centered horizontal strip of large rounded square
//! tiles with a prominent accent ring and a centered circular action dock
//! below (`Achievements`, `Media Hub`, `Quick Access`, `Appearance`, `Power`),
//! reachable via `Down` from the strip. Widescreen video previews play in the
//! backdrop with Theater Dim; non-widescreen retro clips play directly inside
//! the focused square tile frame without overlapping neighbors.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, rems,
};
use irori_ui::i18n::t;
use irori_ui_bigpicture::composition;
pub(super) use irori_ui_bigpicture::console_nav::DockAction;
use irori_ui_bigpicture::console_nav::{Trophy, dock_button};

use super::ambient::{THEATER_CHROME_OPACITY, THEATER_TILE_OPACITY, theater_fade};

use super::tile::{CoverSlot, drop_shadow};
use super::{BigPictureView, Colors, HomeFocus};
use crate::layout::{Metrics, strip_range, strip_start};
use crate::theme::CoverShape;

const DOCK_GAP: f32 = 0.88;
/// Integrate the same piecewise-linear depth profile used to scale a card.
/// The centre travels fastest. Outer cards approach one another without
/// overlapping or changing the requested texture on intermediate frames.
fn projection(delta: f32, step: f32, gap: f32) -> (f32, f32) {
    let d = delta.abs();
    let k = d.min(1.);
    let j = (d - 1.).clamp(0., 1.);
    let scale = 1. - 0.26 * k - 0.18 * j;
    let travel = k * (1. - 0.13 * k) + j * (0.74 - 0.09 * j) + 0.56 * (d - 2.).max(0.);
    (delta.signum() * (step * travel + gap * d), scale)
}

const DOCK_FOCUS_SCALE: f32 = 1.2;

impl BigPictureView {
    pub(super) fn activate_dock_action(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&action) = DockAction::ALL.get(ix) else {
            return;
        };
        self.home_focus = HomeFocus::DockBar(ix);
        match action {
            DockAction::Achievements => {
                // The animated backdrop can lag behind a fast sequence of inputs.
                let Some(id) = self.tab_game().map(|game| game.id()) else {
                    self.home_focus = HomeFocus::Games;
                    return;
                };
                self.open_page_at(id, true, cx);
            }
            DockAction::MediaHub => self.open_media_gallery(cx),
            DockAction::QuickAccess => self.open_menu(cx),
            DockAction::Appearance => self.open_editor(cx),
            DockAction::Power => self.open_power_menu(cx),
        }
    }

    pub(super) fn render_dock(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_ix, col) = self.home_focused().unwrap_or((0, 0));
        let osk_h = self.home_osk_height(m);
        let game = self.tab_game().cloned();
        let theater_dim = self.theater_dim_active(cx);

        let top_rail = self.theater_chrome(
            div()
                .w_full()
                .pt_2()
                .px(rems(m.gutter))
                .child(self.shelf_switcher(row_ix, true, c, cx)),
            "bp-dock-rail-theater",
            cx,
        );

        let header = game.as_ref().map(|g| {
            self.game_info(
                g,
                super::home::InfoStyle {
                    title: if m.compact { 1.45 } else { 2.25 },
                    logo: 0.,
                    lines: 0,
                    centered: true,
                    max_w: m.width * 0.74,
                },
                c,
                window,
                cx,
            )
        });
        let header_el = self.theater_chrome(
            div()
                .w_full()
                .min_h(rems(3.5))
                .px(rems(m.gutter))
                .children(header),
            "bp-dock-header-theater",
            cx,
        );

        let strip = self.icon_strip((row_ix, col), None, c, m, window, cx);
        let dock_bar = self.render_dock_actions(c, theater_dim, cx);

        v_flex()
            .id("bp-dock")
            .size_full()
            .justify_between()
            .when(osk_h > 0.0, |d| d.pb(rems(osk_h)))
            .child(top_rail)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .justify_center()
                    .gap_1()
                    .child(strip)
                    .child(header_el),
            )
            .when(osk_h == 0.0, |d| d.child(dock_bar))
            .into_any_element()
    }

    fn dock_size(&self, row: usize, m: Metrics, cx: &Context<Self>) -> (CoverShape, f32, f32, f32) {
        let shape = self.look.theme().covers.shape;
        let (shape, ratio) = self.resolve_row_cover_shape(row, shape, CoverShape::Square, cx);
        let (w, h, _) = m.dock_tile(ratio, DOCK_FOCUS_SCALE, DOCK_GAP);
        let reserve = if self.home_search.osk.is_some() {
            9.
        } else {
            16.
        };
        let h = h.min((m.area() - self.home_osk_height(m) - reserve).max(4.) / DOCK_FOCUS_SCALE);
        (shape, w.min(h / ratio), h, h * DOCK_FOCUS_SCALE + 1.75)
    }

    /// A virtual track shared by Dock, Crossbar and Showcase.
    /// Fetch two discrete image sizes at most, independently of the springs.
    pub(super) fn icon_strip(
        &self,
        (row_ix, col): (usize, usize),
        geometry: Option<(CoverShape, f32, f32, f32)>,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let games = self.home_games(row_ix);
        let dock = geometry.is_none();
        let axis = self.look.layout() == crate::layout::HomeLayout::Crossbar;
        let depth = dock || axis;
        let (eff_shape, tile_w, tile_h, strip_h) =
            geometry.unwrap_or_else(|| self.dock_size(row_ix, m, cx));
        use super::showcase::{ICON_FOCUS_SCALE, ICON_GAP};
        let (scale, gap) = if axis {
            (1., 0.68)
        } else if dock {
            (DOCK_FOCUS_SCALE, DOCK_GAP)
        } else {
            (ICON_FOCUS_SCALE, ICON_GAP)
        };
        let (prefix, selector, strip_id) = if axis {
            ("bp-axis-cover", "bp-crossbar-thumb", "bp-crossbar-column")
        } else if dock {
            ("bp-dock-tile", "bp-dock-tile-ix", "bp-dock-strip")
        } else {
            ("bp-showcase-icon", "bp-showcase-tile", "bp-showcase-icons")
        };
        let layer = div()
            .id(strip_id)
            .relative()
            .w_full()
            .h(rems(strip_h))
            .flex_none()
            .overflow_hidden();
        if games.is_empty() {
            return layer
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        // The Dock tracks the selected centre, including both endpoints. In
        // Showcase only automatic landscape icons contract to a square.
        let folded = !depth
            && self.look.theme().covers.shape == CoverShape::Auto
            && eff_shape == CoverShape::Landscape;
        let rest = if folded { tile_h } else { tile_w };
        let slot = rest * scale + gap;
        let shown = ((m.width - 2.0 * m.gutter + gap) / slot).floor().max(1.0) as usize;
        let start = strip_start(col, games.len(), shown.saturating_sub(1).max(1));
        let range = if depth {
            let span = if axis { strip_h * 0.56 } else { m.width * 0.5 };
            let step = if axis { tile_h } else { tile_w * scale };
            let reach = (span / (step * 0.56 + gap)).ceil() as usize + 1;
            col.saturating_sub(reach)..(col + reach + 1).min(games.len())
        } else {
            strip_range(start, games.len(), shown, 2)
        };
        let first = range.start;
        let games_focused = self.home_focus == HomeFocus::Games && self.overlay.is_none();
        let theater_dim = self.theater_dim_active(cx);

        let tiles: Vec<AnyElement> = range
            .filter_map(|ix| {
                let g = games.get(ix)?;
                let is_focused = games_focused && ix == col;
                // Request only the final size, never intermediate spring sizes.
                let (w, h) = if depth || is_focused {
                    (tile_w * scale, tile_h * scale)
                } else {
                    (rest, tile_h)
                };
                let key = g.id().key();
                let slot_id = CoverSlot::Shelf {
                    row: row_ix,
                    col: ix,
                };
                let id = SharedString::from(format!("{prefix}-{row_ix}-{key}"));
                let inline_video = (dock && is_focused)
                    .then(|| self.preview_frame_for(&g.id(), cx))
                    .flatten()
                    .filter(|frame| !self.backdrop_handles_frame(frame));

                let card = self
                    .cover_art_box(g, eff_shape, (w, h, c.radius_lg), c, window, cx)
                    .id(id)
                    .debug_selector(move || format!("{selector}-{ix}"))
                    .aria_selected(is_focused)
                    .role(Role::Button)
                    .aria_label(SharedString::from(g.title.clone()))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if is_focused {
                        c.ring
                    } else {
                        c.foreground.opacity(0.14)
                    })
                    .when(is_focused, |d| {
                        d.shadow(vec![drop_shadow(c.ring.opacity(0.55), 8., 28., 0.)])
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_cover(slot_id, e.click_count(), cx);
                        this.focus.focus(window, cx);
                    }))
                    .children(inline_video.map(|frame| {
                        img(frame)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .bg(c.background)
                            .rounded(c.radius_lg)
                            .object_fit(ObjectFit::Contain)
                    }));
                if depth {
                    let dim = theater_dim && !is_focused;
                    let delta = ix as f32 - col as f32;
                    let spring =
                        SpringAnimation::new(composition::travel(self.look.layout())).to(delta);
                    let face = div().absolute().child(card.size_full()).with_spring(
                        SharedString::from(format!("{prefix}-depth-{row_ix}-{key}")),
                        spring,
                        move |d, v| {
                            let (p, z) = projection(v, if axis { h } else { w }, gap);
                            let (x, y) = if axis {
                                (Self::axis_width(m) * 0.5, strip_h * 0.5 + p)
                            } else {
                                (m.width * 0.5 + p, strip_h * 0.5 + (1. - z) * h * 0.22)
                            };
                            let opacity = if dim {
                                THEATER_TILE_OPACITY
                            } else {
                                (1. - 0.25 * v.abs()).max(0.40)
                            };
                            d.left(rems(x - w * z * 0.5))
                                .top(rems(y - h * z * 0.5))
                                .w(rems(w * z))
                                .h(rems(h * z))
                                .opacity(opacity)
                        },
                    );
                    return Some(face.into_any_element());
                }
                let card = card.with_spring(
                    SharedString::from(format!("{prefix}-size-{row_ix}-{key}")),
                    composition::emphasis(self.look.layout(), is_focused),
                    move |el, f| {
                        let z = 1.0 + (scale - 1.0) * f;
                        el.w(rems(rest + (tile_w * scale - rest) * f))
                            .h(rems(tile_h * z))
                            .opacity(0.78 + 0.22 * f)
                    },
                );
                let cell = div()
                    .relative()
                    .flex_shrink_0()
                    .when(!folded, |d| d.w(rems(slot)))
                    .when(folded, |d| d.px(rems((slot - rest) * 0.5)))
                    .h(rems(strip_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(is_focused, |d| d.child(composition::spot(c)))
                    .child(card);
                Some(theater_fade(
                    cell,
                    theater_dim && !is_focused,
                    THEATER_TILE_OPACITY,
                    SharedString::from(format!("{prefix}-dim-{row_ix}-{key}")),
                    cx,
                ))
            })
            .collect();

        if depth {
            return layer.children(tiles).into_any_element();
        }
        layer
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(tiles)
                    .with_spring(
                        SharedString::from(format!("{prefix}-scroll-{row_ix}")),
                        SpringAnimation::new(composition::travel(self.look.layout()))
                            .to(start as f32),
                        move |el, v: f32| {
                            let gutter = m.gutter - (slot - rest) * 0.5;
                            el.left(rems(gutter + (first as f32 - v) * slot))
                        },
                    ),
            )
            .into_any_element()
    }

    pub(super) fn trophy_status(
        &self,
        label: SharedString,
        cx: &gpui_kit::App,
    ) -> (Option<Trophy>, SharedString) {
        let Some(g) = self.tab_game() else {
            return (None, label);
        };
        let b = irori_ui::backend(cx);
        let cached = b.cached_achievement_index();
        let (state, caption) = irori_ui_bigpicture::console_nav::trophy_caption(
            label,
            cached.games.get(g.key_str().as_str()),
            self.empty_achievements
                .as_ref()
                .is_some_and(|id| g.id() == *id),
            !b.is_online() || b.working_offline(),
        );
        (Some(state), caption)
    }

    fn render_dock_actions(
        &mut self,
        c: Colors,
        theater_dim: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_ix = match self.home_focus {
            HomeFocus::DockBar(ix) if self.overlay.is_none() => Some(ix),
            _ => None,
        };
        let game = self.tab_game().map(AsRef::as_ref);
        let mut hint = None;
        let buttons = DockAction::ALL.into_iter().enumerate().map(|(ix, action)| {
            let (icon, mut label) = action.presentation(game);
            let trophy = if action == DockAction::Achievements {
                let (t, caption) = self.trophy_status(label, cx);
                label = caption;
                t
            } else {
                None
            };
            if active_ix == Some(ix) {
                hint = Some(label.clone());
            }
            dock_button(
                ix,
                icon,
                label,
                trophy,
                active_ix == Some(ix),
                c,
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.activate_dock_action(ix, window, cx);
                    this.focus.focus(window, cx);
                }),
            )
        });
        let bar = irori_ui_bigpicture::console_nav::dock_bar(buttons, active_ix.is_some(), c);
        // Same frame, same wording for tooltip, accessibility and footer.
        self.frame_dock_label = hint;
        theater_fade(
            bar,
            theater_dim && active_ix.is_none(),
            THEATER_CHROME_OPACITY,
            "bp-dock-bar-theater",
            cx,
        )
    }
}
