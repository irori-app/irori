//! GG.deals API key setup and connection dialog for `Stores -> Deals`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::link::Link;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, Hsla, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{icon_halo, surface_inset};
use irori_ui::tooltip::info_tip;

use crate::common::{capsule_input, notify_error, notify_success};

use super::{DealsCache, open_external_url, tonal_button_variant};

fn step_number_badge(step: &'static str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tone = theme.info;
    let fg = legible(
        tone,
        &[theme.background, theme.secondary],
        TEXT_CONTRAST,
        cx,
    );
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rems(1.2))
        .rounded_full()
        .bg(tone.opacity(0.16))
        .border_1()
        .border_color(tone.opacity(0.45))
        .text_xs()
        .font_bold()
        .text_color(fg)
        .child(step)
        .into_any_element()
}

fn setup_step_card(
    step: &'static str,
    text: SharedString,
    link: Option<(&'static str, &'static str, SharedString)>,
    primary_ink: Hsla,
    cx: &App,
) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    surface_inset(cx)
        .px_3()
        .py_2()
        .child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(step_number_badge(step, cx))
                        .child(div().flex_1().text_xs().text_color(muted_fg).child(text)),
                )
                .when_some(link, |col, (id, href, label)| {
                    col.child(
                        div().pl_6().child(
                            Link::new(id).href(href).child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary_ink)
                                    .child(label)
                                    .child(Icon::new(IconName::ExternalLink).xsmall()),
                            ),
                        ),
                    )
                }),
        )
        .into_any_element()
}

/// Open the revamped GG.deals API key setup / connection dialog.
pub(super) fn open_ggdeals_key_dialog(
    cache_entity: Entity<DealsCache>,
    key_saved: bool,
    gg_browse_url: String,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t("manage.deals.ggdeals.key_placeholder"))
            .masked(true)
    });
    let weak_cache = cache_entity.downgrade();
    window.open_dialog(cx, move |dialog, window, cx| {
        let input = input.clone();
        let weak_cache = weak_cache.clone();
        let gg_browse_url = gg_browse_url.clone();
        let theme = cx.theme();
        let (muted_fg, primary, success, danger) = (
            theme.muted_foreground,
            theme.primary,
            theme.success,
            theme.danger,
        );
        let primary_ink = legible(
            primary,
            &[theme.background, theme.secondary, theme.popover],
            TEXT_CONTRAST,
            cx,
        );

        let body: AnyElement = if key_saved {
            v_flex()
                .gap_3()
                .child(
                    surface_inset(cx).px_3().py_2p5().child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(icon_halo(IconName::KeyRound, success, rems(1.9), cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .text_color(muted_fg)
                                    .child(t("manage.deals.ggdeals.key_connected_description")),
                            )
                            .child(info_tip(
                                "ggdeals-key-connected-info",
                                t("manage.deals.detail.keyshop_disclaimer"),
                                cx,
                            )),
                    ),
                )
                .into_any_element()
        } else {
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(IconName::KeyRound, primary, rems(1.9), cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(muted_fg)
                                .child(t("manage.deals.ggdeals.dialog_description")),
                        )
                        .child(info_tip(
                            "ggdeals-key-setup-disclaimer",
                            t("manage.deals.detail.keyshop_disclaimer"),
                            cx,
                        )),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(setup_step_card(
                            "1",
                            t("manage.deals.ggdeals.step1"),
                            Some((
                                "ggdeals-register",
                                "https://gg.deals/register/",
                                t("manage.deals.ggdeals.register_link"),
                            )),
                            primary_ink,
                            cx,
                        ))
                        .child(setup_step_card(
                            "2",
                            t("manage.deals.ggdeals.step2"),
                            Some((
                                "ggdeals-get-key",
                                "https://gg.deals/api/",
                                t("manage.deals.ggdeals.get_key"),
                            )),
                            primary_ink,
                            cx,
                        ))
                        .child(setup_step_card(
                            "3",
                            t("manage.deals.ggdeals.step3"),
                            None,
                            primary_ink,
                            cx,
                        )),
                )
                .child(capsule_input(
                    &input,
                    Some(
                        Icon::new(IconName::KeyRound)
                            .xsmall()
                            .text_color(muted_fg)
                            .into_any_element(),
                    ),
                    false,
                    true,
                    window,
                    cx,
                ))
                .into_any_element()
        };

        let save_input = input.clone();
        let save_cache = weak_cache.clone();
        let remove_cache = weak_cache.clone();
        let footer = DialogFooter::new().child(
            Button::new("ggdeals-key-close")
                .ghost()
                .small()
                .rounded_full()
                .label(t("manage.deals.detail.close"))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );
        let footer = if key_saved {
            footer
                .child(
                    Button::new("ggdeals-browse-connected")
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::ExternalLink)
                        .tooltip(t("manage.deals.ggdeals.browse_tooltip"))
                        .label(t("manage.deals.detail.open_ggdeals"))
                        .on_click(move |_, _, cx| open_external_url(&gg_browse_url, cx)),
                )
                .child(
                    Button::new("ggdeals-key-remove")
                        .custom(tonal_button_variant(danger, cx))
                        .border_1()
                        .border_color(danger.opacity(0.50))
                        .small()
                        .rounded_full()
                        .icon(IconName::Unlink)
                        .label(t("manage.deals.ggdeals.remove_key"))
                        .on_click(move |_, window, cx| {
                            let b = backend(cx);
                            let target = remove_cache.clone();
                            let task =
                                irori_ui::run(cx, async move { b.set_ggdeals_api_key(None).await });
                            window
                                .spawn(cx, async move |cx| {
                                    let res = task.await;
                                    let _ = cx.update(|window, cx| match res {
                                        Ok(()) => {
                                            let _ = target.update(cx, |c, cx| {
                                                c.ggdeals_key_saved = false;
                                                c.ggdeals.clear();
                                                c.ggdeals_requested.clear();
                                                c.ggdeals_error = None;
                                                cx.notify();
                                            });
                                            notify_success(
                                                t("manage.deals.ggdeals.key_removed"),
                                                window,
                                                cx,
                                            );
                                            window.close_dialog(cx);
                                        }
                                        Err(e) => notify_error(
                                            t("manage.deals.ggdeals.key_save_failed"),
                                            &e,
                                            window,
                                            cx,
                                        ),
                                    });
                                })
                                .detach();
                        }),
                )
        } else {
            footer.child(
                Button::new("ggdeals-key-save")
                    .custom(tonal_button_variant(primary, cx))
                    .border_1()
                    .border_color(primary.opacity(0.55))
                    .small()
                    .rounded_full()
                    .icon(IconName::Check)
                    .label(t("manage.deals.ggdeals.save_key"))
                    .on_click(move |_, window, cx| {
                        let val = save_input.read(cx).value().trim().to_string();
                        if val.is_empty() {
                            return;
                        }
                        let b = backend(cx);
                        let target = save_cache.clone();
                        let task =
                            irori_ui::run(
                                cx,
                                async move { b.set_ggdeals_api_key(Some(val)).await },
                            );
                        window
                            .spawn(cx, async move |cx| {
                                let res = task.await;
                                let _ = cx.update(|window, cx| match res {
                                    Ok(()) => {
                                        let _ = target.update(cx, |c, cx| {
                                            c.ggdeals_key_saved = true;
                                            c.ggdeals.clear();
                                            c.ggdeals_requested.clear();
                                            c.ggdeals_error = None;
                                            cx.notify();
                                        });
                                        notify_success(
                                            t("manage.deals.ggdeals.key_saved"),
                                            window,
                                            cx,
                                        );
                                        window.close_dialog(cx);
                                    }
                                    Err(e) => notify_error(
                                        t("manage.deals.ggdeals.key_save_failed"),
                                        &e,
                                        window,
                                        cx,
                                    ),
                                });
                            })
                            .detach();
                    }),
            )
        };

        dialog
            .title(t("manage.deals.ggdeals.dialog_title"))
            .child(body)
            .footer(footer)
    });
}
