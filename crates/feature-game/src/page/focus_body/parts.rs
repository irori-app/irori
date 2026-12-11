//! Building blocks of the Focus body: its two tracks, and the cards'
//! header, value, capsule and path pill pieces.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Hsla, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::t;

use super::super::details::shorten_install_path;
use super::{CAPSULE_ROW_REM, CARD_HEADER_REM};

/// Lay `main` and `side` out as the Focus body's two tracks: the main column
/// beside the inspector, or stacked. Every two-track row uses it, so their
/// column edges line up.
pub(super) fn focus_tracks(
    two_col: bool,
    side_w: f32,
    main: AnyElement,
    side: AnyElement,
) -> AnyElement {
    let main = v_flex().flex_1().min_w_0().w_full().child(main);
    if !two_col {
        let side = v_flex().w_full().child(side);
        return v_flex()
            .w_full()
            .gap_5()
            .child(main)
            .child(side)
            .into_any_element();
    }
    let side = v_flex().w(rems(side_w)).flex_shrink_0().child(side);
    h_flex()
        .w_full()
        .items_start()
        .gap_5()
        .child(main)
        .child(side)
        .into_any_element()
}

/// A card's header: an optional semantic icon halo, its label, and any buttons or pills at the end.
pub(super) fn card_header(
    label: impl Into<SharedString>,
    icon: Option<(IconName, Hsla)>,
    trailing: impl IntoIterator<Item = AnyElement>,
    muted: Hsla,
) -> AnyElement {
    let lead = icon.map(|(name, color)| {
        div()
            .size(rems(1.4))
            .flex_shrink_0()
            .rounded_full()
            .bg(color.opacity(0.15))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(name).xsmall().text_color(color))
    });
    h_flex()
        .w_full()
        .h(rems(CARD_HEADER_REM))
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_1p5()
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .children(lead)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(label.into()),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .children(trailing),
        )
        .into_any_element()
}

/// A card's headline value, in the same type on every card.
pub(super) fn card_value(value: impl Into<SharedString>, color: Hsla, cx: &App) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .text_lg()
        .font_extrabold()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(color)
        .child(value.into())
        .into_any_element()
}

/// A card: header and value at the top, `footer` pinned to the bottom, so
/// cards of one row line up however tall the tallest is.
pub(super) fn card(
    panel: gpui_kit::Div,
    header: AnyElement,
    value: AnyElement,
    footer: AnyElement,
) -> gpui_kit::Div {
    panel
        .flex_1()
        .p_3()
        .gap_2()
        .child(header)
        .child(value)
        .child(div().flex_1())
        .child(footer)
}

/// A folder path in a pill, shortened, with the full path as tooltip:
/// clicking it opens the folder, and its copy button copies the full path.
#[allow(clippy::too_many_arguments)] // Two ids plus the pill's own parts.
pub(super) fn path_pill(
    id: &'static str,
    copy_id: &'static str,
    icon: IconName,
    path: &std::path::Path,
    muted: bool,
    tooltip: Option<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let full: SharedString = path.display().to_string().into();
    let tip = tooltip.map_or_else(|| full.clone(), |t| format!("{t}\n{full}").into());
    let mut btn = Button::new(id)
        .xsmall()
        .ghost()
        .rounded_full()
        .flex_1()
        .min_w_0()
        .icon(Icon::new(icon).xsmall().text_color(theme.primary))
        .label(shorten_install_path(path))
        .tooltip(tip)
        .on_click(on_click);
    if muted {
        btn = btn.opacity(0.6);
    }
    let copy = Button::new(copy_id)
        .xsmall()
        .ghost()
        .rounded_full()
        .flex_shrink_0()
        .icon(IconName::Copy)
        .accessibility_label(t("game.compat.copy_path"))
        .tooltip(t("game.compat.copy_path"))
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(full.to_string()));
            window.push_notification(Notification::success(t("game.compat.path_copied")), cx);
        });
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .rounded_full()
        .bg(theme.secondary.opacity(0.6))
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .px_1()
        .child(btn)
        .child(copy)
        .into_any_element()
}

/// One line: the label, then the value, which truncates first.
pub(super) fn mini_capsule(
    value: SharedString,
    label: SharedString,
    muted: Hsla,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let hairline = irori_ui::surface::hairline_color(cx);
    h_flex()
        .flex_1()
        .min_w_0()
        .h(rems(CAPSULE_ROW_REM))
        .items_center()
        .justify_between()
        .gap_1p5()
        .px_2p5()
        .rounded(rems(0.6))
        .bg(theme.secondary.opacity(0.55))
        .border_1()
        .border_color(hairline)
        .child(
            div()
                .flex_shrink_0()
                .text_size(rems(0.66))
                .text_color(muted)
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_bold()
                .font_family(mono)
                .text_color(text)
                .child(value),
        )
        .into_any_element()
}

pub(in crate::page) fn header_pill(
    label: SharedString,
    accent: Option<Hsla>,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let border = accent.unwrap_or_else(|| irori_ui::surface::hairline_color(cx));
    div()
        .flex_shrink_0()
        .px_2()
        .py(px(1.))
        .rounded_full()
        .bg(theme.secondary.opacity(0.75))
        .border_1()
        .border_color(border)
        .text_xs()
        .font_bold()
        .font_family(mono)
        .text_color(text)
        .child(label)
        .into_any_element()
}
