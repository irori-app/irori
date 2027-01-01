//! Desktop region callbacks keep native item rendering in the widget crate.
use super::scenes::{Region, Style};
use gpui_kit::{AnyElement, App, IntoElement as _, div};
use irori_core::GameInfo;
use std::sync::Arc;
pub mod stage;
pub const LIMIT: usize = 12;
pub(crate) type Feature = fn(&str, &Arc<GameInfo>, Region, Style, f32, f32, &App) -> AnyElement;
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

/// Desktop spotlight around the host's single native collection.
pub fn spotlight(
    body: AnyElement,
    style: Style,
    game: Option<&Arc<GameInfo>>,
    window: &gpui_kit::Window,
    cx: &App,
) -> AnyElement {
    use super::scenes::Spotlight;
    use crate::i18n::t;
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, Styled as _,
        component::{ActiveTheme as _, v_flex},
        prelude::FluentBuilder as _,
        rems,
    };
    let size = crate::style::visible_size(window);
    let placement = style.spotlight.unwrap_or_default().fit(
        size.width / window.rem_size(),
        size.height / window.rem_size(),
    );

    if let Some(game) = game
        && placement != Spotlight::Off
    {
        let top = placement == Spotlight::Top;
        let cover = crate::components::GameCover::new(game.clone())
            .desktop("shelf", cx)
            .width(rems(if top { 3.5 } else { 8. }));
        let labels = v_flex()
            .min_w_0()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().primary)
                    .child(t("ui.studio.spotlight")),
            )
            .child(div().text_lg().truncate().child(game.title.clone()))
            .children(game.developer.clone().map(|v| {
                div()
                    .text_sm()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(v)
            }))
            .when(!top, |d| {
                d.children(game.description.as_ref().map(|v| {
                    div()
                        .text_sm()
                        .child(v.chars().take(180).collect::<String>())
                }))
            });
        let hero = div()
            .id("library-spotlight")
            .debug_selector(|| "library-spotlight".into())
            .flex()
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .mx_2()
            .my_1()
            .rounded_lg()
            .bg(cx.theme().primary.opacity(0.065))
            .overflow_hidden()
            .when(top, |d| d.h(rems(6.75)).items_center())
            .when(!top, |d| d.flex_col().w(rems(14.)).items_center())
            .child(div().flex_shrink_0().child(cover))
            .child(labels);
        let split = div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .items_stretch()
            .when(top, |d| d.flex_col())
            .when(placement == Spotlight::Right, |d| d.flex_row_reverse())
            .child(hero)
            .child(v_flex().flex_1().min_w_0().min_h_0().child(body));
        split.into_any_element()
    } else {
        body
    }
}
