//! Shared UI building blocks for `Stores -> News` sub-views.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ListAlignment, ListState, ObjectFit, ParentElement as _, Pixels, Rems,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    WeakEntity, Window, canvas, div, hsla, px, relative, rems,
};
use irori_ui::art::LruImageCache;
use irori_ui::components::Placeholder;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible, panel};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::common::{muted_xs, scrim_overlay};

pub(super) struct NewsListState(pub ListState);

impl Default for NewsListState {
    fn default() -> Self {
        Self(ListState::new(0, ListAlignment::Top, px(240.)))
    }
}

pub(super) fn eid(s: String) -> ElementId {
    ElementId::Name(s.into())
}

pub(super) fn is_wide(cell: &Cell<Pixels>, min_rem: f32, window: &Window) -> bool {
    let w = cell.get();
    w <= px(0.) || (w / window.rem_size()) >= min_rem
}

fn width_canvas(tracker: Rc<Cell<Pixels>>) -> AnyElement {
    canvas(
        move |bounds, window, _| {
            if tracker.replace(bounds.size.width) != bounds.size.width {
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

pub(super) fn width_tracked(tracker: Rc<Cell<Pixels>>, child: impl IntoElement) -> Div {
    div()
        .relative()
        .w_full()
        .min_h_0()
        .child(width_canvas(tracker))
        .child(child)
}

pub(super) fn status_dot(size_px: f32, color: Hsla) -> Div {
    div()
        .size(px(size_px))
        .flex_shrink_0()
        .rounded_full()
        .bg(color)
}

pub(super) fn count_badge(count: usize, active: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let dark = cx.theme().mode.is_dark();
    let (bg, fg) = if active {
        (
            c.primary.opacity(0.16),
            legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx),
        )
    } else {
        (c.fg.opacity(if dark { 0.08 } else { 0.06 }), c.muted)
    };
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_semibold()
        .text_color(fg)
        .child(count.to_string())
}

pub(super) fn join_meta(parts: &[&str]) -> SharedString {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
        .into()
}

pub(super) fn art_box(
    url: Option<&str>,
    width: u32,
    images: Option<&Entity<LruImageCache>>,
    icon: Option<(IconName, Rems)>,
    skeleton: bool,
    cx: &mut App,
) -> Div {
    let art = url.map(|u| art_image(u, width, false, cx));
    let c = UiColors::of(cx);
    let inner: AnyElement = match art {
        Some(ArtImage::Ready(mut img)) => {
            if let Some(cache) = images {
                img = img.image_cache(cache);
            }
            img.size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        }
        Some(ArtImage::Loading) if skeleton => {
            Placeholder::default().size_full().into_any_element()
        }
        _ => h_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(c.muted_bg.opacity(0.35))
            .when_some(icon, |el, (name, sz)| {
                el.child(Icon::new(name).size(sz).text_color(c.muted.opacity(0.45)))
            })
            .into_any_element(),
    };
    div().overflow_hidden().child(inner)
}

pub(super) fn news_empty_card(
    icon: IconName,
    tone: Hsla,
    title: SharedString,
    hint: Option<SharedString>,
    action: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let text = v_flex()
        .gap_0p5()
        .child(div().text_sm().font_medium().child(title))
        .when_some(hint, |v, h| v.child(muted_xs(h, cx)));
    panel(cx)
        .w_full()
        .p_6()
        .gap_3()
        .items_start()
        .child(
            h_flex()
                .items_center()
                .gap_2p5()
                .child(icon_halo(icon, tone, rems(2.), cx))
                .child(text),
        )
        .child(action)
        .into_any_element()
}

pub(super) fn clear_filters_card(
    id: &'static str,
    title: SharedString,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let btn = pill_btn(
        id,
        IconName::RotateCcw,
        t("manage.news.clear_filters"),
        false,
    )
    .on_click(on_clear);
    news_empty_card(
        IconName::SearchX,
        UiColors::of(cx).info,
        title,
        None,
        btn,
        cx,
    )
}

pub(super) fn active_control(button: Button, active: bool, cx: &App) -> Button {
    if !active {
        return button;
    }
    let c = UiColors::of(cx);
    button.custom(
        ButtonCustomVariant::new(cx)
            .color(c.primary.opacity(0.16))
            .foreground(legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx))
            .hover(c.primary.opacity(0.23))
            .active(c.primary.opacity(0.30)),
    )
}

pub(super) fn pill_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    primary: bool,
) -> Button {
    let label = label.into();
    let b = Button::new(id)
        .accessibility_label(label.clone())
        .small()
        .min_h(rems(2.))
        .rounded(px(999.))
        .px_3()
        .icon(icon)
        .label(label);
    if primary {
        b.primary().font_semibold()
    } else {
        b.secondary()
    }
}

pub(super) fn icon_btn(id: impl Into<ElementId>, icon: IconName, tip: SharedString) -> Button {
    Button::new(id)
        .small()
        .min_w(rems(2.))
        .min_h(rems(2.))
        .rounded(px(999.))
        .secondary()
        .icon(icon)
        .tooltip(tip.clone())
        .accessibility_label(tip)
}

pub(super) fn dropdown_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    pill_btn(id, icon, label.clone(), false)
        .dropdown_caret(true)
        .tooltip(label)
}

pub(super) fn menu_item<V: 'static>(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    checked: Option<bool>,
    view: &WeakEntity<V>,
    on_pick: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> PopupMenuItem {
    let view = view.clone();
    let mut item = PopupMenuItem::new(label);
    if let Some(ic) = icon {
        item = item.icon(ic);
    }
    if let Some(c) = checked {
        item = item.checked(c);
    }
    item.on_click(move |_, window, cx| {
        let _ = view.update(cx, |this, cx| on_pick(this, window, cx));
    })
}

pub(super) fn open_original_btn(id: &'static str, url: String, primary: bool) -> Button {
    let tip = irori_ui::web_url_display(&url)
        .map(|dest| join_meta(&[t("manage.news.open_original").as_ref(), &dest]));
    pill_btn(
        id,
        IconName::ExternalLink,
        t("manage.news.open_original"),
        primary,
    )
    .debug_selector(move || id.into())
    .when_some(tip, Button::tooltip)
    .on_click(move |_, _, cx| cx.open_url(&url))
}

pub(super) fn scrollable_pane(
    id: &'static str,
    handle: &ScrollHandle,
    pad_right: bool,
    content: impl IntoElement,
) -> Div {
    let inner = div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .track_scroll(handle)
        .when(pad_right, |d| d.pr_1())
        .child(content);
    div()
        .relative()
        .min_h_0()
        .min_w_0()
        .child(inner)
        .vertical_scrollbar(handle)
}

pub(super) fn hero_ink(has_img: bool, sub_alpha: f32, cx: &App) -> (Hsla, Hsla) {
    if has_img {
        (hsla(0., 0., 0.98, 1.0), hsla(0., 0., 0.95, sub_alpha))
    } else {
        let c = UiColors::of(cx);
        (c.fg, c.muted)
    }
}

pub(super) fn overlay_pill(over_hero: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let (bg, border) = if over_hero {
        (hsla(220. / 360., 0.28, 0.06, 0.68), hsla(0., 0., 1., 0.22))
    } else {
        (c.secondary.opacity(0.75), c.hairline)
    };
    h_flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
}

pub(super) fn reader_hero_banner(
    min_h: Rems,
    fallback_bg: Hsla,
    hero_art: Option<ArtImage>,
    images: &Entity<LruImageCache>,
    inner: Div,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let c = UiColors::of(cx);
    let scrim = hsla(220. / 360., 0.28, 0.06, 1.0);
    let mut hero = div()
        .relative()
        .w_full()
        .min_h(min_h)
        .overflow_hidden()
        .when(!dark, |el| {
            el.rounded(theme.radius_lg)
                .border_1()
                .border_color(c.hairline)
        })
        .when(dark, |el| el.border_b_1().border_color(c.hairline))
        .bg(fallback_bg);
    if let Some(ArtImage::Ready(img)) = hero_art {
        let cover = img
            .image_cache(images)
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ObjectFit::Cover);
        hero = hero.child(cover).child(scrim_overlay(
            180.,
            scrim.opacity(0.03),
            scrim.opacity(if dark { 0.95 } else { 0.88 }),
            1.0,
        ));
    }
    hero.child(
        inner
            .relative()
            .w_full()
            .min_h(min_h)
            .justify_end()
            .gap_2p5(),
    )
}

pub(super) fn reader_panel_shell(
    debug_sel: &'static str,
    width_tracker: Rc<Cell<Pixels>>,
    hero: AnyElement,
    body: AnyElement,
    cx: &App,
) -> AnyElement {
    let dark = cx.theme().mode.is_dark();
    panel(cx)
        .debug_selector(move || debug_sel.into())
        .relative()
        .w_full()
        .p_0()
        .gap_0()
        .overflow_hidden()
        .child(width_canvas(width_tracker))
        .child(div().w_full().when(!dark, |d| d.px_3().pt_3()).child(hero))
        .child(body)
        .into_any_element()
}

pub(super) fn reader_body_layout(
    wide: bool,
    pad: Rems,
    prose: Div,
    rail: AnyElement,
    rail_first_narrow: bool,
) -> AnyElement {
    if wide {
        return h_flex()
            .w_full()
            .max_w(rems(80.))
            .mx_auto()
            .justify_center()
            .items_start()
            .gap_6()
            .p(pad)
            .child(prose.flex_1().min_w_0().max_w(rems(50.)))
            .child(rail)
            .into_any_element();
    }
    let prose_el = prose.w_full().max_w(rems(50.)).mx_auto().into_any_element();
    let (first, second) = if rail_first_narrow {
        (rail, prose_el)
    } else {
        (prose_el, rail)
    };
    v_flex()
        .w_full()
        .gap_5()
        .p(pad)
        .child(first)
        .child(second)
        .into_any_element()
}

pub(super) fn bento_split(
    wide: bool,
    ratio: f32,
    lead: AnyElement,
    side: AnyElement,
) -> AnyElement {
    if wide {
        h_flex()
            .w_full()
            .items_stretch()
            .gap_3p5()
            .child(div().flex_basis(relative(ratio)).min_w_0().child(lead))
            .child(
                div()
                    .flex_basis(relative(1.0 - ratio))
                    .min_w_0()
                    .child(side),
            )
            .into_any_element()
    } else {
        v_flex()
            .w_full()
            .gap_3()
            .child(lead)
            .child(side)
            .into_any_element()
    }
}
