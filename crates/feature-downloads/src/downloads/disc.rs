//! The featured transfer owns the only moving print. The ring stays upright.
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Context, ElementId, Image, ImageFormat, IntoElement, ObjectFit, ParentElement as _,
    Render, RenderOnce, Styled as _, StyledImage as _, Window, canvas, div, img, rems,
};
use irori_ui::{
    art::{Art, art_store},
    style::reduce_motion,
};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

pub(super) enum Label {
    Game(Arc<irori_core::GameInfo>),
    Link { title: String, resolving: bool },
}

fn unique_title<'a>(
    title: &str,
    games: impl Iterator<Item = &'a Arc<irori_core::GameInfo>>,
) -> Option<Arc<irori_core::GameInfo>> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let mut matches =
        games.filter(|g| !g.store_hidden && g.title.trim().eq_ignore_ascii_case(title));
    let game = matches.next()?;
    matches.next().is_none().then(|| game.clone())
}

fn house_print() -> Arc<Image> {
    static PRINT: OnceLock<Arc<Image>> = OnceLock::new();
    PRINT
        .get_or_init(|| {
            let mark = include_str!("../../../../assets/brand/irori-wordmark.svg")
                .replace("currentColor", "#f6f4ef")
                .replacen(
                    "<svg ",
                    "<svg x='-110' y='-195' width='220' height='100' ",
                    1,
                );
            let svg = include_str!("graphite.svg").replace("<!--wordmark-->", &mark);
            Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
        })
        .clone()
}

#[derive(IntoElement)]
pub(super) struct Disc {
    pub key: String,
    pub label: Label,
    pub percent: Option<f32>,
    pub spinning: bool,
    pub diameter: f32,
}

#[derive(Default)]
struct Platter {
    link: Option<(String, u64, Option<Arc<irori_core::GameInfo>>)>,
    resolving: bool,
    selected: Option<Arc<irori_core::GameInfo>>,
    next_lookup: Option<Instant>,
    background: bool,
    _activation: Option<gpui_kit::Subscription>,
    sources: Vec<String>,
    ranked: Vec<String>,
    thumbnail: Option<Arc<std::path::Path>>,
    texture_edge: u32,
    framing: Option<gpui_kit::Task<()>>,
    framed: Option<(Arc<Image>, gpui_kit::AnyWindowHandle)>,
    spinning: bool,
    last: Option<Instant>,
    angle: f32,
    speed: f32,
    tilt: (f32, f32),
    pointer: (f32, f32),
    wake: Option<gpui_kit::Task<()>>,
    deadline: Option<Instant>,
    _visibility: Option<gpui_kit::Subscription>,
}

// A turn takes 16 seconds. Pace just this entity, independent of display Hz.
const FRAME: Duration = Duration::from_nanos(41_666_667);

const BACKGROUND_FRAME: Duration = Duration::from_millis(125);

const PRINT_RATIO: f32 = 0.855;

fn texture_edge(diameter: f32, rem: f32, scale: f32) -> u32 {
    (diameter * PRINT_RATIO * rem * scale)
        .ceil()
        .clamp(96., 480.) as u32
}

pub(super) fn can_spin(cx: &App) -> bool {
    !irori_ui::backend(cx).settings.app().download_cover && !reduce_motion(cx)
}

impl Platter {
    fn clear_frame(&mut self, cx: &mut App) {
        self.framing = None;
        if let Some((old, handle)) = self.framed.take() {
            cx.defer(move |cx| irori_ui::art::drop_image_asset_in(old, handle, cx));
        }
    }

    fn refresh_print(&mut self, window: &Window, cx: &mut Context<Self>, moving: bool) {
        let now = Instant::now();
        if self.ranked.is_empty() || (moving && self.next_lookup.is_some_and(|at| now < at)) {
            return;
        }
        // Static cards rely on art-store notifications. While spinning, sample
        // pending artwork at 4 Hz and settled or unavailable artwork at 1 Hz.
        self.next_lookup = Some(now + Duration::from_secs(1));
        let edge = self.texture_edge;
        for url in &self.ranked {
            let path =
                match art_store(cx).update(cx, |s, cx| s.get_cover(url, edge, edge, false, cx)) {
                    Art::Ready(print) => print,
                    Art::Loading => {
                        self.next_lookup = Some(now + Duration::from_millis(250));
                        return;
                    }
                    Art::Missing => continue,
                };
            if self.thumbnail.as_ref() == Some(&path) {
                return;
            }
            self.clear_frame(cx);
            self.thumbnail = Some(path.clone());
            let handle = window.window_handle();
            let job = irori_ui::state::backend(cx)
                .spawn_blocking(move || irori_services::art_cache::disc::framed_disc(&path));
            // Dropping the task on replacement also cancels stale completions
            // when the same path is selected again after a cover-mode switch.
            self.framing = Some(cx.spawn(async move |this, cx| {
                if let Ok(Some(bytes)) = job.await {
                    this.update(cx, |p, cx| {
                        p.framed =
                            Some((Arc::new(Image::from_bytes(ImageFormat::Png, bytes)), handle));
                        cx.notify();
                    })
                    .ok();
                }
            }));
            return;
        }
    }

    fn interval(&self) -> Duration {
        if self.background {
            BACKGROUND_FRAME
        } else {
            FRAME
        }
    }

    fn suspend(&mut self) {
        self.wake = None;
        self.deadline = None;
        self.last = None;
    }

    // Keep one timer at most. Account for presentation latency without replaying
    // missed frames after a stall or an occluded window.
    fn next_deadline(&self, now: Instant) -> Instant {
        self.deadline
            .map(|last| last + self.interval())
            .filter(|next| *next > now)
            .unwrap_or(now + self.interval())
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        if self.wake.is_some() {
            return;
        }
        let now = Instant::now();
        let at = self.next_deadline(now);
        self.deadline = Some(at);
        let timer = cx.background_executor().timer(at - now);
        self.wake = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |p, cx| {
                p.wake = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn advance(&mut self, now: Instant, reduced: bool) {
        let dt = self.last.replace(now).map_or(0., |t| {
            now.saturating_duration_since(t)
                .as_secs_f32()
                .min(self.interval().as_secs_f32() * 1.5)
        });
        if reduced {
            self.speed = 0.;
            self.tilt = (0., 0.);
            return;
        }
        let (x, y) = self.pointer;
        let ease = (dt * 12.).min(1.);
        self.tilt.0 += (x - self.tilt.0) * ease;
        self.tilt.1 += (y - self.tilt.1) * ease;
        let target = if self.spinning {
            std::f32::consts::TAU / if self.resolving { 36. } else { 16. }
        } else {
            0.
        };
        self.speed += (target - self.speed).clamp(-dt * 1.2, dt * 0.8);
        self.angle = (self.angle + self.speed * dt).rem_euclid(std::f32::consts::TAU);
    }
}

impl Render for Platter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.background = !window.is_window_active();
        let reduced = reduce_motion(cx);
        // Other progress updates may repaint the card between animation ticks.
        if reduced || self.wake.is_none() {
            self.advance(Instant::now(), reduced);
        }
        static HUB: OnceLock<Arc<Image>> = OnceLock::new();
        let moving = !reduced && (self.spinning || self.speed > 0.);
        if !moving {
            self.suspend();
        }
        let view = cx.weak_entity();
        let (x, y) = self.tilt;
        self.refresh_print(window, cx, moving);
        let print = match &self.thumbnail {
            Some(path) => self
                .framed
                .as_ref()
                .map(|(frame, _)| img(frame.clone()))
                .unwrap_or_else(|| img(path.clone())),
            None => img(house_print()),
        };
        let scale = 1. - 0.085 * x.hypot(y).min(1.);
        let axis = y.atan2(x);
        let hub = HUB
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    include_bytes!("hub.svg").to_vec(),
                ))
            })
            .clone();
        div()
            .size_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(
                print
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover)
                    .circle_transform(self.angle, axis, scale),
            )
            .child(
                img(hub)
                    .absolute()
                    .size_full()
                    .rounded_full()
                    .circle_transform(x * 0.45, axis, scale),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        if !moving {
                            return;
                        }
                        view.update(cx, |p, cx| {
                            let radius = bounds.size.width * 0.5;
                            if !window.is_visible()
                                || !bounds.intersects(&window.content_mask().bounds)
                                || radius <= gpui_kit::px(0.)
                            {
                                p.suspend();
                                return;
                            }
                            let delta = window.mouse_position() - bounds.center();
                            let x = delta.x / radius;
                            let y = delta.y / radius;
                            let amount = ((1.55 - x.hypot(y)) * 2.).clamp(0., 1.);
                            p.pointer = (x * amount, y * amount);
                            p.schedule(cx);
                        })
                        .ok();
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}

// The square slot often contains a landscape store header. Only trust measured
// dimensions. Prefer a usable short edge over upscaling a tiny square icon.
fn priority(size: Option<(u32, u32)>, cover: bool) -> (u8, u8, std::cmp::Reverse<u32>) {
    let Some((w, h)) = size.filter(|&(w, h)| w > 0 && h > 0) else {
        return (0, if cover { 2 } else { 4 }, std::cmp::Reverse(0));
    };
    let edge = w.min(h);
    let shape = if w.abs_diff(h) <= h / 20 {
        0
    } else if h > w {
        1
    } else {
        3
    };
    (
        u8::from(edge < 160),
        shape,
        std::cmp::Reverse(edge.min(384)),
    )
}

impl Platter {
    fn select(&mut self, label: Label, cover: bool, cx: &mut Context<Self>) {
        self.resolving = matches!(
            &label,
            Label::Link {
                resolving: true,
                ..
            }
        );
        let game = match label {
            Label::Game(game) => Some(game),
            Label::Link { title, .. } => {
                let library = irori_ui::models(cx).library.read(cx);
                let snapshot = &library.snapshot;
                if !self
                    .link
                    .as_ref()
                    .is_some_and(|(name, rev, _)| *name == title && *rev == snapshot.revision)
                {
                    let matched = unique_title(&title, snapshot.games.iter());
                    self.link = Some((title, snapshot.revision, matched));
                }
                self.link
                    .as_ref()
                    .and_then(|(_, _, g)| g.clone())
                    .filter(|g| !library.is_hidden(&g.id()))
            }
        };
        // A cover uses GameCover's own cache. Skip disc probing and drop any
        // pending frame when the preference changes in a mounted card.
        if cover {
            self.suspend();
            self.speed = 0.;
            self.selected = game;
            self.sources.clear();
            self.ranked.clear();
            self.thumbnail = None;
            self.clear_frame(cx);
            return;
        }
        if !self.sources.is_empty()
            && let (Some(old), Some(new)) = (&self.selected, &game)
            && Arc::ptr_eq(old, new)
        {
            return;
        }
        self.selected = game.clone();
        let Some(game) = game else {
            self.sources.clear();
            self.ranked.clear();
            self.thumbnail = None;
            self.clear_frame(cx);
            return;
        };
        let mut urls = Vec::new();
        for url in [
            &game.art_cover,
            &game.art_square,
            &game.art_wide,
            &game.art_background,
        ]
        .into_iter()
        .flatten()
        {
            if !url.is_empty() && !urls.contains(url) {
                urls.push(url.clone());
            }
        }
        if self.sources == urls {
            return;
        }
        self.thumbnail = None;
        self.clear_frame(cx);
        self.next_lookup = None;
        self.sources = urls.clone();
        if urls.len() < 2 {
            self.ranked = urls;
            return;
        }
        self.ranked.clear();
        let cover = game.art_cover.clone();
        let job = irori_ui::state::backend(cx).spawn_blocking(move || {
            let mut ranked = urls.clone();
            ranked.sort_by_cached_key(|u| {
                priority(
                    irori_services::art_cache::pipeline::cached_dimensions(u),
                    Some(u) == cover.as_ref(),
                )
            });
            ranked
        });
        let expected = self.sources.clone();
        cx.spawn(async move |this, cx| {
            let ranked = job.await.unwrap_or_else(|_| expected.clone());
            this.update(cx, |p, cx| {
                if p.sources == expected {
                    p.ranked = ranked;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl RenderOnce for Disc {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state::<Platter>(
            ElementId::Name(format!("platter-{}", self.key).into()),
            cx,
            |window, cx| {
                cx.on_release(|p: &mut Platter, cx| p.clear_frame(cx))
                    .detach();
                Platter {
                    _activation: Some(cx.observe_window_activation(window, |p, _, cx| {
                        p.suspend();
                        cx.notify();
                    })),
                    _visibility: Some(cx.observe_window_visibility(
                        window,
                        |p, visibility, _, cx| {
                            p.suspend();
                            p.next_lookup = None;
                            if visibility.is_visible() {
                                cx.notify();
                            }
                        },
                    )),
                    ..Default::default()
                }
            },
        );
        let cover = irori_ui::backend(cx).settings.app().download_cover;
        state.update(cx, |p, cx| {
            let edge = texture_edge(
                self.diameter,
                f32::from(window.rem_size()),
                window.scale_factor(),
            );
            if p.texture_edge != edge {
                p.texture_edge = edge;
                p.next_lookup = None;
            }
            p.spinning = !cover && self.spinning;
            p.select(self.label, cover, cx);
        });
        if cover {
            let width = rems(self.diameter * 0.6);
            if let Some(game) = state.read(cx).selected.clone() {
                return irori_ui::components::GameCover::new(game)
                    .width(width)
                    .into_any_element();
            }
            return div()
                .w(width)
                .h(rems(self.diameter * 0.9))
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().group_box)
                .flex()
                .items_center()
                .justify_center()
                .child(gpui_kit::component::Icon::new(
                    gpui_kit::assets::IconName::Link,
                ))
                .into_any_element();
        }
        let color = cx.theme().progress_bar;
        irori_ui::motion::transfer_ring(
            ElementId::Name(format!("ring-{}", self.key).into()),
            self.percent.unwrap_or_default(),
            color,
            self.spinning,
            window,
            cx,
        )
        .size(rems(self.diameter))
        .child(div().size(rems(self.diameter * PRINT_RATIO)).child(state))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui_kit::test]
    fn switching_to_cover_evicts_the_generated_frame(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        let (_, vcx) = cx.add_window_view(|_, _| gpui_kit::Empty);
        let frame = Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            include_bytes!("hub.svg").to_vec(),
        ));
        vcx.update(|window, cx| {
            let _ = frame.clone().get_render_image(window, cx);
            assert!(frame.is_asset_cached(cx));
            let state = cx.new(|_| Platter {
                framed: Some((frame.clone(), window.window_handle())),
                ..Default::default()
            });
            state.update(cx, |p, cx| {
                p.select(Label::Game(Arc::default()), true, cx);
                assert!(p.framed.is_none());
            });
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| assert!(!frame.is_asset_cached(cx)));
    }

    #[test]
    fn print_resolution_tracks_physical_pixels_and_caps_large_displays() {
        assert_eq!(texture_edge(12., 16., 1.), 165);
        assert_eq!(texture_edge(12., 16., 2.), 329);
        assert_eq!(texture_edge(16., 20., 4.), 480);
    }

    #[test]
    fn link_label_needs_one_exact_visible_title() {
        let game = Arc::new(irori_core::GameInfo {
            title: "OpenRA".into(),
            ..Default::default()
        });
        assert!(unique_title(" openra ", [&game].into_iter()).is_some());
        for title in ["", "Open", "OpenRA.zip", "OpenRA 2"] {
            assert!(unique_title(title, [&game].into_iter()).is_none());
        }
        assert!(unique_title("OpenRA", [&game, &game].into_iter()).is_none());
        let hidden = Arc::new(irori_core::GameInfo {
            store_hidden: true,
            ..(*game).clone()
        });
        assert!(unique_title("OpenRA", [&hidden].into_iter()).is_none());
    }

    #[test]
    fn metadata_uses_a_slower_turn_and_keeps_the_angle_on_transfer() {
        let mut p = Platter {
            spinning: true,
            resolving: true,
            ..Default::default()
        };
        let mut now = Instant::now();
        for _ in 0..30 {
            p.advance(now, false);
            now += FRAME;
        }
        let slow = p.speed;
        let angle = p.angle;
        assert!(slow > 0.);
        p.resolving = false;
        p.advance(now, false);
        assert!(p.speed > slow && p.angle > angle);
        assert!(Arc::ptr_eq(&house_print(), &house_print()));
    }

    #[test]
    fn disc_deadlines_compensate_for_frame_latency_without_catch_up() {
        let mut p = Platter::default();
        let start = Instant::now();
        let first = p.next_deadline(start);
        assert_eq!(first, start + FRAME);
        p.deadline = Some(first);
        assert_eq!(
            p.next_deadline(first + Duration::from_millis(6)),
            first + FRAME
        );
        let stalled = first + Duration::from_secs(1);
        assert_eq!(p.next_deadline(stalled), stalled + FRAME);
    }
    #[test]
    fn background_uses_fewer_frames_without_changing_turn_duration() {
        let mut p = Platter {
            background: true,
            spinning: true,
            speed: std::f32::consts::TAU / 16.,
            ..Default::default()
        };
        let start = Instant::now();
        assert_eq!(p.next_deadline(start), start + BACKGROUND_FRAME);
        for i in 0..=8 {
            p.advance(start + BACKGROUND_FRAME * i, false);
        }
        assert!((p.angle - std::f32::consts::TAU / 16.).abs() < 0.001);
    }

    #[test]
    fn disc_visibility_reset_does_not_advance_hidden_time() {
        let now = Instant::now();
        let mut p = Platter {
            spinning: true,
            last: Some(now),
            deadline: Some(now + FRAME),
            speed: 0.3,
            angle: 1.,
            ..Default::default()
        };
        p.suspend();
        assert!(p.deadline.is_none());
        p.advance(now + Duration::from_secs(10), false);
        assert_eq!(p.angle, 1.);
        p.advance(now + Duration::from_secs(10) + FRAME, false);
        assert!(p.angle > 1.);
    }
    #[test]
    fn disc_ranks_measured_art_before_slot_names() {
        let cover = priority(Some((600, 900)), true);
        assert!(priority(Some((512, 512)), false) < cover);
        assert!(cover < priority(Some((1920, 1080)), false));
        assert!(cover < priority(Some((64, 64)), false));
        assert!(cover < priority(Some((180, 270)), true));
    }

    #[test]
    fn unknown_dimensions_favor_cover_over_unverified_square() {
        assert!(priority(None, true) < priority(None, false));
        assert!(priority(None, true) < priority(Some((460, 215)), false));
        assert_eq!(priority(Some((0, 0)), false), priority(None, false));
    }

    #[test]
    fn disc_coasts_to_rest_and_respects_reduced_motion() {
        let mut p = Platter {
            spinning: true,
            ..Default::default()
        };
        let mut t = Instant::now();
        for _ in 0..20 {
            p.advance(t, false);
            t += Duration::from_millis(40);
        }
        assert!(p.angle > 0.);
        p.spinning = false;
        for _ in 0..12 {
            p.advance(t, false);
            t += Duration::from_millis(40);
        }
        let stopped = p.angle;
        assert_eq!(p.speed, 0.);
        p.spinning = true;
        p.advance(t, true);
        assert_eq!(p.angle, stopped);
        p.advance(t + Duration::from_millis(40), false);
        assert!(p.angle > stopped);
    }
}
