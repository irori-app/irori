//! Building blocks of the Focus body: its two tracks, and the cards'
//! header, value, capsule and path pill pieces.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, rems,
};
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use super::super::details::shorten_install_path;
use super::super::ui::{between_row, pill_shell, trunc_xs};
use super::{CAPSULE_ROW_REM, CARD_HEADER_REM};

/// Lay `main` and `side` out as the Focus body's two tracks: the main column
/// beside the inspector, or stacked.
pub(super) fn focus_tracks(
    two_col: bool,
    side_w: f32,
    main: AnyElement,
    side: AnyElement,
) -> AnyElement {
    let main = v_flex().flex_1().min_w_0().w_full().child(main);
    if !two_col {
        return v_flex()
            .w_full()
            .gap_5()
            .child(main)
            .child(v_flex().w_full().child(side))
            .into_any_element();
    }
    h_flex()
        .w_full()
        .items_start()
        .gap_5()
        .child(main)
        .child(v_flex().w(rems(side_w)).flex_shrink_0().child(side))
        .into_any_element()
}

/// A card's header: an optional semantic icon halo, its label, and any trailing elements.
pub(super) fn card_header(
    label: impl Into<SharedString>,
    icon: Option<(IconName, Hsla)>,
    trailing: impl IntoIterator<Item = AnyElement>,
    muted: Hsla,
    cx: &App,
) -> AnyElement {
    let lead = icon.map(|(name, color)| icon_halo(name, color, rems(1.4), cx));
    between_row()
        .h(rems(CARD_HEADER_REM))
        .flex_shrink_0()
        .gap_1p5()
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .children(lead)
                .child(trunc_xs(label, muted).font_semibold()),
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

/// A card's headline value as a configurable [`gpui_kit::Div`], in the same
/// type on every card.
fn card_value_text(value: impl Into<SharedString>, color: Hsla, cx: &App) -> gpui_kit::Div {
    div()
        .text_lg()
        .font_extrabold()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(color)
        .child(value.into())
}

/// A card's headline value, in the same type on every card.
pub(super) fn card_value(value: impl Into<SharedString>, color: Hsla, cx: &App) -> AnyElement {
    card_value_text(value, color, cx)
        .min_w_0()
        .truncate()
        .into_any_element()
}

/// Unplayed HowLongToBeat headline row: keeps the completion duration
/// (`flex_shrink_0`) intact while allowing the trailing localized milestone
/// label to truncate gracefully with an ellipsis.
pub(in crate::page) fn unplayed_hltb_value(
    hours_text: impl Into<SharedString>,
    label: impl Into<SharedString>,
    text: Hsla,
    muted: Hsla,
    cx: &App,
) -> AnyElement {
    let hours_text: SharedString = hours_text.into();
    let label: SharedString = label.into();
    let tip: SharedString = format!("{label}: {hours_text}").into();
    h_flex()
        .id("bento-hltb-unplayed")
        .debug_selector(|| "bento-hltb-unplayed".into())
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .items_baseline()
        .gap_2()
        .tooltip(move |window, cx| irori_ui::tooltip::plain(tip.clone(), window, cx))
        .child(
            card_value_text(hours_text, text, cx)
                .debug_selector(|| "bento-hltb-unplayed-hours".into())
                .flex_shrink_0()
                .max_w_full()
                .truncate(),
        )
        .child(
            trunc_xs(label, muted)
                .debug_selector(|| "bento-hltb-unplayed-label".into())
                .font_medium(),
        )
        .into_any_element()
}

/// A card: header and value at the top, `footer` pinned to the bottom.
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

/// Compact ghost copy-path icon button with clipboard write and toast feedback.
pub(in crate::page) fn copy_path_button(id: &'static str, full: SharedString) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(IconName::Copy)
        .accessibility_label(t("game.compat.copy_path"))
        .tooltip(t("game.compat.copy_path"))
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(full.to_string()));
            window.push_notification(Notification::success(t("game.compat.path_copied")), cx);
        })
}

/// A folder path in a pill, shortened, with the full path as tooltip:
/// clicking it opens the folder, and its copy button copies the full path.
pub(super) fn path_pill(
    ids: (&'static str, &'static str),
    icon: IconName,
    path: &std::path::Path,
    label_override: Option<SharedString>,
    pending_tip: Option<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let full: SharedString = path.display().to_string().into();
    let muted = pending_tip.is_some();
    let tip = pending_tip.map_or_else(|| full.clone(), |t| format!("{t}\n{full}").into());
    let btn = Button::new(ids.0)
        .xsmall()
        .ghost()
        .rounded_full()
        .flex_1()
        .min_w_0()
        .icon(Icon::new(icon).xsmall().text_color(c.primary))
        .label(label_override.unwrap_or_else(|| shorten_install_path(path).into()))
        .tooltip(tip)
        .when(muted, |b| b.opacity(0.6))
        .on_click(on_click);
    let copy = copy_path_button(ids.1, full).rounded_full().flex_shrink_0();
    pill_shell(c.secondary.opacity(0.6), c.hairline)
        .w_full()
        .min_w_0()
        .px_1()
        .child(btn)
        .child(copy)
        .into_any_element()
}

/// Configured ScummVM target in a compact monospace pill with a one-click copy
/// button and full-name tooltip.
pub(super) fn scummvm_target_pill(target: &str, text: Hsla, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let full: SharedString = target.to_string().into();
    let tip = full.clone();
    let copy_val = full.clone();
    let label = div()
        .id("setup-scummvm-target")
        .debug_selector(|| "setup-scummvm-target".into())
        .flex_1()
        .min_w_0()
        .px_2()
        .truncate()
        .text_xs()
        .font_medium()
        .font_family(mono)
        .text_color(text)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(full);
    let copy = Button::new("setup-copy-scummvm-target")
        .xsmall()
        .ghost()
        .rounded_full()
        .flex_shrink_0()
        .icon(IconName::Copy)
        .accessibility_label(t("game.setup.copy_target"))
        .tooltip(t("game.setup.copy_target"))
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy_val.to_string()));
            window.push_notification(Notification::success(t("game.setup.target_copied")), cx);
        });
    pill_shell(c.secondary.opacity(0.6), c.hairline)
        .w_full()
        .min_w_0()
        .px_1()
        .child(label)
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
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    between_row()
        .flex_1()
        .min_w(rems(8.5))
        .max_w_full()
        .h(rems(CAPSULE_ROW_REM))
        .gap_1p5()
        .px_2p5()
        .rounded(rems(0.6))
        .bg(c.secondary.opacity(0.55))
        .border_1()
        .border_color(c.hairline)
        .child(
            div()
                .flex_shrink_0()
                .text_size(rems(0.66))
                .text_color(muted)
                .child(label),
        )
        .child(trunc_xs(value, text).font_bold().font_family(mono))
        .into_any_element()
}

pub(in crate::page) fn header_pill(
    label: SharedString,
    accent: Option<Hsla>,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    pill_shell(c.secondary.opacity(0.75), accent.unwrap_or(c.hairline))
        .flex_shrink_0()
        .px_2()
        .py(px(1.))
        .text_xs()
        .font_bold()
        .font_family(mono)
        .text_color(text)
        .child(label)
        .into_any_element()
}

/// Achievement completion percentage pill shared by the Bento card and Drawer.
pub(in crate::page) fn ach_pct_pill(pct: u32, text: Hsla, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let complete = pct >= 100;
    header_pill(
        if complete {
            format!("{pct}% ✓").into()
        } else {
            format!("{pct}%").into()
        },
        Some(if complete {
            c.success.opacity(0.55)
        } else {
            c.primary.opacity(0.45)
        }),
        if complete { c.success } else { text },
        cx,
    )
}
