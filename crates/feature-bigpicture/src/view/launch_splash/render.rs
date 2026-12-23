//! How the launch splash looks and moves: the game's hero art under a veil,
//! its logo, the launch status over a thin bar, and the skip prompt, laid
//! out as Centred (logo in the middle) or Cinema (bottom-left corner), and
//! played in along [`super::motion`]'s timeline.
//!
//! Store wordmarks are drawn for dark backdrops, so light themes show the
//! title instead, as the game page does. GPUI has no blur filter: the art
//! sharpens by fading from the pre-blurred ambient copy the game page's
//! backdrop already made ([`irori_ui::art::ambient`]) to the sharp one.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, BoxShadow, Context, Div, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, black, div,
    linear_color_stop, linear_gradient, point, px, relative, rems,
};
use irori_core::big_picture_prefs::LaunchSplashLayout;
use irori_ui::art::physical_art_for_game;
use irori_ui::components::{
    LogoMediaHooks, art_img, art_img_cover, logo_with_media_custom, physical_width,
};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{reduce_motion, visible_size};

use super::super::glyphs::{active_kind, glyph};
use super::super::{BigPictureView, Colors};
use super::motion::{self, Span};
use super::{LaunchSplash, status_line};
use crate::text::store_name;
use irori_ui::gamepad::GamepadInput;

/// Sizes of one layout, in rem.
struct Frame {
    logo_h: f32,
    logo_max_w: f32,
    /// Width of the launch bar.
    bar_w: f32,
}

const CENTRED: Frame = Frame {
    logo_h: 9.75,
    logo_max_w: 29.0,
    bar_w: 15.0,
};
const CINEMA: Frame = Frame {
    logo_h: 9.4,
    logo_max_w: 27.5,
    bar_w: 18.75,
};
/// Short screens (a Steam Deck at a large scale) get a smaller logo.
const COMPACT_LOGO: f32 = 0.8;
/// Where the skip prompt sits above the bottom edge, in rem.
const CANCEL_BOTTOM: f32 = 3.0;

/// How far into `span` the entry is, `t` into its animation.
fn entry_at(t: f32, span: Span) -> f32 {
    motion::progress(motion::at(t, motion::entry()), span)
}

/// Fades `el` (and lifts it into place, when `rise`) along `span` of the
/// entry. For elements in normal flow.
fn enter<E>(el: E, id: (&'static str, u64), span: Span, rise: bool) -> AnyElement
where
    E: IntoElement + gpui_kit::Styled + 'static,
{
    el.with_animation(id, Animation::new(motion::entry()), move |el, t| {
        let k = entry_at(t, span);
        let el = el.opacity(k);
        if rise {
            el.relative().top(rems(motion::RISE_REM * (1.0 - k)))
        } else {
            el
        }
    })
    .into_any_element()
}

impl BigPictureView {
    pub(in crate::view) fn render_launch_splash(
        &self,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let splash = self.launch_splash.as_ref()?;
        let (game, layout, n) = (&splash.game, splash.layout, splash.number);
        let frame = if layout == LaunchSplashLayout::Cinema {
            CINEMA
        } else {
            CENTRED
        };
        let animate = !reduce_motion(cx);
        let (title, gliding) = self.render_splash_title(splash, &frame, animate, c, window, cx);

        let (words, percent) = {
            let statuses = models(cx).statuses.read(cx);
            let live = statuses.get(&game.id());
            let percent = live
                .filter(|s| s.kind.is_busy())
                .and_then(|s| s.progress.as_ref())
                .and_then(|p| p.percent);
            (status_line(live), percent)
        };
        let bar = enter(
            launch_bar(frame.bar_w, percent, n, animate, c),
            ("bp-launch-splash-bar", n),
            motion::UI_IN,
            true,
        );
        let words = enter(
            status_words(words, store_name(game.runner()), c),
            ("bp-launch-splash-words", n),
            motion::UI_IN,
            true,
        );

        let content = match layout {
            LaunchSplashLayout::Cinema => v_flex()
                .absolute()
                .left(rems(4.5))
                .right(rems(4.5))
                .bottom(rems(7.2))
                .items_start()
                .child(title)
                .child(div().mt(rems(1.25)).child(words))
                .child(div().mt(rems(0.875)).child(bar)),
            _ => v_flex()
                .absolute()
                .inset_0()
                .px(rems(4.0))
                .items_center()
                .justify_center()
                .child(title)
                .child(div().mt(rems(1.375)).child(bar))
                .child(div().mt(rems(1.0)).child(words)),
        };

        let root_spot = splash.root_spot.clone();
        let root = div()
            // The first child is an empty layer the size of the splash: its
            // bounds place the gliding logo, laid out in window coordinates.
            .on_children_prepainted(move |children, _, _| root_spot.set(children.first().copied()))
            .id("bp-launch-splash")
            .role(Role::Status)
            .aria_label(SharedString::from(game.title.clone()))
            .absolute()
            .inset_0()
            .size_full()
            .overflow_hidden()
            .occlude()
            .bg(c.background)
            .child(div().absolute().inset_0())
            .child(self.render_splash_art(splash, window, animate, cx))
            .map(|d| veil(d, layout, c))
            .child(content)
            .child(self.render_splash_skip(layout, n, c, cx))
            .children(gliding);
        Some(if splash.is_leaving() {
            root.with_animation(
                ("bp-launch-splash-out", n),
                Animation::new(motion::FADE_OUT),
                |el, t| el.opacity(1.0 - t),
            )
            .into_any_element()
        } else {
            root.with_animation(
                ("bp-launch-splash-in", n),
                Animation::new(motion::entry()),
                |el, t| el.opacity(entry_at(t, motion::FADE_IN)),
            )
            .into_any_element()
        })
    }

    /// The logo (or the title) where the layout puts it, and, when Play was
    /// pressed on the page, the copy that glides there from its header.
    fn render_splash_title(
        &self,
        splash: &LaunchSplash,
        frame: &Frame,
        animate: bool,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let (game, layout, n) = (&splash.game, splash.layout, splash.number);
        let scale = if self.metrics(window).compact {
            COMPACT_LOGO
        } else {
            1.0
        };
        let (logo_h, logo_max_w) = (frame.logo_h * scale, frame.logo_max_w * scale);
        let is_dark = c.background.l < 0.5;
        let logo_url = game
            .art_logo
            .as_deref()
            .filter(|url| is_dark && !url.is_empty());
        let logo_px = physical_width(rems(logo_max_w), window);
        let Some(logo) = logo_url.and_then(|url| art_img(url, logo_px, true, cx)) else {
            let title = div()
                .max_w(rems(logo_max_w + 8.0))
                .when(layout != LaunchSplashLayout::Cinema, |d| d.text_center())
                .text_size(rems(3.2 * scale))
                .line_height(rems(3.6 * scale))
                .font_extrabold()
                .line_clamp(2)
                .text_color(c.foreground)
                .child(game.title.clone());
            let id = ("bp-launch-splash-title", n);
            return (enter(title, id, motion::GLIDE, false), None);
        };
        let centered = layout != LaunchSplashLayout::Cinema;
        let media = physical_art_for_game(game, physical_width(rems(logo_h * 2.0), window), cx);
        let spot = splash.logo_spot.clone();
        let gliding = (animate && splash.logo_from.is_some())
            .then(|| logo_url.and_then(|url| art_img(url, logo_px, true, cx)))
            .flatten()
            .map(|img| self.render_gliding_logo(splash, img));
        let media_transform = gliding.is_some().then(|| {
            let span = Span {
                from: motion::GLIDE.to,
                to: motion::UI_IN.to,
            };
            Box::new(move |el: AnyElement| {
                div()
                    .child(el)
                    .with_animation(
                        ("bp-launch-splash-media-in", n),
                        Animation::new(motion::entry()),
                        move |d, t| d.opacity(entry_at(t, span)),
                    )
                    .into_any_element()
            }) as Box<dyn FnOnce(AnyElement) -> AnyElement>
        });
        let composite = logo_with_media_custom(
            logo,
            media,
            logo_h,
            logo_max_w,
            centered,
            Some(&self.image_cache),
            LogoMediaHooks {
                on_logo_bounds: Some(Box::new(move |bounds| spot.set(bounds))),
                media_transform,
            },
        );
        if gliding.is_none() {
            let id = ("bp-launch-splash-logo", n);
            return (
                enter(div().child(composite), id, motion::GLIDE, false),
                None,
            );
        }
        // The gliding copy draws the foreground logo until it lands here.
        let resting = div()
            .child(composite)
            .with_animation(
                ("bp-launch-splash-logo-rest", n),
                Animation::new(motion::entry()),
                |el, t| el.opacity(landed(t)),
            )
            .into_any_element();
        (resting, gliding)
    }

    /// The hero art, sharpening from its blurred copy. It holds still: GPUI
    /// lays images out on whole pixels, so a slow zoom makes the art shake.
    fn render_splash_art(
        &self,
        splash: &LaunchSplash,
        window: &Window,
        animate: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let n = splash.number;
        let url = splash.game.hero_art();
        // The page's backdrop asks for the hero art at this cover size, so the
        // splash reuses the copy already decoded for it.
        let vis = visible_size(window);
        let scale = window.scale_factor();
        let art_width = (f32::from(vis.width) * scale).round().clamp(640.0, 3840.0) as u32;
        let art_height = (f32::from(vis.height) * scale).round().clamp(360.0, 2160.0) as u32;
        let sharp = url.and_then(|url| art_img_cover(url, art_width, art_height, false, cx));
        let blurred = url
            .filter(|_| animate)
            .and_then(|url| irori_ui::art::ambient(url, cx))
            .map(|a| gpui_kit::img(a.backdrop));
        let cover = |img: gpui_kit::Img| {
            img.absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        };
        let dim = div().absolute().inset_0().bg(black()).with_animation(
            ("bp-launch-splash-dim", n),
            Animation::new(motion::entry()),
            |el, t| el.opacity(motion::DIM_START * (1.0 - entry_at(t, motion::SHARPEN))),
        );
        let art = div()
            .absolute()
            .inset_0()
            .when_some(blurred, |d, img| d.child(cover(img)))
            .when_some(sharp, |d, img| {
                d.child(enter(
                    cover(img.image_cache(&self.hero_image_cache)),
                    ("bp-launch-splash-sharp", n),
                    motion::SHARPEN,
                    false,
                ))
            })
            .child(dim);
        art.into_any_element()
    }

    /// A copy of the logo flying from the page header to where the splash
    /// lays it out, growing on the way. All spots come from the last frame.
    fn render_gliding_logo(&self, splash: &LaunchSplash, img: gpui_kit::Img) -> AnyElement {
        let from = splash.logo_from.clone().unwrap_or_default();
        let (root, to) = (splash.root_spot.clone(), splash.logo_spot.clone());
        div()
            .absolute()
            .child(
                img.image_cache(&self.image_cache)
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .with_animation(
                ("bp-launch-splash-glide", splash.number),
                Animation::new(motion::entry()),
                move |el, t| {
                    let (Some(from), Some(origin)) = (from.get(), root.get()) else {
                        return el.opacity(0.0);
                    };
                    let to = to.get().unwrap_or(from);
                    let k = entry_at(t, motion::GLIDE);
                    let at = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| {
                        px(motion::lerp(f32::from(a), f32::from(b), k))
                    };
                    el.left(at(from.origin.x, to.origin.x) - origin.origin.x)
                        .top(at(from.origin.y, to.origin.y) - origin.origin.y)
                        .w(at(from.size.width, to.size.width))
                        .h(at(from.size.height, to.size.height))
                        .opacity(1.0 - landed(t))
                },
            )
            .into_any_element()
    }

    /// "Ⓑ Skip", with the glyph of the controller in hand (or the key).
    fn render_splash_skip(
        &self,
        layout: LaunchSplashLayout,
        n: u64,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = t("bigpicture.hint.skip");
        let prompt = h_flex()
            .id("bp-launch-splash-skip")
            .role(Role::Button)
            .aria_label(label.clone())
            .gap_2()
            .items_center()
            .cursor_pointer()
            .text_base()
            .child(glyph(GamepadInput::Back, active_kind(cx), c, cx))
            .child(div().text_color(c.foreground.opacity(0.85)).child(label))
            .on_click(cx.listener(|this, _, _, cx| this.skip_launch_splash(cx)));
        let row = h_flex().absolute().left_0().right_0();
        match layout {
            LaunchSplashLayout::Cinema => row.px(rems(3.5)).justify_end(),
            _ => row.justify_center(),
        }
        .child(prompt)
        .with_animation(
            ("bp-launch-splash-skip-in", n),
            Animation::new(motion::entry()),
            |el, t| {
                let k = entry_at(t, motion::UI_IN);
                el.opacity(k)
                    .bottom(rems(CANCEL_BOTTOM - motion::RISE_REM * (1.0 - k)))
            },
        )
        .into_any_element()
    }
}

/// 1 once the glide is over, so the resting logo takes over from the
/// gliding copy in the same frame.
fn landed(t: f32) -> f32 {
    if motion::at(t, motion::entry()) >= motion::GLIDE.to {
        1.0
    } else {
        0.0
    }
}

/// Darkens (or, in light themes, lightens) the art where the logo and the
/// words sit. GPUI gradients take two stops, so the Centred vignette is a
/// light overall veil with deeper edges.
fn veil(
    d: gpui_kit::Stateful<Div>,
    layout: LaunchSplashLayout,
    c: Colors,
) -> gpui_kit::Stateful<Div> {
    let shade = |opacity: f32| c.background.opacity(opacity);
    let layer = |angle: f32, from: (f32, f32), to: (f32, f32)| {
        div().absolute().inset_0().bg(linear_gradient(
            angle,
            linear_color_stop(shade(from.0), from.1),
            linear_color_stop(shade(to.0), to.1),
        ))
    };
    match layout {
        LaunchSplashLayout::Cinema => d.child(layer(180., (0.0, 0.48), (0.92, 1.0))).child(layer(
            90.,
            (0.55, 0.0),
            (0.0, 0.46),
        )),
        _ => d
            .child(div().absolute().inset_0().bg(shade(0.35)))
            .child(layer(180., (0.6, 0.0), (0.0, 0.42)))
            .child(layer(180., (0.0, 0.55), (0.82, 1.0)))
            .child(layer(90., (0.6, 0.0), (0.0, 0.38)))
            .child(layer(90., (0.0, 0.62), (0.6, 1.0))),
    }
}

/// "Launching  Steam": the live step, then where the game comes from.
fn status_words(status: SharedString, store: SharedString, c: Colors) -> Div {
    h_flex()
        .gap(rems(0.875))
        .items_baseline()
        .min_w_0()
        .child(
            div()
                .flex_shrink_0()
                .text_size(rems(1.25))
                .font_bold()
                .text_color(c.foreground)
                .child(status),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(rems(0.9375))
                .font_semibold()
                .text_color(c.foreground.opacity(0.75))
                .child(store),
        )
}

/// A thin track with the accent segment: as far as the progress when a step
/// reports it, otherwise a segment sweeping across (standing in the middle
/// with reduced motion).
fn launch_bar(width: f32, percent: Option<f32>, n: u64, animate: bool, c: Colors) -> Div {
    let segment = div()
        .absolute()
        .top_0()
        .h_full()
        .rounded_full()
        .bg(c.primary)
        .shadow(vec![BoxShadow {
            color: c.primary.opacity(0.65),
            offset: point(px(0.), px(0.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        }]);
    let segment = match percent {
        Some(p) => segment
            .left_0()
            .w(relative((p / 100.0).clamp(0.0, 1.0)))
            .into_any_element(),
        None if animate => segment
            .w(relative(motion::SWEEP_WIDTH))
            .with_animation(
                ("bp-launch-splash-sweep", n),
                Animation::new(motion::SWEEP)
                    .repeat()
                    .with_max_fps(motion::SWEEP_FPS),
                |el, p| el.left(relative(motion::sweep_left(p))),
            )
            .into_any_element(),
        None => segment
            .left(relative((1.0 - motion::SWEEP_WIDTH) / 2.0))
            .w(relative(motion::SWEEP_WIDTH))
            .into_any_element(),
    };
    div()
        .relative()
        .w(rems(width))
        .max_w_full()
        .h(rems(0.25))
        .rounded_full()
        .overflow_hidden()
        .bg(c.foreground.opacity(0.14))
        .child(segment)
}
