//! The contact and the conversation header share a portrait and presence marker.
use super::{AVATAR_REMS, FriendsDialog, FriendsSource};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::game_log::find_highlight_ranges;
use irori_ui::i18n::t;
use irori_ui::style::highlighted_text;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

/// Stable accents distinguish missing portraits, independently of availability.
pub(super) fn seed(name: &str) -> u32 {
    name.bytes()
        .fold(0u32, |v, c| v.wrapping_mul(31).wrapping_add(u32::from(c)))
}
fn accent(name: &str, cx: &App) -> Hsla {
    let theme = cx.theme();
    match seed(name) % 6 {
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
    draw_portrait(name, url, dot, side, false, window, cx)
}

pub(super) fn compact_portrait(
    name: &str,
    url: &str,
    dot: Option<Hsla>,
    side: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    draw_portrait(name, url, dot, side, true, window, cx)
}

fn draw_portrait(
    name: &str,
    url: &str,
    dot: Option<Hsla>,
    side: f32,
    compact: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let size = rems(side);
    let art = (!url.is_empty())
        .then(|| art_img(url, physical_width(size, window), false, cx))
        .flatten();
    let theme = cx.theme();
    let tint = accent(name, cx);
    let start = theme.background.blend(tint.opacity(0.38));
    let end = theme.background.blend(tint.opacity(0.12));
    let wash = linear_gradient(
        145.,
        linear_color_stop(start, 0.),
        linear_color_stop(end, 1.),
    );
    let ink = legible(theme.foreground, &[start, end], TEXT_CONTRAST, cx);
    let edge = theme.background;
    let content = match (art, compact) {
        (Some(image), true) => {
            let key = seed(name);
            image
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_loading(move || super::mini::avatar(key))
                .with_fallback(move || super::mini::avatar(key))
                .into_any_element()
        }
        (Some(image), false) => image
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        (None, true) => super::mini::avatar(seed(name)),
        (None, false) => name
            .trim()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default()
            .into_any_element(),
    };
    div()
        .relative()
        .size(size)
        .flex_shrink_0()
        .child(
            h_flex()
                .size(size)
                .justify_center()
                .items_center()
                .bg(wash)
                .text_color(ink)
                .rounded_full()
                .overflow_hidden()
                .font_semibold()
                .child(content),
        )
        .when_some(dot, |d, color| {
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(rems(0.81))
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
    pub game: Option<&'a str>,
    pub color: Hsla,
    pub favorite: bool,
    pub steam: Option<u64>,
    pub brand: Option<FriendsSource>,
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
            game,
            color,
            favorite,
            steam,
            brand,
        } = person;
        let face = portrait(&name, avatar, Some(color), AVATAR_REMS, window, cx);
        let theme = cx.theme();
        let star = theme.warning;
        let game = game.map(str::trim).filter(|g| !g.is_empty());
        let playing = game.is_some();
        let query = self.search.read(cx).value();
        let tint = theme.primary.opacity(0.22);
        let name_ranges = find_highlight_ranges(&name, &query);
        let detail = game.unwrap_or(&status);
        let hits = find_highlight_ranges(detail, &query);

        let secondary = if hits.is_empty() {
            game.map(|g| SharedString::from(g.to_owned()))
                .unwrap_or_else(|| status.clone())
                .into_any_element()
        } else {
            let hit_selector = format!("{selector}-hit");
            div()
                .debug_selector(move || hit_selector.clone())
                .min_w_0()
                .truncate()
                .child(highlighted_text(detail.to_owned(), hits, tint))
                .into_any_element()
        };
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
                    .aria_label(format!("{tip} · {name} · {status}"))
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
                    .line_height(rems(1.26))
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
                                    .child(highlighted_text(name, name_ranges, tint)),
                            )
                            .when_some(brand, |d, source| d.child(source.mark(0.88, theme.info)))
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
                            .when(playing, |row| {
                                row.child(Icon::new(IconName::Gamepad2).small().flex_shrink_0())
                            })
                            .child(div().min_w_0().truncate().child(secondary)),
                    ),
            );
        h_flex()
            .id(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .h(rems(self.row_height()))
            .items_center()
            .gap_1()
            .pl_3()
            .pr_1()
            .child(identity)
            .children(trailing)
            .into_any_element()
    }
}
