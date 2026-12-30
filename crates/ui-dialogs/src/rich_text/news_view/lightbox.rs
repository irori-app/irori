//! A single modal owns navigation, zoom, and the bounded cache of decoded originals.
use gpui_kit::assets::IconName;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::{
    AnchoredPositionMode, App, AppContext as _, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, Point, Render, RenderOnce,
    ScrollWheelEvent, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task,
    WeakEntity, Window, anchored, deferred, div, img, point, px, relative,
};
use irori_ui::{
    art::LruImageCache,
    components::{ArtImage, art_image},
    i18n::t,
};
use std::{path::Path, rc::Rc, sync::Arc, time::Duration};

// The state belongs to this article's element, so switching posts drops the overlay.
type Slot = Option<Entity<Viewer>>;

#[derive(Clone, IntoElement)]
pub(super) struct Gallery {
    key: gpui_kit::SharedString,
    urls: Rc<Vec<String>>,
    slot: Rc<std::cell::OnceCell<WeakEntity<Slot>>>,
}
impl Gallery {
    pub(super) fn new(key: &str, urls: Vec<String>) -> Self {
        Self {
            key: format!("gallery:{key}").into(),
            urls: Rc::new(urls),
            slot: Rc::default(),
        }
    }
}
impl RenderOnce for Gallery {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slot = window.use_keyed_state(self.key, cx, |_, _| None::<Entity<Viewer>>);
        self.slot.get_or_init(|| slot.downgrade());
        let frame = super::super::media_bounds(window);
        div()
            .absolute()
            .size_0()
            .children(slot.read(cx).clone().map(|viewer| {
                deferred(
                    anchored()
                        .position_mode(AnchoredPositionMode::Window)
                        .position(frame.origin)
                        .child(viewer),
                )
                .with_priority(2)
            }))
    }
}

struct Viewer {
    slot: WeakEntity<Slot>,
    restore: Option<FocusHandle>,
    urls: Rc<Vec<String>>,
    pos: usize,
    cache: Entity<LruImageCache>,
    full: Option<(Arc<Path>, u32, u32)>,
    focus: FocusHandle,
    zoom: f32,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    controls: bool,
    hide: Option<Task<()>>,
}

pub(super) fn open_image_lightbox(
    url: String,
    gallery: Gallery,
    window: &mut Window,
    cx: &mut App,
) {
    let urls = gallery.urls;
    let Some(pos) = urls.iter().position(|u| *u == url) else {
        return;
    };
    let Some(slot) = gallery.slot.get().and_then(WeakEntity::upgrade) else {
        return;
    };
    let restore = window.focused(cx);
    let viewer = cx.new(|cx| {
        let mut v = Viewer {
            slot: slot.downgrade(),
            restore,
            urls,
            pos,
            cache: LruImageCache::new(2, cx),
            full: None,
            focus: cx.focus_handle(),
            zoom: 1.,
            pan: Point::default(),
            drag: None,
            controls: true,
            hide: None,
        };
        v.load(cx);
        v
    });
    viewer.read(cx).focus.clone().focus(window, cx);
    slot.update(cx, |active, cx| {
        *active = Some(viewer);
        cx.notify();
    });
}

fn pan_limit(canvas: Pixels, image: Pixels, value: Pixels) -> Pixels {
    let margin = ((image - canvas) * 0.5).max(px(0.));
    value.clamp(-margin, margin)
}

impl Viewer {
    fn shortcut(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => self.close(window, cx),
            "left" if self.urls.len() > 1 => self.step(-1, cx),
            "right" if self.urls.len() > 1 => self.step(1, cx),
            "+" | "=" => self.zoom(1.25, cx),
            "-" => self.zoom(0.8, cx),
            "0" => {
                self.zoom = 1.;
                self.pan = Point::default();
                self.wake(cx);
                cx.notify();
            }
            _ => {
                self.wake(cx);
                return;
            }
        }
        cx.stop_propagation();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.restore.take() {
            focus.focus(window, cx);
        }
        if let Err(error) = self.slot.update(cx, |active, cx| {
            *active = None;
            cx.notify();
        }) {
            tracing::debug!("Article closed: {error}");
        }
        cx.stop_propagation();
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.full = None;
        self.zoom = 1.;
        self.pan = Point::default();
        self.drag = None;
        self.wake(cx);
        let pos = self.pos;
        let Some(url) = self.urls.get(pos).cloned() else {
            return;
        };
        // Only decode a cached web original, never an arbitrary path from a feed.
        if irori_ui::web_url(&url).is_none() {
            return;
        }
        let job = irori_ui::state::backend(cx).spawn_blocking(move || {
            let path = irori_core::Paths::get().art_original(&url);
            let reader = image::ImageReader::open(&path)
                .ok()?
                .with_guessed_format()
                .ok()?;
            let (w, h) = reader.into_dimensions().ok()?;
            if w == 0 || h == 0 || w.max(h) > 8192 || u64::from(w) * u64::from(h) > 16_777_216 {
                return None;
            }
            Some((Arc::<Path>::from(path), w, h))
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(original)) = job.await
                && let Err(error) = this.update(cx, |this, cx| {
                    if this.pos == pos {
                        this.full = Some(original);
                        cx.notify();
                    }
                })
            {
                tracing::debug!("News view closed: {error}");
            }
        })
        .detach();
    }
    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        self.pos = (self.pos as isize + d).rem_euclid(self.urls.len() as isize) as usize;
        self.load(cx);
        cx.notify();
    }
    fn zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        self.zoom = (self.zoom * by).clamp(0.5, 8.);
        self.wake(cx);
        cx.notify();
    }
    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.controls {
            self.controls = true;
            cx.notify();
        }
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            if let Err(error) = this.update(cx, |v, cx| {
                v.controls = false;
                cx.notify();
            }) {
                tracing::debug!("News view closed: {error}");
            }
        }));
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vis = super::super::media_bounds(window).size;
        let (w, h) = (vis.width * 0.94, vis.height * 0.90);
        let url = self.urls.get(self.pos).cloned().unwrap_or_default();
        let (picture, ratio, actual) = if let Some((path, x, y)) = &self.full {
            let iw = px(*x as f32 / window.scale_factor());
            let ih = px(*y as f32 / window.scale_factor());
            (Some(img(path.clone())), iw / ih, (iw / w).max(ih / h))
        } else {
            let preview = match art_image(&url, 1920, false, cx) {
                ArtImage::Ready(i) => Some(i),
                _ => None,
            };
            (
                preview,
                irori_ui::art::aspect(&url, cx)
                    .filter(|r| *r > 0.)
                    .unwrap_or(1.)
                    .recip(),
                1.,
            )
        };
        let iw = w.min(h * ratio) * self.zoom;
        let ih = iw / ratio;
        self.pan = point(pan_limit(w, iw, self.pan.x), pan_limit(h, ih, self.pan.y));
        let mut stage = div()
            .id("news-viewer")
            .debug_selector(|| "news-viewer".into())
            .track_focus(&self.focus)
            .relative()
            .w(vis.width)
            .h(vis.height)
            .occlude()
            .focus_trap("news-images", &self.focus)
            .bg(cx.theme().background.opacity(0.90))
            .rounded_lg()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::shortcut))
            .on_scroll_wheel(cx.listener(|v, e: &ScrollWheelEvent, window, cx| {
                let dy = e.delta.pixel_delta(window.rem_size()).y / window.rem_size();
                v.zoom(1.12_f32.powf(dy.clamp(-3., 3.)), cx);
                cx.stop_propagation();
            }))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    if let Some(last) = v.drag.replace(e.position) {
                        v.pan += e.position - last;
                        cx.notify();
                    }
                } else {
                    v.drag = None;
                }
                v.wake(cx);
            }))
            .on_click(cx.listener(|v, _, window, cx| v.close(window, cx)));
        if let Some(ambient) = irori_ui::art::ambient(&url, cx) {
            stage = stage.child(
                img(ambient.backdrop)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .image_cache(&self.cache)
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.2),
            );
        }
        if let Some(pic) = picture {
            stage = stage.child(
                div()
                    .id("viewer-image")
                    .debug_selector(|| "viewer-active".into())
                    .absolute()
                    .left((vis.width - iw) * 0.5 + self.pan.x)
                    .top((vis.height - ih) * 0.5 + self.pan.y)
                    .w(iw)
                    .h(ih)
                    .child(
                        pic.size_full()
                            .object_fit(ObjectFit::Contain)
                            .image_cache(&self.cache),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.drag = Some(e.position);
                            if e.click_count == 2 {
                                v.zoom = if v.zoom == 1. { actual } else { 1. };
                                v.pan = Point::default();
                                cx.notify();
                            }
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation()),
            );
        }
        if !self.controls {
            return stage;
        }
        let btn = |id, icon, tip| Button::new(id).small().ghost().icon(icon).tooltip(tip);
        let glass = || {
            h_flex()
                .occlude()
                .items_center()
                .gap_1()
                .p_1()
                .rounded_full()
                .bg(cx.theme().background.opacity(0.94))
        };
        let mut top = glass().absolute().right_2().top_2();
        if let Some(target) = irori_ui::web_url(&url) {
            top = top.child(
                btn(
                    "news-lightbox-open",
                    IconName::ExternalLink,
                    t("ui.news.open_image"),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&target);
                }),
            );
        }
        top = top.child(
            btn("news-lightbox-close", IconName::X, t("ui.news.close_image"))
                .on_click(cx.listener(|v, _, w, cx| v.close(w, cx))),
        );
        let mut tools = glass();
        if self.urls.len() > 1 {
            tools = tools
                .child(
                    btn("viewer-prev", IconName::ArrowLeft, t("ui.media.prev")).on_click(
                        cx.listener(|v, _, _, cx| {
                            cx.stop_propagation();
                            v.step(-1, cx);
                        }),
                    ),
                )
                .child(
                    div()
                        .text_sm()
                        .child(format!("{} / {}", self.pos + 1, self.urls.len())),
                )
                .child(
                    btn("viewer-next", IconName::ArrowRight, t("ui.media.next")).on_click(
                        cx.listener(|v, _, _, cx| {
                            cx.stop_propagation();
                            v.step(1, cx);
                        }),
                    ),
                );
        }
        tools = tools
            .child(
                btn("zoom-out", IconName::Minus, t("ui.media.out")).on_click(cx.listener(
                    |v, _, _, cx| {
                        cx.stop_propagation();
                        v.zoom(0.8, cx);
                    },
                )),
            )
            .child(
                Button::new("zoom-reset")
                    .small()
                    .ghost()
                    .label(format!("{:.0}%", 100. * self.zoom / actual))
                    .tooltip(t("ui.media.fit"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        cx.stop_propagation();
                        v.zoom = 1.;
                        v.pan = Point::default();
                        cx.notify();
                    })),
            )
            .child(
                btn("zoom-in", IconName::Plus, t("ui.media.in"))
                    .debug_selector(|| "viewer-zoom-in".into())
                    .on_click(cx.listener(|v, _, _, cx| {
                        cx.stop_propagation();
                        v.zoom(1.25, cx);
                    })),
            );
        stage.child(top).child(
            h_flex()
                .absolute()
                .bottom_2()
                .left(relative(0.))
                .w_full()
                .justify_center()
                .child(tools),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panning_keeps_edges_in_view() {
        assert_eq!(pan_limit(px(800.), px(1600.), px(-500.)), px(-400.));
        assert_eq!(pan_limit(px(800.), px(300.), px(150.)), px(0.));
    }
}
