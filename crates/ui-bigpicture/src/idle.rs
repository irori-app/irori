//! Idle screen transitions and rendering. Consumers supply just the current slide.
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, div, linear_color_stop, linear_gradient, rems,
};
use irori_core::GameInfo;
use irori_core::big_picture_prefs::IdleScreen;
use irori_ui::components::art_img;
use irori_ui::i18n::t;
use std::time::{Duration, Instant};

use super::glyphs::{active_kind, glyph};
use crate::{colors::Colors, types::clock_text};
use irori_ui::gamepad::GamepadInput;

/// How long each picture of the slideshow stays.
pub const SLIDE: Duration = Duration::from_secs(10);
/// Width the slideshow's art is asked for, in pixels.
const ART_WIDTH: u32 = 1920;

/// What the timer does next: show the screen now, or wait this long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Show,
    Wait(Duration),
    /// The screen is showing and nothing changes on it, or it is off.
    Stop,
    /// Show the next picture.
    Slide,
}

/// The timer's next step (pure, see the module docs).
pub fn next(
    after: Option<Duration>,
    showing: bool,
    screen: IdleScreen,
    last_input: Instant,
    now: Instant,
) -> Next {
    let Some(after) = after else {
        return Next::Stop;
    };
    if showing {
        return match screen {
            IdleScreen::Slideshow => Next::Slide,
            IdleScreen::Dim => Next::Stop,
        };
    }
    let due = last_input + after;
    if now >= due {
        Next::Show
    } else {
        Next::Wait(due - now)
    }
}

/// Wrap a slideshow index forward or backward across `len` slides.
pub fn step_slide(cur: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = cur % len;
    if forward {
        (cur + 1) % len
    } else {
        (cur + len - 1) % len
    }
}

pub fn render<V: 'static>(
    game: Option<&GameInfo>,
    c: Colors,
    wake: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let art = game
        .as_ref()
        .and_then(|g| g.hero_art())
        .and_then(|url| art_img(url, ART_WIDTH, false, cx));
    let kind = active_kind(cx);
    let hint_pill = |input: GamepadInput, label: gpui_kit::SharedString| {
        h_flex()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1()
            .rounded_full()
            .bg(c.popover.opacity(0.74))
            .border_1()
            .border_color(c.border.opacity(0.45))
            .text_sm()
            .text_color(c.foreground.opacity(0.9))
            .child(glyph(input, kind, c, cx))
            .child(label)
    };
    let caption = v_flex()
        .absolute()
        .left(rems(4.))
        .bottom(rems(3.0))
        .right(rems(4.))
        .gap_2()
        .child(
            div()
                .text_3xl()
                .font_weight(gpui_kit::FontWeight::BOLD)
                .child(clock_text()),
        )
        .when_some(game.as_ref(), |d, g| {
            d.child(
                div()
                    .text_xl()
                    .text_color(c.muted_foreground)
                    .truncate()
                    .child(g.title.clone()),
            )
            .child(
                h_flex()
                    .pt_1()
                    .gap_2p5()
                    .items_center()
                    .child(hint_pill(
                        GamepadInput::Confirm,
                        t("bigpicture.idle.hint_open"),
                    ))
                    .child(hint_pill(
                        GamepadInput::NextPage,
                        t("bigpicture.idle.hint_browse"),
                    ))
                    .child(hint_pill(
                        GamepadInput::Back,
                        t("bigpicture.idle.hint_wake"),
                    )),
            )
        });
    div()
        .id("big-picture-idle")
        .absolute()
        .inset_0()
        .size_full()
        .occlude()
        .bg(c.background.opacity(if art.is_some() { 1. } else { 0.92 }))
        .on_mouse_down(
            gpui_kit::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                wake(this, cx);
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, _: &gpui_kit::MouseMoveEvent, _, cx| {
                wake(this, cx);
            }),
        )
        .when_some(art, |d, img| {
            d.child(
                img.absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.8),
            )
        })
        // The clock and title read over the art's bottom.
        .child(div().absolute().inset_0().size_full().bg(linear_gradient(
            0.,
            linear_color_stop(c.background.opacity(0.9), 0.),
            linear_color_stop(c.background.opacity(0.), 0.5),
        )))
        .child(caption)
        .into_any_element()
}
#[cfg(test)]
#[path = "idle_tests.rs"]
mod tests;
