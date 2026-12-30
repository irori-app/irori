//! A bounded desktop shelf. One state per visible shelf, no background timer.
//! Perspective uses clipped slices of a single cached atlas entry.
use crate::host::GameInfo;
use crate::host::settings::CoverShape;
use crate::host::{
    art::{self, Art, LruImageCache},
    components::GameCover,
    i18n::t,
    nav::{Route, navigate},
    pack_theme::scene,
    style::KeyboardFocusable as _,
};
use gpui_kit::{
    AnyElement, AnyImageCache, App, Bounds, Context, Corners, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, Resource, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas,
    component::{ActiveTheme as _, StyledExt as _, h_flex},
    div, point, px, rems, size,
};
use irori_packs::scenes::templates::stage::{Event, Orbit, Pose};
use std::{sync::Arc, time::Instant};

#[derive(Default)]
struct Cursor {
    index: usize,
    mode: String,
    start: Option<(Instant, i32, String)>,
}

impl Cursor {
    fn change(&mut self, spec: &Orbit, n: usize, event: Event, delta: i32, motion: bool) {
        if n == 0 {
            return;
        }
        self.index = (self.index as i32 + delta).rem_euclid(n as i32) as usize;
        let current = if spec.states.contains_key(&self.mode) {
            &self.mode
        } else {
            &spec.initial
        };
        let next = spec
            .states
            .get(current)
            .and_then(|pose| pose.on.get(&event))
            .unwrap_or(current)
            .clone();
        self.start =
            (motion && !spec.steps.is_empty()).then(|| (Instant::now(), delta, current.clone()));
        self.mode = next;
    }
}

#[derive(IntoElement)]
struct Shelf {
    spec: Arc<Orbit>,
    games: Vec<Arc<GameInfo>>,
    size: (f32, f32),
    motion: bool,
    cache: AnyImageCache,
    link: Option<crate::host::hooks::addons::OrbitLink>,
}

pub fn render(
    spec: &Orbit,
    games: &[Arc<GameInfo>],
    size: (f32, f32),
    motion: bool,
    cache: Entity<LruImageCache>,
    link: Option<crate::host::hooks::addons::OrbitLink>,
) -> AnyElement {
    Shelf {
        spec: Arc::new(spec.clone()),
        games: games
            .iter()
            .take(crate::host::pack_theme::library::LIMIT)
            .cloned()
            .collect(),
        size,
        motion,
        cache: cache.into(),
        link,
    }
    .into_any_element()
}

const RADIUS_REM: f32 = 0.5;

fn projected(
    game: &Arc<GameInfo>,
    w: f32,
    h: f32,
    tilt: f32,
    cache: &AnyImageCache,
    win: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let radius = (win.rem_size() * RADIUS_REM - px(1.)).max(Pixels::ZERO);
    let media = crate::widgets::images::resolve(cx, "orbit", None);
    use crate::host::settings::widgets::{GameImage, Presentation};
    // A logo slot can be empty on desktop games. Fall through to the same
    // projected banner/cover as Auto, respecting per-card custom artwork.
    let missing_logo = media.source == GameImage::Logo
        && scene::dashboard(cx).is_some_and(|p| p.desk.presentation() == Presentation::Arcade)
        && (game.art_logo.as_deref().is_none_or(str::is_empty)
            || !crate::host::models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .show_hero_logos);
    if media.source != GameImage::Auto && !missing_logo {
        return crate::widgets::images::render_rounded(game, media, (w, h), radius, cx)
            .size_full()
            .into_any_element();
    }
    let url = game.wide_cover_art().or_else(|| game.cover_art());
    let picture = url.and_then(|url| {
        let store = art::try_art_store(cx)?;
        let Art::Ready(path) = store.update(cx, |s, cx| s.get(url, 512, false, cx)) else {
            return None;
        };
        cache.load(&Resource::Path(path), win, cx)?.ok()
    });
    let Some(image) = picture else {
        return GameCover::new(game.clone())
            .width(rems(w))
            .height(rems(h))
            .radius(radius)
            .shape(CoverShape::Banner)
            .into_any_element();
    };
    tilted(image, tilt, radius)
}

// A flat cover has one slice. A tilted one must keep its internal seams square.
fn slice_corners(i: usize, count: usize, radius: Pixels) -> Corners<Pixels> {
    let left = if i == 0 { radius } else { Pixels::ZERO };
    let right = if i + 1 == count { radius } else { Pixels::ZERO };
    Corners {
        top_left: left,
        bottom_left: left,
        top_right: right,
        bottom_right: right,
    }
}

pub(crate) fn tilted(image: Arc<gpui_kit::RenderImage>, tilt: f32, radius: Pixels) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let count = if tilt.abs() < 0.005 { 1 } else { 32 };
            let width = bounds.size.width;
            let height = bounds.size.height;
            let ratio = image.size(0).width.0 as f32 / (image.size(0).height.0.max(1) as f32);
            let crop_w = width.max(height * ratio);
            let crop_h = crop_w / ratio;
            let x0 = bounds.origin.x + (width - crop_w) * 0.5;
            for i in 0..count {
                let u = i as f32 / count as f32;
                let v = (i + 1) as f32 / count as f32;
                let k = (1. - tilt.abs()) / (1. + tilt * (u + v - 1.));
                let clip = Bounds::new(
                    point(
                        bounds.origin.x + width * u,
                        bounds.origin.y + height * ((1. - k) * 0.5),
                    ),
                    size(width * (v - u), height * k),
                );
                let source = Bounds::new(
                    point(x0, bounds.origin.y + (height - crop_h * k) * 0.5),
                    size(crop_w, crop_h * k),
                );
                if let Err(e) = window.paint_image(
                    clip,
                    source,
                    slice_corners(i, count, radius),
                    image.clone(),
                    0,
                    false,
                ) {
                    tracing::debug!("orbit image unavailable: {e:#}");
                    break;
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

pub(crate) fn positions(
    pose: &Pose,
    from: Option<(&Pose, i32, f32)>,
    n: usize,
    index: usize,
    aspect: f32,
) -> Vec<(usize, i32, [f32; 6])> {
    let count = n.min(usize::from(pose.visible));
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let step = i as i32 - (count as i32 - 1) / 2;
        let at = (index as i32 + step).rem_euclid(n as i32) as usize;
        let mut p = pose.project(step as f32, aspect);
        if let Some((prev, delta, t)) = from {
            let q = step as f32 + delta as f32 * (1. - t);
            let old = prev.project(q, aspect);
            let end = pose.project(q, aspect);
            for ((v, a), b) in p.iter_mut().zip(old).zip(end) {
                *v = a + (b - a) * t.min(1.);
            }
        }
        out.push((at, step, p));
    }
    out.sort_by(|a, b| {
        (a.1 == 0)
            .cmp(&(b.1 == 0))
            .then_with(|| a.2[5].total_cmp(&b.2[5]))
    });
    out
}

fn ticks(accent: gpui_kit::Hsla) -> gpui_kit::Div {
    h_flex()
        .absolute()
        .bottom_1()
        .left_2()
        .right_2()
        .gap_1()
        .children((0..7).map(|i| {
            div()
                .rounded_sm()
                .bg(accent)
                .h(rems(0.16))
                .w(rems(if i == 0 { 2. } else { 0.37 }))
        }))
}

impl RenderOnce for Shelf {
    fn render(self, win: &mut Window, cx: &mut App) -> impl IntoElement {
        let spec = self.spec;
        let n = self.games.len();
        let key = SharedString::from(format!("orbit-{}-{}", spec.node, spec.initial));
        let initial_index = self.link.as_ref().map_or(0, |l| l.0);
        let cursor = win.use_keyed_state(key.clone(), cx, |_, _: &mut Context<Cursor>| Cursor {
            index: initial_index,
            ..Default::default()
        });
        if self.link.is_some() && cursor.read(cx).index != initial_index {
            cursor.update(cx, |s, _| {
                s.index = initial_index;
                s.start = None;
            });
        }
        let motion = self.motion && !scene::safety(win, cx).immediate();
        let state = cursor.read(cx);
        let index = self.link.as_ref().map_or(state.index, |l| l.0) % n.max(1);
        let Some(pose) = spec
            .states
            .get(&state.mode)
            .or_else(|| spec.states.get(&spec.initial))
        else {
            return div().into_any_element();
        };
        let transition = state.start.as_ref().and_then(|(at, d, prev)| {
            let ms = at.elapsed().as_secs_f32() * 1000.;
            if !motion || ms >= spec.duration() as f32 {
                return None;
            }
            win.request_animation_frame();
            Some((spec.states.get(prev)?, *d, spec.sample(ms)))
        });
        let change = {
            let spec = spec.clone();
            move |event, delta, win: &mut Window, cx: &mut App| {
                let next = cursor.update(cx, |s, _| {
                    s.change(&spec, n, event, delta, motion);
                    s.index
                });
                if let Some((_, notify)) = &self.link {
                    notify(next, cx);
                }
                win.refresh();
            }
        };
        let (w, h) = self.size;
        let h = h - 2.25;
        let wheel = change.clone();
        let mut stage = div()
            .relative()
            .w_full()
            .h(rems(h))
            .overflow_hidden()
            .on_scroll_wheel(move |e, win, cx| {
                let d = e.delta.pixel_delta(win.line_height());
                let delta = if d.y.abs() > d.x.abs() { d.y } else { d.x };
                if f32::from(delta).abs() > 0.5 {
                    let left = f32::from(delta) > 0.;
                    wheel(
                        if left { Event::Previous } else { Event::Next },
                        if left { -1 } else { 1 },
                        win,
                        cx,
                    );
                    cx.stop_propagation();
                }
            });
        let arcade = scene::dashboard(cx).is_some_and(|p| {
            p.desk.presentation() == crate::host::settings::widgets::Presentation::Arcade
        });
        let accent = cx.theme().primary;
        for (at, step, [x, y, width, height, tilt, k]) in
            positions(pose, transition, n, index, w / h)
        {
            let Some(game) = self.games.get(at) else {
                continue;
            };
            let (cw, ch) = ((width * w).clamp(2., w), (height * h).clamp(2., h));
            let id = game.id();
            let pick = change.clone();
            let card = div()
                .id(SharedString::from(format!("{key}-{at}")))
                .absolute()
                .left(rems((x * w - cw * 0.5).clamp(0., w - cw)))
                .top(rems((y * h - ch * 0.5).clamp(0., h - ch)))
                .w(rems(cw))
                .h(rems(ch))
                .cursor_pointer()
                .role(gpui_kit::Role::Button)
                .aria_label(game.title.clone())
                .rounded(rems(RADIUS_REM))
                .overflow_hidden()
                .border_1()
                .border_color(if step == 0 {
                    accent
                } else {
                    accent.opacity(0.)
                })
                .opacity(if step == 0 { 1. } else { k.clamp(0.5, 1.) })
                .hover(move |e| e.border_color(accent))
                .child(
                    crate::widgets::images::instance(
                        &spec.node,
                        "orbit",
                        game,
                        (cw, ch),
                        step == 0,
                        cx,
                    )
                    .unwrap_or_else(|| projected(game, cw, ch, tilt, &self.cache, win, cx)),
                )
                .children(
                    (arcade && step == 0 && motion)
                        .then(|| irori_ui_dialogs::trailer::marquee::preview(game.id(), win, cx))
                        .flatten(),
                )
                .children((arcade && step == 0).then(|| ticks(accent)))
                .on_click(move |_, win, cx| {
                    if step == 0 {
                        navigate(Route::Game(id.clone()), cx);
                    } else {
                        pick(
                            if step > 0 {
                                Event::Next
                            } else {
                                Event::Previous
                            },
                            step,
                            win,
                            cx,
                        );
                    }
                });
            stage = stage.child(card);
        }
        let button = |event, delta, symbol: &'static str, label: &'static str| {
            let click = change.clone();
            div()
                .id(SharedString::from(format!("{key}-{event:?}")))
                .keyboard_focusable(cx)
                .role(gpui_kit::Role::Button)
                .aria_label(t(label))
                .cursor_pointer()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .size(rems(2.))
                .bg(accent.opacity(0.10))
                .hover(move |s| s.bg(accent.opacity(0.22)))
                .child(symbol)
                .on_click(move |_, w, cx| click(event, delta, w, cx))
        };
        let mut bar = h_flex().w_full().gap_2().h(rems(2.25)).child(button(
            Event::Previous,
            -1,
            "‹",
            "ui.collections.previous",
        ));
        if pose.on.contains_key(&Event::Toggle) {
            bar = bar.child(button(Event::Toggle, 0, "◫", "library.look.tab.layout"));
        }
        bar = bar
            .child(button(Event::Next, 1, "›", "ui.collections.next"))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} / {n}", index + 1)),
            );
        if let Some(game) = self.games.get(index) {
            let id = game.id();
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("{key}-title")))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .text_sm()
                    .font_semibold()
                    .max_w(rems((w - 12.).max(3.)))
                    .min_w_0()
                    .truncate()
                    .child(game.title.clone())
                    .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx)),
            );
        }
        div()
            .size_full()
            .overflow_hidden()
            .child(stage)
            .child(bar)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
