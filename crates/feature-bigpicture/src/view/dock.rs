//! Home's Dock layout: a centered horizontal strip of large rounded square
//! tiles with a prominent accent ring and a centered circular action dock
//! below (`Library`, `Media Hub`, `Quick Access`, `Appearance`, `Power`),
//! reachable via `Down` from the strip. Widescreen video previews play in the
//! backdrop with Theater Dim; non-widescreen retro clips play directly inside
//! the focused square tile frame without overlapping neighbors.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, rems,
};
use irori_ui::i18n::t;

use super::ambient::{THEATER_CHROME_OPACITY, THEATER_TILE_OPACITY, theater_fade};
use super::home::SCROLL_SPRING;
use super::tile::{CoverSlot, drop_shadow};
use super::{BigPictureView, Colors, HomeFocus, Tab};
use crate::layout::{Metrics, strip_range, strip_start};
use crate::theme::CoverShape;

const DOCK_GAP: f32 = 1.1;
const DOCK_FOCUS_SCALE: f32 = 1.2;

/// Circular bottom-dock actions in the Dock Home layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DockAction {
    Library,
    MediaHub,
    QuickAccess,
    Appearance,
    Power,
}

impl DockAction {
    pub(crate) const ALL: [Self; 5] = [
        Self::Library,
        Self::MediaHub,
        Self::QuickAccess,
        Self::Appearance,
        Self::Power,
    ];

    fn icon(self) -> IconName {
        match self {
            Self::Library => IconName::LayoutGrid,
            Self::MediaHub => IconName::Images,
            Self::QuickAccess => IconName::SlidersHorizontal,
            Self::Appearance => IconName::Palette,
            Self::Power => IconName::Power,
        }
    }

    fn label(self) -> SharedString {
        t(match self {
            Self::Library => "bigpicture.dock.library",
            Self::MediaHub => "bigpicture.dock.media",
            Self::QuickAccess => "bigpicture.dock.quick_access",
            Self::Appearance => "bigpicture.dock.appearance",
            Self::Power => "bigpicture.dock.power",
        })
    }
}

pub(super) struct FocusStripSpec {
    pub row_ix: usize,
    pub col: usize,
    pub eff_shape: CoverShape,
    pub tile_w: f32,
    pub tile_h: f32,
    pub strip_h: f32,
    pub focus_scale: f32,
    pub gap: f32,
    pub id_prefix: &'static str,
    pub debug_prefix: &'static str,
    pub strip_id: &'static str,
    pub inline_video: bool,
    pub center_empty: bool,
}

impl BigPictureView {
    pub(super) fn render_focus_strip(
        &self,
        spec: FocusStripSpec,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let games = self.home_games(spec.row_ix);
        if games.is_empty() {
            return h_flex()
                .w_full()
                .h(rems(spec.strip_h))
                .when(spec.center_empty, |d| d.justify_center())
                .when(!spec.center_empty, |d| d.px(rems(m.gutter)))
                .items_center()
                .text_base()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.library.empty"))
                .into_any_element();
        }
        let slot = spec.tile_w * spec.focus_scale + spec.gap;
        let shown = ((m.width - 2.0 * m.gutter + spec.gap) / slot)
            .floor()
            .max(1.0) as usize;
        let start = strip_start(spec.col, games.len(), shown);
        let range = strip_range(start, games.len(), shown, 2);
        let first = range.start;
        let games_focused = self.home_focus == HomeFocus::Games && self.overlay.is_none();
        let theater_dim = self.theater_dim_active(cx);
        let row_ix = spec.row_ix;
        let shadow = if spec.inline_video {
            drop_shadow(c.ring.opacity(0.55), 8., 28., 0.)
        } else {
            drop_shadow(c.ring.opacity(0.45), 6., 24., 0.)
        };

        let tiles: Vec<AnyElement> = range
            .map(|ix| {
                let g = games[ix].clone();
                let is_focused = games_focused && ix == spec.col;
                let scale = if is_focused { spec.focus_scale } else { 1.0 };
                let (w, h) = (spec.tile_w * scale, spec.tile_h * scale);
                let key = g.id().key();
                let dbg_pfx = spec.debug_prefix;
                let mut card = self
                    .cover_art_box(&g, spec.eff_shape, (w, h, c.radius_lg), c, window, cx)
                    .id(SharedString::from(format!(
                        "{}-{row_ix}-{key}",
                        spec.id_prefix
                    )))
                    .debug_selector(move || format!("{dbg_pfx}-{ix}"))
                    .relative()
                    .role(Role::Button)
                    .aria_label(SharedString::from(g.title.clone()))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if is_focused {
                        c.ring
                    } else {
                        c.foreground.opacity(0.14)
                    })
                    .when(is_focused, |d| d.shadow(vec![shadow.clone()]))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.click_cover(
                            CoverSlot::Shelf {
                                row: row_ix,
                                col: ix,
                            },
                            e.click_count(),
                            cx,
                        );
                        this.focus.focus(window, cx);
                    }));
                if spec.inline_video
                    && is_focused
                    && let Some(frame) = self
                        .preview_frame_for(&g.id(), cx)
                        .filter(|frame| !self.backdrop_handles_frame(frame))
                {
                    card = card.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(c.background.opacity(0.85))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(frame)
                                    .size_full()
                                    .rounded(c.radius_lg)
                                    .object_fit(ObjectFit::Contain),
                            ),
                    );
                }
                let cell = div()
                    .flex_shrink_0()
                    .w(rems(slot))
                    .h(rems(spec.strip_h))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card);
                theater_fade(
                    cell,
                    theater_dim && !is_focused,
                    THEATER_TILE_OPACITY,
                    SharedString::from(format!("{}-dim-{row_ix}-{key}", spec.id_prefix)),
                    cx,
                )
            })
            .collect();

        div()
            .id(spec.strip_id)
            .w_full()
            .h(rems(spec.strip_h))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(tiles)
                    .with_spring(
                        SharedString::from(format!("{}-scroll-{row_ix}", spec.id_prefix)),
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| {
                            let gutter = m.gutter - (slot - spec.tile_w) / 2.0;
                            el.left(rems(gutter + (first as f32 - v) * slot))
                        },
                    ),
            )
            .into_any_element()
    }

    pub(super) fn activate_dock_action(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = DockAction::ALL[ix.min(DockAction::ALL.len() - 1)];
        self.home_focus = HomeFocus::Games;
        match action {
            DockAction::Library => self.set_tab(Tab::Library, cx),
            DockAction::MediaHub => self.open_media_activity(cx),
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
            let state = Self::game_state(g, cx);
            let facts = Self::meta_line(g, state, true, cx);
            v_flex()
                .w_full()
                .items_center()
                .gap_1()
                .px(rems(m.gutter))
                .child(
                    div()
                        .max_w(rems(m.width * 0.72))
                        .truncate()
                        .text_2xl()
                        .font_bold()
                        .text_color(c.foreground)
                        .child(SharedString::from(g.title.clone())),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(c.foreground.opacity(0.76))
                        .child(facts),
                )
        });
        let header_el = self.theater_chrome(
            div()
                .w_full()
                .min_h(rems(3.75))
                .flex()
                .items_end()
                .justify_center()
                .when_some(header, |d, el| d.child(el)),
            "bp-dock-header-theater",
            cx,
        );

        let strip = self.render_dock_strip(row_ix, col, c, m, window, cx);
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
                    .gap_4()
                    .child(header_el)
                    .child(strip),
            )
            .when(osk_h == 0.0, |d| d.child(dock_bar))
            .into_any_element()
    }

    fn render_dock_strip(
        &self,
        row_ix: usize,
        col: usize,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = self.look.theme().covers.shape;
        let (eff_shape, ratio) =
            self.resolve_row_cover_shape(row_ix, shape, CoverShape::Square, cx);
        let (tile_w, tile_h, strip_h) = m.dock_tile(ratio, DOCK_FOCUS_SCALE, DOCK_GAP);
        self.render_focus_strip(
            FocusStripSpec {
                row_ix,
                col,
                eff_shape,
                tile_w,
                tile_h,
                strip_h,
                focus_scale: DOCK_FOCUS_SCALE,
                gap: DOCK_GAP,
                id_prefix: "bp-dock-tile",
                debug_prefix: "bp-dock-tile-ix",
                strip_id: "bp-dock-strip",
                inline_video: true,
                center_empty: true,
            },
            c,
            m,
            window,
            cx,
        )
    }

    fn render_dock_actions(
        &self,
        c: Colors,
        theater_dim: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_ix = match self.home_focus {
            HomeFocus::DockBar(ix) if self.overlay.is_none() => Some(ix),
            _ => None,
        };
        let buttons: Vec<AnyElement> = DockAction::ALL
            .into_iter()
            .enumerate()
            .map(|(ix, action)| {
                let focused = active_ix == Some(ix);
                let label = action.label();
                v_flex()
                    .id(("bp-dock-action", ix))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .cursor_pointer()
                    .items_center()
                    .gap_1()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.activate_dock_action(ix, window, cx);
                        this.focus.focus(window, cx);
                    }))
                    .child(
                        div()
                            .w(rems(3.1))
                            .h(rems(3.1))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_2()
                            .bg(if focused {
                                c.ring
                            } else {
                                c.foreground.opacity(0.11)
                            })
                            .border_color(if focused {
                                c.foreground.opacity(0.85)
                            } else {
                                c.foreground.opacity(0.18)
                            })
                            .child(Icon::new(action.icon()).small().text_color(if focused {
                                c.background
                            } else {
                                c.foreground
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(if focused {
                                c.foreground
                            } else {
                                c.foreground.opacity(0.68)
                            })
                            .child(label),
                    )
                    .into_any_element()
            })
            .collect();

        let bar = h_flex()
            .w_full()
            .pb_3()
            .justify_center()
            .items_center()
            .gap_5()
            .children(buttons);
        theater_fade(
            bar,
            theater_dim && active_ix.is_none(),
            THEATER_CHROME_OPACITY,
            "bp-dock-bar-theater",
            cx,
        )
    }
}
