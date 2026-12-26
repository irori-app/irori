//! Compact game identity and actions shared by the Library and sidebar.
use super::{GameCover, art_img_cover, runner_icon};
use crate::{art::LruImageCache, theme::UiColors};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, menu::PopupMenuItem,
    tooltip::Tooltip, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use std::sync::Arc;

pub const MENU_WIDTH_REM: f32 = 21.5;

/// Full-width first row for a popup with an icon column and fixed menu width.
pub fn menu_banner(width: gpui_kit::Pixels, window: &Window, cx: &App) -> gpui_kit::Div {
    // PopupMenu uses 8 logical pixels of item padding even when rems scale.
    let inset = window.rem_size() * 0.25 + px(8.);
    h_flex()
        .relative()
        // Match both popup widths even when a long title requests more space.
        .w(width)
        .flex_none()
        .overflow_hidden()
        // Left icon and gap occupy one extra rem.
        .ml(-inset - window.rem_size())
        .mr(-inset)
        .mt(rems(-0.25))
        .rounded_t(cx.theme().radius)
}

pub fn game_identity(
    game: &Arc<GameInfo>,
    meta: SharedString,
    dot: Hsla,
    images: &Entity<LruImageCache>,
    width: gpui_kit::Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let full_title = game.title.clone();
    let art = game
        .wide_cover_art()
        .and_then(|url| art_img_cover(url, 640, 184, false, cx));
    menu_banner(width, window, cx)
        .debug_selector(|| "context-banner".into())
        .image_cache(images.clone())
        .bg(c.secondary)
        .px_3()
        .py_2p5()
        .items_center()
        .gap_2p5()
        .when_some(art, |r, img| {
            r.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(img.size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().inset_0().bg(gpui_kit::linear_gradient(
                        90.,
                        gpui_kit::linear_color_stop(c.bg.opacity(0.82), 0.),
                        gpui_kit::linear_color_stop(c.bg.opacity(0.64), 1.),
                    ))),
            )
        })
        .child(
            div()
                .flex_none()
                .rounded(rems(0.5))
                .overflow_hidden()
                .child(GameCover::new(game.clone()).width(rems(2.6)).radius(px(6.))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .id("context-game-title")
                        .w_full()
                        .overflow_hidden()
                        .line_clamp(2)
                        .tooltip(move |w, cx| Tooltip::new(full_title.clone()).build(w, cx))
                        .text_color(c.fg)
                        .child(game.title.clone()),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .text_color(c.fg)
                        .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
                        .child(
                            runner_icon(&game.runner(), IconName::Gamepad2)
                                .xsmall()
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().truncate().text_xs().child(meta)),
                ),
        )
        .into_any_element()
}

pub use irori_ui_kit::components::menu_shortcut::MenuShortcut;

/// The popover dismisses the entire row on click. Only the clicked child runs
/// its command. Confirmation from the keyboard uses the primary action.
pub fn game_actions(primary: MenuShortcut, shortcuts: Vec<MenuShortcut>) -> PopupMenuItem {
    let confirm = primary.handler.clone();
    PopupMenuItem::element(move |_, cx| {
        let c = UiColors::of(cx);
        let handler = primary.handler.clone();
        let stop = primary.icon == IconName::Square;
        let (fill, ink) = if stop {
            (c.danger.opacity(0.15), c.danger)
        } else {
            (c.primary, cx.theme().primary_foreground)
        };
        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .py_1()
            .child(
                h_flex()
                    .id("context-primary")
                    .debug_selector(|| "context-primary".into())
                    .flex_1()
                    .min_w_0()
                    .h(rems(2.))
                    .rounded_full()
                    .bg(fill)
                    .text_color(ink)
                    .text_sm()
                    .font_semibold()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .child(Icon::new(primary.icon).xsmall())
                    .child(div().truncate().child(primary.label.clone()))
                    .on_click(move |e, w, cx| handler(e, w, cx)),
            )
            .children(shortcuts.iter().enumerate().map(|(i, action)| {
                let tip = action.label.clone();
                let handler = action.handler.clone();
                h_flex()
                    .id(("context-quick", i))
                    .debug_selector(move || format!("context-quick-{i}"))
                    .flex_none()
                    .size(rems(2.))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .border_1()
                    .border_color(c.hairline)
                    .text_color(c.fg)
                    .when(action.selected, |d| {
                        d.bg(c.primary.opacity(0.15))
                            .border_color(c.primary.opacity(0.45))
                            .text_color(c.primary)
                    })
                    .hover(move |s| {
                        s.bg(c.primary.opacity(0.21))
                            .border_color(c.primary.opacity(0.6))
                    })
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(Icon::new(action.icon).small())
                    .on_click(move |e, w, cx| handler(e, w, cx))
            }))
    })
    .on_click(move |e, w, cx| {
        if matches!(e, ClickEvent::Keyboard(_)) {
            confirm(e, w, cx)
        }
    })
}
