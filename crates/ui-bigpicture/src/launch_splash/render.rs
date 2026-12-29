//! Big Screen launch scene. The page and the splash share art caches and
//! the launch clock never participates in deciding when the game takes focus.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, Entity, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, linear_color_stop,
    linear_gradient, px, relative, rems,
};
use irori_core::GameInfo;
use irori_core::big_picture_prefs::LaunchSplashLayout;
use irori_ui::art::{LruImageCache, ambient_cached, physical_art_for_game};
use irori_ui::components::{
    LogoMediaHooks, art_img, art_img_cover, art_logo_tone, logo_backdrop_for,
    logo_with_media_custom, physical_width,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui::style::{art_tint, reduce_motion, visible_size};
use std::rc::Rc;

use super::{
    LogoSpot,
    bonfire::Bonfire,
    effects,
    motion::{self, Scene},
    progress,
};
use crate::colors::Colors;
use crate::glyphs::{active_kind, glyph};
use crate::text::store_name;

/// Callback invoked when the user clicks the launch splash skip prompt.
pub type LaunchSplashSkipFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Inputs needed to render one launch splash frame without depending on
/// `BigPictureView`.
pub struct LaunchSplashRenderProps<'a> {
    pub game: &'a GameInfo,
    pub layout: LaunchSplashLayout,
    pub number: u64,
    pub elapsed: std::time::Duration,
    pub leaving: bool,
    pub compact: bool,
    pub words: SharedString,
    pub percent: Option<f32>,
    pub process_started: bool,
    pub logo_from: Option<&'a LogoSpot>,
    pub logo_spot: &'a LogoSpot,
    pub root_spot: &'a LogoSpot,
    pub image_cache: &'a Entity<LruImageCache>,
    pub hero_image_cache: &'a Entity<LruImageCache>,
    pub on_skip: LaunchSplashSkipFn,
}

struct Frame {
    height: f32,
    width: f32,
    centered: bool,
}

impl Frame {
    fn for_screen(w: f32, h: f32, centered: bool, compact: bool) -> Self {
        let width = if centered {
            (w * 0.64).min(h * 0.76)
        } else {
            (w * 0.37).min(h * 0.78)
        };
        Self {
            height: (width * 0.61).min(h * if compact { 0.33 } else { 0.39 }),
            width,
            centered,
        }
    }
}

pub fn render_launch_splash_view(
    props: LaunchSplashRenderProps<'_>,
    c: Colors,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let game = props.game;
    let active = window.is_window_active();
    let reduced = reduce_motion(cx);
    let scene = Scene::at(props.elapsed, active, reduced);
    let vis = visible_size(window);
    let (w, h) = (f32::from(vis.width), f32::from(vis.height));
    let unit = f32::from(window.rem_size()).max(1.);
    let scale = window.scale_factor();
    let art_w = (w * scale).round().clamp(640., 3840.) as u32;
    let art_h = (h * scale).round().clamp(360., 2160.) as u32;
    let url = game.hero_art();
    let image = url.and_then(|url| art_img_cover(url, art_w, art_h, false, cx));
    let centered = props.layout == LaunchSplashLayout::Centred || image.is_none() || w < h;
    let frame = Frame::for_screen(w / unit, h / unit, centered, props.compact);
    // Prefer a continuous shadow behind artwork over a rectangular logo card.
    let mut title_colors = c;
    if image.is_some()
        && c.background.l >= 0.5
        && game.art_logo.as_deref().is_some_and(|s| !s.is_empty())
    {
        std::mem::swap(&mut title_colors.background, &mut title_colors.foreground);
    }
    let (title, gliding) = render_splash_title(&props, &frame, scene, title_colors, window, cx);
    let title_box = v_flex()
        .absolute()
        .top_0()
        .left(relative(if centered { 0. } else { 0.0615 }))
        .right_0()
        .h(relative(0.89))
        .justify_center()
        .map(|d| {
            if centered {
                d.items_center()
            } else {
                d.items_start()
            }
        })
        .child(title);

    let origin = props.root_spot.clone();
    let root = div()
        .on_children_prepainted(move |children, _, _| origin.set(children.first().copied()))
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
        .child(backdrop(
            image,
            &props,
            scene,
            c,
            title_colors.background,
            centered,
            cx,
        ))
        .child(title_box)
        .child(footer(&props, c, scene, cx))
        .children(gliding);

    if props.leaving && active && !reduced {
        return root
            .with_animation(
                ("bp-launch-splash-out", props.number),
                Animation::new(motion::FADE_OUT),
                |el, t| el.opacity(1. - t),
            )
            .into_any_element();
    }
    let Some(fps) = scene.fps else {
        return root.into_any_element();
    };
    // A single paced redraw for all moving parts. Never schedule a frame
    // for a hidden surface, even if an intermediary window is still open.
    root.with_animation(
        ("bp-launch-splash-in", props.number),
        Animation::new(motion::entry()).repeat().with_max_fps(fps),
        move |el, _| el.opacity(scene.alpha),
    )
    .into_any_element()
}

fn backdrop(
    image: Option<gpui_kit::Img>,
    props: &LaunchSplashRenderProps<'_>,
    scene: Scene,
    c: Colors,
    behind_logo: gpui_kit::Hsla,
    centered: bool,
    cx: &App,
) -> Div {
    let full = || div().absolute().inset_0().overflow_hidden();
    let tint = props
        .game
        .hero_art()
        .and_then(|url| ambient_cached(url, cx))
        .map_or(c.primary, |a| art_tint(a.rgb, cx));
    let layer = |angle, from, to| full().bg(linear_gradient(angle, from, to));
    let shade = |a, x| linear_color_stop(c.background.opacity(a), x);
    let Some(img) = image else {
        return full()
            .child(layer(
                162.,
                linear_color_stop(tint.opacity(0.32), 0.),
                shade(0., 0.66),
            ))
            .child(layer(
                180.,
                shade(0., 0.46),
                linear_color_stop(tint.opacity(0.15), 1.),
            ))
            .child(effects::horizon(tint));
    };
    // Grow the display quad, not the decode dimensions or the cache key.
    let art = img
        .image_cache(props.hero_image_cache)
        .absolute()
        .left(relative(-0.63 * scene.zoom))
        .top(relative(-0.43 * scene.zoom))
        .w(relative(1. + scene.zoom))
        .h(relative(1. + scene.zoom))
        .object_fit(ObjectFit::Cover);
    let art = full().child(art);
    let art = if centered {
        art.child(full().bg(behind_logo.opacity(0.45)))
    } else {
        art.child(layer(
            90.,
            linear_color_stop(behind_logo.opacity(0.73), 0.),
            linear_color_stop(behind_logo.opacity(0.), 0.58),
        ))
    };
    art.child(layer(180., shade(0., 0.72), shade(1., 1.)))
        .child(layer(
            150.,
            linear_color_stop(tint.opacity(0.13), 0.),
            shade(0., 0.55),
        ))
}

fn render_splash_title(
    props: &LaunchSplashRenderProps<'_>,
    frame: &Frame,
    scene: Scene,
    c: Colors,
    window: &Window,
    cx: &mut App,
) -> (AnyElement, Option<AnyElement>) {
    let game = props.game;
    let url = game.art_logo.as_deref().filter(|s| !s.is_empty());
    // Request the same cached image as the header, even while enlarging
    // the quad. A new size bucket would briefly replace the logo with text.
    let source_width = if props.logo_from.is_some() {
        super::HEADER_LOGO_WIDTH
    } else {
        frame.width
    };
    let logo_px = physical_width(rems(source_width), window);
    let Some((url, logo)) =
        url.and_then(|url| art_img(url, logo_px, true, cx).map(|img| (url, img)))
    else {
        let font = (frame.width / 7.).min(frame.height / 2.6).clamp(1.35, 4.0);
        let title = div()
            .max_w(rems(frame.width))
            .when(frame.centered, |d| d.text_center())
            .text_size(rems(font))
            .line_height(rems(font * 1.14))
            .font_extrabold()
            .line_clamp(2)
            .relative()
            .top(rems(0.6 * (1. - scene.glide)))
            .opacity(scene.ui)
            .text_color(c.foreground)
            .child(game.title.clone());
        return (title.into_any_element(), None);
    };
    let media = physical_art_for_game(game, physical_width(rems(frame.height * 2.), window), cx);
    let spot = props.logo_spot.clone();
    let glide = (scene.glide < 1.)
        .then(|| props.logo_from.as_ref()?.get())
        .flatten()
        .and_then(|from| {
            let root = props.root_spot.get()?;
            let to = props.logo_spot.get()?;
            let img = art_img(url, logo_px, true, cx)?;
            let at = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| {
                px(motion::lerp(a.into(), b.into(), scene.glide))
            };
            Some(
                div()
                    .absolute()
                    .left(at(from.origin.x, to.origin.x) - root.origin.x)
                    .top(at(from.origin.y, to.origin.y) - root.origin.y)
                    .w(at(from.size.width, to.size.width))
                    .h(at(from.size.height, to.size.height))
                    .child(
                        img.image_cache(props.image_cache)
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
            )
        });
    let tone = art_logo_tone(url, cx);
    let mut backing = logo_backdrop_for(tone, c.background.l < 0.5);
    if c.background.l >= 0.5 && tone.is_none() {
        backing = irori_ui::components::LogoBackdrop::DarkScrim;
    }
    let composite = logo_with_media_custom(
        logo,
        media,
        frame.height,
        frame.width,
        frame.centered,
        Some(props.image_cache),
        LogoMediaHooks {
            on_logo_bounds: Some(Box::new(move |bounds| spot.set(bounds))),
            backdrop: backing,
            ..Default::default()
        },
    );
    let resting = div()
        .max_w(rems(frame.width))
        .opacity(if glide.is_some() { 0. } else { scene.glide })
        .child(composite);
    (resting.into_any_element(), glide)
}

fn footer(props: &LaunchSplashRenderProps<'_>, c: Colors, scene: Scene, cx: &App) -> Div {
    let label = t("bigpicture.hint.skip");
    let on_skip = props.on_skip.clone();
    let skip = h_flex()
        .id("bp-launch-splash-skip")
        .role(Role::Button)
        .aria_label(label.clone())
        .gap_2()
        .items_center()
        .cursor_pointer()
        .flex_shrink_0()
        .text_size(rems(1.1))
        .child(glyph(GamepadInput::Back, active_kind(cx), c, cx))
        .child(div().text_color(c.foreground.opacity(0.93)).child(label))
        .on_click(move |_, window, cx| on_skip(window, cx));
    let font = if props.compact { 1.35 } else { 1.62 };
    let words = h_flex()
        .min_w_0()
        .gap(rems(0.8))
        .child(
            div()
                .min_w_0()
                .line_clamp(2)
                .text_size(rems(font))
                .line_height(rems(font * 1.18))
                .font_semibold()
                .text_color(c.foreground)
                .child(props.words.clone()),
        )
        .when(
            !props.compact && props.game.runner() != irori_core::Runner::Sideload,
            |d| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(1.1))
                        .text_color(c.foreground.opacity(0.78))
                        .child(store_name(props.game.runner())),
                )
            },
        );
    // Keep the rail stable when the label changes or a launcher reports
    // progress. On narrow screens the text column yields to the skip button.
    let status = h_flex()
        .min_w_0()
        .gap(rems(0.9))
        .child(Bonfire::new(scene, c))
        .child(
            v_flex()
                .min_w_0()
                .w(rems(if props.compact { 22. } else { 26. }))
                .gap(rems(0.42))
                .child(words)
                .child(progress::rail(
                    props.percent,
                    props.process_started,
                    scene,
                    c,
                )),
        );
    h_flex()
        .absolute()
        .left(relative(0.05))
        .right(relative(0.05))
        .bottom(relative(0.064 * scene.ui + 0.049 * (1. - scene.ui)))
        .opacity(scene.ui)
        .items_center()
        .justify_between()
        .gap_3()
        .child(status)
        .child(skip)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn title_stays_above_the_footer_even_on_ultrawide() {
        for (w, h) in [
            (80., 50.),
            (88., 49.5),
            (105., 45.),
            (120., 33.75),
            (32., 36.),
        ] {
            for centered in [false, true] {
                let f = Frame::for_screen(w, h, centered, h < 40.);
                assert!(0.445 * h + f.height / 2. < 0.8 * h);
                assert!(f.width < w * 0.70);
                if !centered {
                    assert!(f.width < w * 0.40);
                }
            }
        }
    }
}
