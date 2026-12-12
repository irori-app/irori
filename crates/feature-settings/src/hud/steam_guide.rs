//! Compact visual dialog showing where to paste Irori's Steam launch options
//! inside Steam's game Properties window.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, ClipboardItem, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    WeakEntity, Window, div, px, rems,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, surface_inset};

use super::HudPanel;
use crate::widgets::CAPSULE_RADIUS;

#[derive(Clone)]
struct GuideCopy {
    title: SharedString,
    crumbs: [SharedString; 5],
    mock_title: SharedString,
    mock_general: SharedString,
    mock_updates: SharedString,
    mock_installed_files: SharedString,
    mock_compatibility: SharedString,
    mock_launch_options: SharedString,
    mock_paste_here: SharedString,
    got_it: SharedString,
}

impl GuideCopy {
    fn load(game_title: Option<&str>) -> Self {
        let mock_title = match game_title {
            Some(title) if !title.trim().is_empty() => t_args(
                "settings.hud.steam_guide.mock.title_game",
                &[("title", title)],
            ),
            _ => t("settings.hud.steam_guide.mock.title"),
        };
        Self {
            title: t("settings.hud.steam_guide.title"),
            crumbs: [
                t("settings.hud.steam_guide.crumb.library"),
                t("settings.hud.steam_guide.crumb.right_click"),
                t("settings.hud.steam_guide.crumb.properties"),
                t("settings.hud.steam_guide.crumb.general"),
                t("settings.hud.steam_guide.crumb.launch_options"),
            ],
            mock_title,
            mock_general: t("settings.hud.steam_guide.mock.general"),
            mock_updates: t("settings.hud.steam_guide.mock.updates"),
            mock_installed_files: t("settings.hud.steam_guide.mock.installed_files"),
            mock_compatibility: t("settings.hud.steam_guide.mock.compatibility"),
            mock_launch_options: t("settings.hud.steam_guide.mock.launch_options"),
            mock_paste_here: t("settings.hud.steam_guide.mock.paste_here"),
            got_it: t("settings.hud.steam_guide.got_it"),
        }
    }
}

/// Opens a centered visual guide explaining where to paste `snippet` in Steam,
/// optionally syncing `HudPanel`'s live MangoHud config when copying.
pub(crate) fn open_steam_launch_guide_dialog(
    panel: Option<WeakEntity<HudPanel>>,
    snippet: SharedString,
    game_title: Option<SharedString>,
    copy_label: SharedString,
    copied_msg: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let copy = GuideCopy::load(game_title.as_deref());
    let width = window.rem_size() * 32.;
    window.open_dialog(cx, move |dialog, _, cx| {
        let (bg, secondary, primary, fg, muted_fg, radius, radius_lg, mono_font) = {
            let th = cx.theme();
            (
                th.background,
                th.secondary,
                th.primary,
                th.foreground,
                th.muted_foreground,
                th.radius,
                th.radius_lg,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let title_el = h_flex()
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
                    .bg(primary.opacity(0.14))
                    .border_1()
                    .border_color(primary.opacity(0.35))
                    .child(StoreLogo::Steam.icon().small().text_color(primary)),
            )
            .child(copy.title.clone());

        let mut breadcrumb = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(secondary.opacity(0.4))
            .border_1()
            .border_color(border);

        for (idx, crumb) in copy.crumbs.iter().enumerate() {
            let is_last = idx + 1 == copy.crumbs.len();
            if idx > 0 {
                breadcrumb = breadcrumb.child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .text_color(muted_fg),
                );
            }
            let pill = if is_last {
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(primary.opacity(0.14))
                    .border_1()
                    .border_color(primary.opacity(0.4))
                    .text_xs()
                    .font_semibold()
                    .text_color(primary)
                    .child(crumb.clone())
            } else {
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(secondary.opacity(0.65))
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(crumb.clone())
            };
            breadcrumb = breadcrumb.child(pill);
        }

        let window_dot = |alpha: f32| {
            div()
                .size(px(7.))
                .rounded_full()
                .bg(muted_fg.opacity(alpha))
        };

        let steam_mockup = v_flex()
            .w_full()
            .rounded(radius_lg)
            .bg(bg.opacity(0.85))
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .bg(secondary.opacity(0.45))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(window_dot(0.35))
                                    .child(window_dot(0.25))
                                    .child(window_dot(0.2)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(muted_fg)
                                    .truncate()
                                    .child(copy.mock_title.clone()),
                            ),
                    )
                    .child(Icon::new(IconName::X).xsmall().text_color(muted_fg)),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .child(
                        v_flex()
                            .w(rems(8.))
                            .flex_shrink_0()
                            .p_2()
                            .gap_1()
                            .bg(secondary.opacity(0.28))
                            .border_r_1()
                            .border_color(border)
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded(radius)
                                    .bg(primary.opacity(0.14))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary)
                                    .truncate()
                                    .child(copy.mock_general.clone()),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .text_xs()
                                    .text_color(muted_fg.opacity(0.7))
                                    .truncate()
                                    .child(copy.mock_updates.clone()),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .text_xs()
                                    .text_color(muted_fg.opacity(0.7))
                                    .truncate()
                                    .child(copy.mock_installed_files.clone()),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .text_xs()
                                    .text_color(muted_fg.opacity(0.7))
                                    .truncate()
                                    .child(copy.mock_compatibility.clone()),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .p_3()
                            .gap_2()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(muted_fg)
                                            .child(copy.mock_launch_options.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(primary.opacity(0.14))
                                            .border_1()
                                            .border_color(primary.opacity(0.4))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(primary)
                                            .child(copy.mock_paste_here.clone()),
                                    ),
                            )
                            .child(
                                surface_inset(cx)
                                    .w_full()
                                    .min_w_0()
                                    .p_2p5()
                                    .rounded(radius)
                                    .border_1()
                                    .border_color(primary.opacity(0.5))
                                    .overflow_hidden()
                                    .text_xs()
                                    .font_family(mono_font)
                                    .text_color(fg)
                                    .child(snippet.clone()),
                            ),
                    ),
            );

        let panel_copy = panel.clone();
        let snippet_copy = snippet.clone();
        let copied_copy = copied_msg.clone();

        dialog.title(title_el).w(width).child(
            v_flex()
                .w_full()
                .gap_3()
                .child(breadcrumb)
                .child(steam_mockup)
                .child(
                    DialogFooter::new()
                        .child(
                            Button::new("hud-steam-guide-close")
                                .ghost()
                                .rounded(CAPSULE_RADIUS)
                                .label(copy.got_it.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("hud-steam-guide-copy")
                                .primary()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Copy)
                                .label(copy_label.clone())
                                .on_click(move |_, window, cx| {
                                    if let Some(panel) = panel_copy.as_ref() {
                                        let _ = panel.update(cx, |this, cx| {
                                            this.sync_live_mangohud_config(cx);
                                        });
                                    }
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        snippet_copy.to_string(),
                                    ));
                                    window.push_notification(
                                        Notification::success(copied_copy.clone()),
                                        cx,
                                    );
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .into_any_element(),
        )
    });
}
