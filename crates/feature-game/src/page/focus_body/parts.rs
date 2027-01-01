//! Interactive capsules and path controls for the game page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use super::super::details::shorten_install_path;
use super::super::ui::pill_shell;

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
