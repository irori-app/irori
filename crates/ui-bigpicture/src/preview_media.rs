//! Pure Big Picture video preview sizing, HD widescreen backdrop eligibility,
//! Theater Dim policy, and resolution-proportional card rendering primitives.

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, RenderImage, Styled, StyledImage as _, div,
    img, rems,
};

use crate::layout::HomeLayout;
use crate::types::{HomeFocus, Tab};

/// Widescreen threshold: 16:10 (`1.6`) and wider at HD (`>= 720p` or `w >= 1280`)
/// play in the full-bleed / right-anchored backdrop with Theater Dim.
const WIDESCREEN_ASPECT: f32 = 1.55;

/// Unfocused cover opacity while a preview video plays in a Theater Dim layout.
pub const THEATER_TILE_OPACITY: f32 = 0.30;

/// Shelf heading and bottom hints opacity while a preview video plays.
pub const THEATER_CHROME_OPACITY: f32 = 0.50;

pub fn should_theater_dim(
    tab: Tab,
    layout: HomeLayout,
    home_focus: HomeFocus,
    has_blocking_ui: bool,
    backdrop_video_active: bool,
) -> bool {
    backdrop_video_active
        && !has_blocking_ui
        && tab == Tab::Home
        && home_focus == HomeFocus::Games
        && matches!(
            layout,
            HomeLayout::Cinema
                | HomeLayout::Shelves
                | HomeLayout::Showcase
                | HomeLayout::Dock
                | HomeLayout::Crossbar
        )
}

pub fn theater_fade<E: Styled + IntoElement + 'static>(
    el: E,
    dim: bool,
    target: f32,
    id: impl Into<ElementId>,
    cx: &App,
) -> AnyElement {
    if !dim {
        return el.into_any_element();
    }
    if irori_ui::style::reduce_motion(cx) {
        return el.opacity(target).into_any_element();
    }
    el.with_animation(
        id.into(),
        Animation::new(irori_ui::motion::STANDARD).with_easing(gpui_kit::ease_in_out),
        move |el, t| el.opacity(1.0 - (1.0 - target) * t),
    )
    .into_any_element()
}

/// Aspect ratio (`width / height`) of a decoded preview frame, defaulting to 16:9.
pub fn frame_aspect(frame: &RenderImage) -> f32 {
    let sz = frame.size(0);
    let w = u32::from(sz.width) as f32;
    let h = u32::from(sz.height) as f32;
    if w > 0.0 && h > 0.0 {
        w / h
    } else {
        16.0 / 9.0
    }
}

/// Backdrop eligibility: HD widescreen (`aspect >= 1.55 && (h >= 720 || w >= 1280)`),
/// or a widescreen clip filling a small `< 720px` desktop window. All `< 720p`
/// retro/handheld clips and non-widescreen clips stay in a proportional card.
pub fn backdrop_qualifies_size(w: u32, h: u32, window_phys: Option<(u32, u32)>) -> bool {
    if w == 0 || h == 0 || (w as f32 / h as f32) < WIDESCREEN_ASPECT {
        return false;
    }
    if h >= 720 || w >= 1280 {
        return true;
    }
    window_phys.is_some_and(|(win_w, win_h)| {
        win_h > 0 && win_h < 720 && (w.saturating_add(2) >= win_w || h.saturating_add(2) >= win_h)
    })
}

pub fn is_widescreen_frame(frame: &RenderImage, window_phys: Option<(u32, u32)>) -> bool {
    let sz = frame.size(0);
    backdrop_qualifies_size(u32::from(sz.width), u32::from(sz.height), window_phys)
}

/// Fit a `video_aspect` rectangle inside `(max_w, max_h)` without distortion.
pub fn fit_box(max_w: f32, max_h: f32, video_aspect: f32) -> (f32, f32) {
    if max_w <= 0.0 || max_h <= 0.0 || video_aspect <= 0.0 {
        return (0.0, 0.0);
    }
    let w = max_w.min(max_h * video_aspect);
    (w, w / video_aspect)
}

/// Resolution-proportional card size in `rem` fitted inside `(max_w, max_h)`.
/// `< 720p` clips scale gently from native resolution (`16 px/rem`) with a
/// `14 rem` couch-readable floor instead of stretching to fill the container.
pub fn proportional_card_size(frame_w: u32, frame_h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    if max_w <= 0.0 || max_h <= 0.0 {
        return (0.0, 0.0);
    }
    if frame_w == 0 || frame_h == 0 {
        return fit_box(max_w, max_h, 16.0 / 9.0);
    }
    let aspect = frame_w as f32 / frame_h as f32;
    if frame_h >= 720 || frame_w >= 1280 {
        return fit_box(max_w, max_h, aspect);
    }
    let scale = if frame_h <= 240 {
        1.75
    } else if frame_h <= 360 {
        1.35
    } else {
        1.15
    };
    let mut target_w = (frame_w as f32 / 16.0) * scale;
    let mut target_h = (frame_h as f32 / 16.0) * scale;
    let longest = target_w.max(target_h);
    if longest < 14.0 && longest > 0.0 {
        let lift = 14.0 / longest;
        target_w *= lift;
        target_h *= lift;
    }
    fit_box(max_w.min(target_w), max_h.min(target_h), aspect)
}

/// Width in logical pixels for a right-anchored full-height backdrop video when
/// the screen is wider than the video (e.g. 21:9 playing 16:9). Returns `None`
/// when full-bleed cover fits the viewport directly.
pub fn backdrop_preview_width(screen_w: f32, screen_h: f32, video_aspect: f32) -> Option<f32> {
    if screen_w <= 0.0 || screen_h <= 0.0 || video_aspect <= 0.0 {
        return None;
    }
    let screen_aspect = screen_w / screen_h;
    if screen_aspect > video_aspect * 1.01 {
        Some((screen_h * video_aspect).min(screen_w))
    } else {
        None
    }
}

/// Native-aspect resolution-proportional rounded preview card inside `(max_w, max_h)` rems.
pub fn preview_card_element(
    frame: Arc<RenderImage>,
    max_w: f32,
    max_h: f32,
    radius: Pixels,
    border: Hsla,
) -> AnyElement {
    let sz = frame.size(0);
    let (w, h) = proportional_card_size(u32::from(sz.width), u32::from(sz.height), max_w, max_h);
    div()
        .debug_selector(|| "bp-hybrid-preview-card".into())
        .flex_shrink_0()
        .w(rems(w))
        .h(rems(h))
        .rounded(radius)
        .overflow_hidden()
        .border_1()
        .border_color(border)
        .shadow_lg()
        .child(
            img(frame)
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

/// Non-blocking centered stage overlay wrapping `card` (with optional background veil).
pub fn centered_stage_preview_overlay(card: AnyElement, veil_bg: Option<Hsla>) -> AnyElement {
    div()
        .debug_selector(|| "bp-stage-preview-overlay".into())
        .absolute()
        .inset_0()
        .when_some(veil_bg, |d, bg| d.bg(bg))
        .flex()
        .items_center()
        .justify_center()
        .child(card)
        .into_any_element()
}
