//! Big Screen preview geometry and dimming shared with game pages.
use crate::{
    layout::HomeLayout,
    types::{HomeFocus, Tab},
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement, RenderImage, Styled,
};
/// Widescreen threshold: 16:10 (1.6) and wider qualify for full-bleed or
/// right-anchored backdrop playback; 4:3, 3:2, 10:9, and vertical clips render
/// inside a native-aspect floating card in `Cinema` and `Shelves`.
const WIDESCREEN_ASPECT: f32 = 1.55;

/// Unfocused cover opacity while a backdrop preview video plays in Cinema or Shelves.
pub const THEATER_TILE_OPACITY: f32 = 0.30;

/// Shelf heading and bottom hints opacity while a backdrop preview video plays.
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

/// Widescreen backdrop check: 16:10+ clips at >= 360p qualify for backdrop
/// playback; narrow (4:3, 3:2, 10:9, vertical) retro clips stay in a crisp
/// native-aspect floating card instead of stretching across 1080p/4K screens.
pub fn is_widescreen_frame(frame: &RenderImage) -> bool {
    let sz = frame.size(0);
    let h = u32::from(sz.height);
    frame_aspect(frame) >= WIDESCREEN_ASPECT && h >= 360
}

/// Fit a `video_aspect` rectangle inside `(max_w, max_h)` without distortion.
pub fn fit_box(max_w: f32, max_h: f32, video_aspect: f32) -> (f32, f32) {
    if max_w <= 0.0 || max_h <= 0.0 || video_aspect <= 0.0 {
        return (0.0, 0.0);
    }
    let w = max_w.min(max_h * video_aspect);
    (w, w / video_aspect)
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
