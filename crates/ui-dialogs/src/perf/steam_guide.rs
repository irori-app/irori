//! Compact visual dialog showing where to paste Irori's Steam launch options
//! inside Steam's game Properties window.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, ClipboardItem, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window,
    div, px, rems,
};

use irori_ui::components::{
    CapsuleBtn, Pill, PillTone, StoreLogo, clamped_modal_width, close_modal_button, modal_footer,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

const CRUMB_KEYS: [&str; 5] = [
    "settings.hud.steam_guide.crumb.library",
    "settings.hud.steam_guide.crumb.right_click",
    "settings.hud.steam_guide.crumb.properties",
    "settings.hud.steam_guide.crumb.general",
    "settings.hud.steam_guide.crumb.launch_options",
];

const INACTIVE_TAB_KEYS: [&str; 3] = [
    "settings.hud.steam_guide.mock.updates",
    "settings.hud.steam_guide.mock.installed_files",
    "settings.hud.steam_guide.mock.compatibility",
];

fn guide_title(c: UiColors) -> gpui_kit::Div {
    h_flex()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .size(rems(1.9))
                .rounded_full()
                .bg(c.primary.opacity(0.14))
                .border_1()
                .border_color(c.primary.opacity(0.35))
                .child(StoreLogo::Steam.icon().small().text_color(c.primary)),
        )
        .child(t("settings.hud.steam_guide.title"))
}

fn guide_breadcrumb(c: UiColors) -> gpui_kit::Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .px_3()
        .py_2()
        .rounded_lg()
        .bg(c.secondary.opacity(0.4))
        .border_1()
        .border_color(c.hairline)
        .children(CRUMB_KEYS.iter().enumerate().flat_map(|(idx, key)| {
            let sep = (idx > 0).then(|| {
                Icon::new(IconName::ChevronRight)
                    .xsmall()
                    .text_color(c.muted)
                    .into_any_element()
            });
            let pill = if idx + 1 == CRUMB_KEYS.len() {
                Pill::tonal(t(key), PillTone::Primary).into_any_element()
            } else {
                Pill::neutral(t(key)).into_any_element()
            };
            sep.into_iter().chain(std::iter::once(pill))
        }))
}

/// Optional callback run right before copying the Steam launch snippet.
pub type BeforeCopyFn = Rc<dyn Fn(&mut App)>;

/// Opens a centered visual guide explaining where to paste `snippet` in Steam,
/// optionally invoking `on_copy` (for example to sync a live MangoHud config)
/// before copying to the clipboard.
pub fn open_steam_launch_guide_dialog(
    on_copy: Option<BeforeCopyFn>,
    snippet: SharedString,
    game_title: Option<SharedString>,
    copy_label: SharedString,
    copied_msg: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let mock_title = match game_title.as_deref() {
        Some(title) if !title.trim().is_empty() => t_args(
            "settings.hud.steam_guide.mock.title_game",
            &[("title", title)],
        ),
        _ => t("settings.hud.steam_guide.mock.title"),
    };
    let width = clamped_modal_width(32.0, window);
    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let c = UiColors::of(cx);
        let (radius, radius_lg, mono_font) = {
            let th = cx.theme();
            (th.radius, th.radius_lg, th.mono_font_family.clone())
        };
        let title_el = guide_title(c);
        let breadcrumb = guide_breadcrumb(c);

        let dots = h_flex().items_center().gap_1().children(
            [0.35_f32, 0.25, 0.2].map(|a| div().size(px(7.)).rounded_full().bg(c.muted.opacity(a))),
        );
        let titlebar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1p5()
            .bg(c.secondary.opacity(0.45))
            .border_b_1()
            .border_color(c.hairline)
            .child(
                h_flex().items_center().gap_2().min_w_0().child(dots).child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.muted)
                        .truncate()
                        .child(mock_title.clone()),
                ),
            )
            .child(Icon::new(IconName::X).xsmall().text_color(c.muted));

        let active_tab = div()
            .px_2()
            .py_1()
            .rounded(radius)
            .bg(c.primary.opacity(0.14))
            .text_xs()
            .font_semibold()
            .text_color(c.primary)
            .truncate()
            .child(t("settings.hud.steam_guide.mock.general"));
        let sidebar = v_flex()
            .w(rems(8.))
            .flex_shrink_0()
            .p_2()
            .gap_1()
            .bg(c.secondary.opacity(0.28))
            .border_r_1()
            .border_color(c.hairline)
            .child(active_tab)
            .children(INACTIVE_TAB_KEYS.map(|key| {
                div()
                    .px_2()
                    .py_0p5()
                    .text_xs()
                    .text_color(c.muted.opacity(0.7))
                    .truncate()
                    .child(t(key))
            }));

        let pane_header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(t("settings.hud.steam_guide.mock.launch_options")),
            )
            .child(Pill::tonal(
                t("settings.hud.steam_guide.mock.paste_here"),
                PillTone::Primary,
            ));
        let snippet_box = surface_inset(cx)
            .w_full()
            .min_w_0()
            .p_2p5()
            .rounded(radius)
            .border_1()
            .border_color(c.primary.opacity(0.5))
            .overflow_hidden()
            .text_xs()
            .font_family(mono_font)
            .text_color(c.fg)
            .child(snippet.clone());
        let pane = v_flex()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_2()
            .child(pane_header)
            .child(snippet_box);

        let steam_mockup = v_flex()
            .w_full()
            .rounded(radius_lg)
            .bg(c.bg.opacity(0.85))
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(titlebar)
            .child(h_flex().w_full().items_stretch().child(sidebar).child(pane));

        let (on_copy_cb, snippet_copy, copied_copy) =
            (on_copy.clone(), snippet.clone(), copied_msg.clone());
        let copy_btn = CapsuleBtn {
            icon: Some(IconName::Copy),
            on_click: Some(Box::new(move |_, window, cx| {
                if let Some(cb) = on_copy_cb.as_ref() {
                    cb(cx);
                }
                cx.write_to_clipboard(ClipboardItem::new_string(snippet_copy.to_string()));
                window.push_notification(Notification::success(copied_copy.clone()), cx);
                window.close_dialog(cx);
            })),
            ..CapsuleBtn::primary("hud-steam-guide-copy", copy_label.clone())
        };

        dialog
            .title(title_el)
            .w(width)
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(breadcrumb)
                    .child(steam_mockup)
                    .into_any_element(),
            )
            .footer(modal_footer(
                None,
                vec![
                    close_modal_button(
                        "hud-steam-guide-close",
                        t("settings.hud.steam_guide.got_it"),
                    ),
                    copy_btn.into_any_element(),
                ],
                cx,
            ))
    });
}
