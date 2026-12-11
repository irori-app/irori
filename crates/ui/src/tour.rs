//! The guided tour ("Show me around"): a few steps over the main window,
//! each lighting up one part of it with a word on what it does. Started only
//! from Help (Settings → About, the Getting started hub, the palette), never
//! on its own; Escape skips it, and arrows, Enter and a controller move
//! through it.
//!
//! Steps point at parts by a stable anchor id, not by position: the part
//! carries [`mark`], an empty canvas that notes where the part was drawn
//! while a tour runs (nothing is noted otherwise). A part the window
//! doesn't show (a narrow window hides the sidebar) leaves its step without
//! a light, and the card says what it would have shown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, TITLE_BAR_HEIGHT, h_flex, v_flex,
    window_paddings,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Edges, ElementId, Entity, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    Render, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px, rems,
};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use crate::i18n::{t, t_args};
use crate::nav::{Route, navigate};
use crate::surface::{
    elevation_shadow, hairline_color, hairline_strong, icon_halo, specular_color,
};
use crate::theme::reduce_transparency;

/// Anchor ids the parts of the window carry; never change one a step uses.
pub mod anchors {
    pub const SIDEBAR: &str = "tour.sidebar";
    pub const LIBRARY_HEADER: &str = "tour.library_header";
    pub const LIBRARY_GAMES: &str = "tour.library_games";
    pub const PALETTE: &str = "tour.palette";
    pub const BIG_PICTURE: &str = "tour.big_picture";
}

/// One step: the part it lights, its icon, and what it says (translation keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub anchor: &'static str,
    pub icon: IconName,
    pub title: &'static str,
    pub body: &'static str,
}

/// The tour, in order. Every step's part is on the library's page.
pub const STEPS: [Step; 5] = [
    Step {
        anchor: anchors::SIDEBAR,
        icon: IconName::PanelLeft,
        title: "ui.tour.sidebar.title",
        body: "ui.tour.sidebar.body",
    },
    Step {
        anchor: anchors::LIBRARY_HEADER,
        icon: IconName::SlidersHorizontal,
        title: "ui.tour.header.title",
        body: "ui.tour.header.body",
    },
    Step {
        anchor: anchors::LIBRARY_GAMES,
        icon: IconName::Gamepad2,
        title: "ui.tour.games.title",
        body: "ui.tour.games.body",
    },
    Step {
        anchor: anchors::PALETTE,
        icon: IconName::Search,
        title: "ui.tour.palette.title",
        body: "ui.tour.palette.body",
    },
    Step {
        anchor: anchors::BIG_PICTURE,
        icon: IconName::Tv,
        title: "ui.tour.big_picture.title",
        body: "ui.tour.big_picture.body",
    },
];

/// Whether a tour runs: anchors note where they were drawn only then.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Where each anchor was last drawn, in shell-local coordinates
/// (`window_paddings` subtracted from the window coordinates `canvas` reports).
static PLACES: Lazy<Mutex<HashMap<&'static str, Bounds<Pixels>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Convert window/surface coordinates into coordinates local to `AppShell`,
/// which already sits inside `gpui_kit::component::window_paddings`. Keeping
/// raw window coordinates shifts highlights and dim bands twice on unmaximized
/// Linux windows with client-side shadow paddings.
pub(crate) fn to_shell_bounds(bounds: Bounds<Pixels>, paddings: Edges<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(
            bounds.origin.x - paddings.left,
            bounds.origin.y - paddings.top,
        ),
        bounds.size,
    )
}

/// Top offset where the pointer-blocking scrim starts: below the desktop title
/// bar so window dragging and minimize/maximize/close remain usable during the
/// tour.
pub(crate) fn occlude_top_for_route(route: &Route) -> Pixels {
    if matches!(route, Route::BigPicture) {
        px(0.)
    } else {
        TITLE_BAR_HEIGHT
    }
}

/// Mark the element this is a child of as the anchor `id`: an empty canvas
/// filling it that notes its bounds while a tour runs. Put it last among
/// the element's children; the element needs no other change.
pub fn mark(id: &'static str) -> AnyElement {
    canvas(
        move |bounds, window, _| {
            if ACTIVE.load(Ordering::Relaxed) {
                let local = to_shell_bounds(bounds, window_paddings(window));
                PLACES.lock().insert(id, local);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// Where the card sits beside a lit part: below it when there is room,
/// else above it, else over the window's middle; kept inside `window`.
pub fn card_origin(
    target: Option<Bounds<Pixels>>,
    card: gpui_kit::Size<Pixels>,
    window: Bounds<Pixels>,
    gap: Pixels,
) -> gpui_kit::Point<Pixels> {
    let clamp_x = |x: Pixels| {
        x.max(window.origin.x + gap)
            .min(window.origin.x + window.size.width - card.width - gap)
    };
    let middle = point(
        window.origin.x + (window.size.width - card.width) / 2.,
        window.origin.y + (window.size.height - card.height) / 2.,
    );
    let Some(target) = target else {
        return middle;
    };
    let bottom = window.origin.y + window.size.height;
    let below = target.origin.y + target.size.height + gap;
    let above = target.origin.y - gap - card.height;
    let right = target.origin.x + target.size.width + gap;
    if below + card.height <= bottom - gap {
        point(clamp_x(target.origin.x), below)
    } else if above >= window.origin.y + gap {
        point(clamp_x(target.origin.x), above)
    } else if right + card.width <= window.origin.x + window.size.width - gap {
        // A tall part (the sidebar): beside it, near its top.
        let y = (target.origin.y + gap)
            .min(bottom - card.height - gap)
            .max(window.origin.y + gap);
        point(right, y)
    } else {
        middle
    }
}

/// Maximum frames to re-probe when an anchor has not painted yet (such as
/// immediately after switching routes). Capping prevents an unbounded repaint
/// loop if a region is legitimately hidden in a narrow window.
const MAX_PROBE_FRAMES: u8 = 3;

fn should_retry_probe(found: bool, probe_frames: u8) -> bool {
    !found && probe_frames < MAX_PROBE_FRAMES
}

/// The running tour.
pub struct Tour {
    step: Option<usize>,
    probe_frames: u8,
    focus: FocusHandle,
}

struct TourHandle(Entity<Tour>);
impl gpui_kit::Global for TourHandle {}

/// The tour's entity, made on first use.
pub fn tour(cx: &mut App) -> Entity<Tour> {
    if let Some(h) = cx.try_global::<TourHandle>() {
        return h.0.clone();
    }
    let entity = cx.new(|cx| Tour {
        step: None,
        probe_frames: 0,
        focus: cx.focus_handle(),
    });
    cx.set_global(TourHandle(entity.clone()));
    entity
}

/// Start the tour on the library's page, from its first step.
pub fn start(window: &mut Window, cx: &mut App) {
    navigate(Route::Library, cx);
    PLACES.lock().clear();
    ACTIVE.store(true, Ordering::Relaxed);
    let entity = tour(cx);
    entity.update(cx, |tour, cx| {
        tour.step = Some(0);
        tour.probe_frames = 0;
        cx.notify();
    });
    let focus = entity.read(cx).focus.clone();
    window.focus(&focus, cx);
    // The anchors note their places as the next frame draws them.
    window.refresh();
}

/// Whether a tour runs.
pub fn running(cx: &App) -> bool {
    cx.try_global::<TourHandle>()
        .is_some_and(|h| h.0.read(cx).step.is_some())
}

impl Tour {
    fn go(&mut self, to: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.step = to.filter(|s| *s < STEPS.len());
        self.probe_frames = 0;
        if self.step.is_none() {
            ACTIVE.store(false, Ordering::Relaxed);
            PLACES.lock().clear();
        }
        window.refresh();
        cx.notify();
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.step.map(|s| s + 1);
        self.go(next, window, cx);
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.step.map(|s| s.saturating_sub(1));
        self.go(back, window, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.go(None, window, cx),
            "enter" | "right" | "down" | "space" => self.next(window, cx),
            "left" | "up" => self.back(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Focusable for Tour {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Tour {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(index) = self.step else {
            return div().into_any_element();
        };
        let Some(&step) = STEPS.get(index) else {
            return div().into_any_element();
        };
        let paddings = window_paddings(window);
        let area = to_shell_bounds(crate::style::visible_bounds(window), paddings);
        let target = PLACES.lock().get(step.anchor).copied();
        let occlude_top = occlude_top_for_route(crate::nav::navigator(cx).read(cx).current());
        let theme = cx.theme();
        let dim = crate::theme::dim_colour(cx);
        let rem = window.rem_size();
        let card_size = gpui_kit::size(rem * 22., rem * 10.5);
        let card_area = Bounds::new(
            point(area.origin.x, area.origin.y + occlude_top),
            gpui_kit::size(
                area.size.width,
                (area.size.height - occlude_top).max(px(0.)),
            ),
        );
        let origin = card_origin(target, card_size, card_area, rem);
        let last = index + 1 == STEPS.len();
        let solid = reduce_transparency(cx);
        let is_dark = theme.mode.is_dark();
        let card_bg = if solid {
            theme.popover
        } else {
            theme.popover.opacity(if is_dark { 0.95 } else { 0.98 })
        };
        let card_fg = theme.popover_foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let dot_track_bg = theme.secondary.opacity(0.75);
        let dot_idle_bg = muted.opacity(0.42);
        let card_border = hairline_strong(cx);
        let dot_border = hairline_color(cx);
        let specular = specular_color(cx);
        let shadow = elevation_shadow(cx);
        let progress_label = t_args(
            "ui.tour.progress",
            &[
                ("step", &(index + 1).to_string()),
                ("total", &STEPS.len().to_string()),
            ],
        );

        // The dim around the lit part, as four bands; all of it without one.
        let band = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| {
            div()
                .absolute()
                .left(x)
                .top(y)
                .w(w.max(px(0.)))
                .h(h.max(px(0.)))
                .bg(dim)
        };
        let (ax, ay) = (area.origin.x, area.origin.y);
        let (aw, ah) = (area.size.width, area.size.height);
        let bands: Vec<AnyElement> = match target {
            Some(b) => {
                let pad = rem * 0.25;
                let x0 = (b.origin.x - pad).max(ax);
                let y0 = (b.origin.y - pad).max(ay);
                let x1 = (b.origin.x + b.size.width + pad).min(ax + aw);
                let y1 = (b.origin.y + b.size.height + pad).min(ay + ah);
                vec![
                    band(ax, ay, aw, y0 - ay).into_any_element(),
                    band(ax, y1, aw, ay + ah - y1).into_any_element(),
                    band(ax, y0, x0 - ax, y1 - y0).into_any_element(),
                    band(x1, y0, ax + aw - x1, y1 - y0).into_any_element(),
                    div()
                        .debug_selector(|| "tour-highlight".into())
                        .absolute()
                        .left(x0)
                        .top(y0)
                        .w((x1 - x0).max(px(0.)))
                        .h((y1 - y0).max(px(0.)))
                        .rounded(theme.radius_lg)
                        .border_2()
                        .border_color(theme.ring)
                        .into_any_element(),
                ]
            }
            None => vec![band(ax, ay, aw, ah).into_any_element()],
        };

        let dots = h_flex()
            .id("tour-dots")
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_full()
            .bg(dot_track_bg)
            .border_1()
            .border_color(dot_border)
            .tooltip(move |window, cx| crate::tooltip::plain(progress_label.clone(), window, cx))
            .children((0..STEPS.len()).map(|step_ix| {
                let active = step_ix == index;
                div()
                    .id(ElementId::Name(format!("tour-dot-{step_ix}").into()))
                    .h(rems(0.34))
                    .w(if active { rems(0.95) } else { rems(0.34) })
                    .rounded_full()
                    .bg(if active { primary } else { dot_idle_bg })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go(Some(step_ix), window, cx);
                    }))
            }));

        let card = v_flex()
            .id("tour-card")
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .w(card_size.width)
            .overflow_hidden()
            .gap_2p5()
            .p_4()
            .rounded(rems(0.95))
            .bg(card_bg)
            .text_color(card_fg)
            .border_1()
            .border_color(card_border)
            .shadow(shadow)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(rems(0.9))
                    .right(rems(0.9))
                    .h(px(1.))
                    .bg(specular),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(icon_halo(step.icon, primary, rems(1.65), cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t(step.title)),
                            ),
                    )
                    .child(dots),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .whitespace_normal()
                    .child(t(step.body)),
            )
            .when(target.is_none(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.tour.not_shown")),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .items_center()
                    .child(
                        Button::new("tour-skip")
                            .ghost()
                            .small()
                            .rounded_full()
                            .label(t("ui.tour.skip"))
                            .on_click(cx.listener(|this, _, window, cx| this.go(None, window, cx))),
                    )
                    .child(div().flex_1())
                    .when(index > 0, |el| {
                        el.child(
                            Button::new("tour-back")
                                .outline()
                                .small()
                                .rounded_full()
                                .label(t("ui.tour.back"))
                                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                        )
                    })
                    .child(
                        Button::new("tour-next")
                            .primary()
                            .small()
                            .rounded_full()
                            .label(if last {
                                t("ui.tour.done")
                            } else {
                                t("ui.tour.next")
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
                    ),
            );

        // Until the part is drawn once, look again for a few frames without
        // spinning forever when a region is genuinely absent.
        if should_retry_probe(target.is_some(), self.probe_frames) {
            self.probe_frames += 1;
            window.request_animation_frame();
        }
        div()
            .id("tour")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Tour")
            .on_key_down(cx.listener(Self::on_key))
            // Keep pointer clicks off the window body while leaving the title
            // bar (drag, minimize, maximize, close) responsive.
            .child(
                div()
                    .id("tour-occlude")
                    .debug_selector(|| "tour-occlude".into())
                    .absolute()
                    .top(occlude_top)
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .occlude(),
            )
            .children(bands)
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{bounds, size};

    fn window() -> Bounds<Pixels> {
        bounds(point(px(20.), px(20.)), size(px(1000.), px(700.)))
    }

    #[test]
    fn the_card_sits_below_above_or_beside_its_part() {
        let card = size(px(300.), px(150.));
        let gap = px(16.);
        // Room below: under the part, at its left edge.
        let header = bounds(point(px(300.), px(60.)), size(px(600.), px(50.)));
        assert_eq!(
            card_origin(Some(header), card, window(), gap),
            point(px(300.), px(126.))
        );
        // No room below: above it.
        let footer = bounds(point(px(300.), px(600.)), size(px(600.), px(80.)));
        assert_eq!(
            card_origin(Some(footer), card, window(), gap),
            point(px(300.), px(434.))
        );
        // A part as tall as the window: beside it.
        let sidebar = bounds(point(px(20.), px(20.)), size(px(200.), px(700.)));
        assert_eq!(
            card_origin(Some(sidebar), card, window(), gap),
            point(px(236.), px(36.))
        );
        // Kept inside the window on the right.
        let corner = bounds(point(px(950.), px(60.)), size(px(60.), px(30.)));
        assert_eq!(
            card_origin(Some(corner), card, window(), gap).x,
            px(20. + 1000. - 300. - 16.)
        );
        // No part: the window's middle.
        assert_eq!(
            card_origin(None, card, window(), gap),
            point(px(370.), px(295.))
        );
    }

    #[test]
    fn every_step_has_its_own_part() {
        let mut anchors: Vec<&str> = STEPS.iter().map(|s| s.anchor).collect();
        anchors.sort_unstable();
        anchors.dedup();
        assert_eq!(anchors.len(), STEPS.len());
    }

    #[test]
    fn probe_retries_are_bounded() {
        assert!(should_retry_probe(false, 0));
        assert!(should_retry_probe(false, MAX_PROBE_FRAMES - 1));
        assert!(!should_retry_probe(false, MAX_PROBE_FRAMES));
        assert!(!should_retry_probe(true, 0));
    }

    #[test]
    fn shell_bounds_subtracts_non_zero_window_paddings() {
        // Unmaximized Linux window with 20px client-side shadow paddings on all sides:
        // a sidebar drawn at shell-local (0, 34) reports window coordinates (20, 54).
        let paddings = Edges::all(px(20.));
        let window_area = bounds(point(px(20.), px(20.)), size(px(1400.), px(860.)));
        let sidebar_window = bounds(point(px(20.), px(54.)), size(px(240.), px(826.)));

        let shell_area = to_shell_bounds(window_area, paddings);
        let sidebar_shell = to_shell_bounds(sidebar_window, paddings);

        assert_eq!(
            shell_area,
            bounds(point(px(0.), px(0.)), size(px(1400.), px(860.)))
        );
        assert_eq!(
            sidebar_shell,
            bounds(point(px(0.), px(34.)), size(px(240.), px(826.)))
        );

        // Card placement inside shell coordinates must sit right beside the sidebar
        // without adding the 20px shadow padding a second time.
        let origin = card_origin(
            Some(sidebar_shell),
            size(px(300.), px(150.)),
            shell_area,
            px(16.),
        );
        assert_eq!(origin, point(px(256.), px(50.)));

        // Asymmetric paddings (e.g., tiled against the right edge with shadow only on the left).
        let right_tiled = Edges {
            top: px(0.),
            bottom: px(0.),
            left: px(20.),
            right: px(0.),
        };
        assert_eq!(
            to_shell_bounds(
                bounds(point(px(20.), px(34.)), size(px(240.), px(800.))),
                right_tiled,
            ),
            bounds(point(px(0.), px(34.)), size(px(240.), px(800.)))
        );

        // Zero paddings (maximized, server decorations, macOS, Windows): unchanged.
        let plain = bounds(point(px(12.), px(40.)), size(px(200.), px(600.)));
        assert_eq!(to_shell_bounds(plain, Edges::all(px(0.))), plain);
    }

    #[test]
    fn occlude_starts_below_title_bar_on_desktop() {
        assert_eq!(occlude_top_for_route(&Route::Library), TITLE_BAR_HEIGHT);
        assert!(occlude_top_for_route(&Route::Library) > px(0.));
        assert_eq!(occlude_top_for_route(&Route::BigPicture), px(0.));
    }
}
