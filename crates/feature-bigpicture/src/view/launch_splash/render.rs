//! How the launch splash looks: the game's hero art under a veil, its logo,
//! the launch status over a thin bar, and the cancel prompt, laid out as
//! Centred (logo in the middle) or Cinema (bottom-left corner).
//!
//! Store wordmarks are drawn for dark backdrops, so light themes show the
//! title instead, as the game page does.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, Div, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, point, px, relative, rems,
};
use irori_core::big_picture_prefs::LaunchSplashLayout;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::visible_size;

use super::super::glyphs::{active_kind, glyph};
use super::super::{BigPictureView, Colors};
use super::status_line;
use crate::gamepad::GamepadInput;
use crate::text::store_name;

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
/// Where the cancel prompt sits above the bottom edge, in rem.
const CANCEL_BOTTOM: f32 = 3.0;

impl BigPictureView {
    pub(in crate::view) fn render_launch_splash(
        &self,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let splash = self.launch_splash.as_ref()?;
        let game = &splash.game;
        let layout = splash.layout;
        let frame = if layout == LaunchSplashLayout::Cinema {
            CINEMA
        } else {
            CENTRED
        };
        let scale = if self.metrics(window).compact {
            COMPACT_LOGO
        } else {
            1.0
        };
        let (logo_h, logo_max_w) = (frame.logo_h * scale, frame.logo_max_w * scale);

        // The page's backdrop asks for the hero art at this width, so the
        // splash reuses the copy already decoded for it.
        let art_width = (f32::from(visible_size(window).width) * window.scale_factor())
            .round()
            .clamp(640.0, 3840.0) as u32;
        let art = game
            .hero_art()
            .and_then(|url| art_img(url, art_width, false, cx));
        let is_dark = c.background.l < 0.5;
        let logo = game
            .art_logo
            .as_deref()
            .filter(|url| is_dark && !url.is_empty())
            .and_then(|url| art_img(url, physical_width(rems(logo_max_w), window), true, cx));
        let title = match logo {
            Some(logo) => logo
                .image_cache(&self.image_cache)
                .h(rems(logo_h))
                .max_w(rems(logo_max_w))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => div()
                .max_w(rems(logo_max_w + 8.0))
                .when(layout != LaunchSplashLayout::Cinema, |d| d.text_center())
                .text_size(rems(3.2 * scale))
                .line_height(rems(3.6 * scale))
                .font_extrabold()
                .line_clamp(2)
                .text_color(c.foreground)
                .child(game.title.clone())
                .into_any_element(),
        };

        let status = {
            let statuses = models(cx).statuses.read(cx);
            let live = statuses.get(&game.id());
            let percent = live
                .filter(|s| s.kind.is_busy())
                .and_then(|s| s.progress.as_ref())
                .and_then(|p| p.percent);
            (status_line(live), percent)
        };
        let bar = launch_bar(frame.bar_w, status.1, c);
        let words = status_words(status.0, store_name(game.runner()), c);

        let content = match layout {
            LaunchSplashLayout::Cinema => v_flex()
                .absolute()
                .left(rems(4.5))
                .right(rems(4.5))
                .bottom(rems(7.2))
                .items_start()
                .child(title)
                .child(words.mt(rems(1.25)))
                .child(bar.mt(rems(0.875))),
            _ => v_flex()
                .absolute()
                .inset_0()
                .px(rems(4.0))
                .items_center()
                .justify_center()
                .child(title)
                .child(bar.mt(rems(1.375)))
                .child(words.mt(rems(1.0))),
        };

        Some(
            div()
                .id("bp-launch-splash")
                .role(Role::Status)
                .aria_label(SharedString::from(game.title.clone()))
                .absolute()
                .inset_0()
                .size_full()
                .overflow_hidden()
                .occlude()
                .bg(c.background)
                .when_some(art, |d, art| {
                    d.child(
                        art.image_cache(&self.hero_image_cache)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                })
                .map(|d| veil(d, layout, c))
                .child(content)
                .child(self.render_splash_cancel(layout, c, cx))
                .into_any_element(),
        )
    }

    /// "Ⓑ Cancel", with the glyph of the controller in hand (or the key).
    fn render_splash_cancel(
        &self,
        layout: LaunchSplashLayout,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = t("bigpicture.hint.cancel");
        let prompt = h_flex()
            .id("bp-launch-splash-cancel")
            .role(Role::Button)
            .aria_label(label.clone())
            .gap_2()
            .items_center()
            .cursor_pointer()
            .text_base()
            .child(glyph(GamepadInput::Back, active_kind(cx), c, cx))
            .child(div().text_color(c.foreground.opacity(0.85)).child(label))
            .on_click(cx.listener(|this, _, _, cx| this.cancel_from_launch_splash(cx)));
        let row = h_flex()
            .absolute()
            .bottom(rems(CANCEL_BOTTOM))
            .left_0()
            .right_0();
        match layout {
            LaunchSplashLayout::Cinema => row.px(rems(3.5)).justify_end(),
            _ => row.justify_center(),
        }
        .child(prompt)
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
/// reports it, otherwise a segment that says "working" without a number.
fn launch_bar(width: f32, percent: Option<f32>, c: Colors) -> Div {
    let (left, fill) = match percent {
        Some(p) => (0.0, (p / 100.0).clamp(0.0, 1.0)),
        None => (0.31, 0.38),
    };
    div()
        .relative()
        .w(rems(width))
        .max_w_full()
        .h(rems(0.25))
        .rounded_full()
        .bg(c.foreground.opacity(0.14))
        .child(
            div()
                .absolute()
                .top_0()
                .left(relative(left))
                .w(relative(fill))
                .h_full()
                .rounded_full()
                .bg(c.primary)
                .shadow(vec![BoxShadow {
                    color: c.primary.opacity(0.65),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                    inset: false,
                }]),
        )
}
