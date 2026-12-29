//! The contact and the conversation header share a portrait and presence marker.
use super::{AVATAR_REMS, FriendsDialog, ROW_REMS};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

/// Stable accents distinguish missing portraits, independently of availability.
pub(super) fn accent(name: &str, cx: &App) -> Hsla {
    let theme = cx.theme();
    let seed = name
        .bytes()
        .fold(0u32, |v, c| v.wrapping_mul(31).wrapping_add(u32::from(c)));
    match seed % 6 {
        0 => theme.info,
        1 => theme.primary,
        2 => theme.magenta,
        3 => theme.cyan,
        4 => theme.warning,
        _ => theme.success,
    }
}

pub(super) fn portrait(
    name: &str,
    url: &str,
    dot: Option<Hsla>,
    side: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let size = rems(side);
    let art = (!url.is_empty())
        .then(|| art_img(url, physical_width(size, window), false, cx))
        .flatten();
    let theme = cx.theme();
    let tint = accent(name, cx);
    let fill = theme.background.blend(tint.opacity(0.19));
    let ink = legible(tint, &[fill], TEXT_CONTRAST, cx);
    let edge = theme.background;
    let initial = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    div()
        .relative()
        .size(size)
        .flex_shrink_0()
        .child(
            h_flex()
                .size(size)
                .justify_center()
                .items_center()
                .bg(fill)
                .text_color(ink)
                .rounded_full()
                .overflow_hidden()
                .font_semibold()
                .when(art.is_none(), |d| d.child(initial))
                .when_some(art, |d, img| {
                    d.child(img.size_full().object_fit(ObjectFit::Cover))
                }),
        )
        .when_some(dot, |d, color| {
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(rems(0.74))
                    .border_2()
                    .border_color(edge)
                    .rounded_full()
                    .bg(color),
            )
        })
        .into_any_element()
}

pub(super) struct Person<'a> {
    pub selector: String,
    pub avatar: &'a str,
    pub name: String,
    pub status: SharedString,
    pub color: Hsla,
    pub favorite: bool,
    pub steam: Option<u64>,
    pub brand: Option<Icon>,
}

impl FriendsDialog {
    pub(super) fn render_friend_row(
        &self,
        person: Person<'_>,
        trailing: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Person {
            selector,
            avatar,
            name,
            status,
            color,
            favorite,
            steam,
            brand,
        } = person;
        let face = portrait(&name, avatar, Some(color), AVATAR_REMS, window, cx);
        let theme = cx.theme();
        let star = theme.warning;
        let playing = color == theme.success;
        let muted = theme.muted_foreground;
        let text = if playing {
            legible(
                color,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            )
        } else {
            muted
        };
        let name_ink = if color == muted {
            muted
        } else {
            theme.foreground
        };
        let fav_selector = selector.replace("-friend-", "-friend-fav-");
        let identity = h_flex()
            .id("friends-identity")
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_3()
            .items_center()
            .when_some(steam, |d, id| {
                let tip = t("manage.friends.message");
                d.keyboard_focusable(cx)
                    .aria_label(format!("{tip} · {name}"))
                    .debug_selector(move || format!("friend-conversation-{id}"))
                    .cursor_pointer()
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(tip.clone(), w, cx))
                    .on_click(cx.listener(move |this, _, w, cx| this.message(id, w, cx)))
            })
            .child(face)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .line_height(rems(1.22))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .min_w_0()
                                    .font_semibold()
                                    .text_color(name_ink)
                                    .child(name),
                            )
                            .when_some(brand, |d, logo| d.child(logo.small().flex_shrink_0()))
                            .when(favorite, |d| {
                                d.child(
                                    div()
                                        .debug_selector(move || fav_selector.clone())
                                        .flex()
                                        .flex_shrink_0()
                                        .child(
                                            Icon::new(IconName::StarFill).xsmall().text_color(star),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .text_sm()
                            .text_color(text)
                            .child(div().min_w_0().truncate().child(status)),
                    ),
            );
        h_flex()
            .id(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .h(rems(ROW_REMS))
            .items_center()
            .gap_1()
            .pl_3()
            .pr_1()
            .child(identity)
            .children(trailing)
            .into_any_element()
    }
}
