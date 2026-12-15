//! Shared layout helpers and unified read-only Details & Compatibility block
//! for the Big Picture Game Page.

pub(crate) mod tabs;

pub(crate) use tabs::raw_install_size;

use gpui_kit::component::v_flex;
use gpui_kit::{Div, ParentElement as _, SharedString, Styled as _, div, rems};
#[cfg(test)]
use irori_core::GameInfo;

use crate::view::Colors;

/// Best landscape artwork for a game: screenshot first, then hero art, falling
/// back to wide cover art.
#[cfg(test)]
pub(crate) fn preview_art(game: &GameInfo) -> Option<&str> {
    game.extra
        .as_ref()
        .and_then(|e| e.screenshots.first().map(String::as_str))
        .filter(|s| !s.is_empty())
        .or_else(|| game.hero_art())
        .or_else(|| game.wide_cover_art())
}

/// Shorten a long install path to its last two segments (`.../common/Crisol`).
pub(crate) fn shorten_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let sep = if trimmed.contains('\\') && !trimmed.contains('/') {
        '\\'
    } else {
        '/'
    };
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [.., parent, leaf] if parts.len() > 2 => format!("...{sep}{parent}{sep}{leaf}"),
        _ => trimmed.to_string(),
    }
}

pub(crate) fn col() -> Div {
    v_flex().w_full().min_w_0()
}

pub(crate) fn trunc(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}

pub(crate) fn card_box(c: Colors) -> Div {
    let dark = c.background.l < 0.5;
    let fill = if dark {
        c.popover.opacity(0.64)
    } else {
        c.muted.opacity(0.88)
    };
    let border = c.foreground.opacity(if dark { 0.11 } else { 0.10 });
    col()
        .rounded(rems(0.95))
        .bg(fill)
        .border_1()
        .border_color(border)
}

#[cfg(test)]
mod tests;
