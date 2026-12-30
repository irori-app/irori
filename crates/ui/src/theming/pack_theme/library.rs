//! Desktop region callbacks keep native item rendering in the widget crate.
use super::scenes::{Region, Style};
use gpui_kit::{AnyElement, App, IntoElement as _, div};
use irori_core::GameInfo;
use std::sync::Arc;
pub const LIMIT: usize = 12;
pub type Feature = fn(&str, &Arc<GameInfo>, Region, Style, f32, f32, &App) -> AnyElement;
pub(crate) type Strip = fn(&str, Region, Style, &[Arc<GameInfo>], f32, f32, &App) -> AnyElement;
pub fn feature(
    id: &str,
    g: &Arc<GameInfo>,
    r: Region,
    s: Style,
    w: f32,
    h: f32,
    cx: &App,
) -> AnyElement {
    crate::hooks::addons::hook(cx, |a| a.region_feature).map_or_else(
        || div().into_any_element(),
        |draw| draw(id, g, r, s, w, h, cx),
    )
}
pub fn strip(
    id: &str,
    r: Region,
    s: Style,
    games: &[Arc<GameInfo>],
    w: f32,
    h: f32,
    cx: &App,
) -> AnyElement {
    crate::hooks::addons::hook(cx, |a| a.region_strip).map_or_else(
        || div().into_any_element(),
        |draw| draw(id, r, s, games, w, h, cx),
    )
}
