//! Nexus Mods account connection / status dialog for the Mod Store.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::{backend, run};

use crate::common::{capsule_input, info_tip, notify_success};

use super::{ModStoreSection, nexus_window, ui};

const NEXUS_KEY_PAGE: &str = "https://www.nexusmods.com/settings/api-keys";

impl ModStoreSection {
    pub(super) fn open_nexus_connect_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.mod_store.nexus.key_placeholder"))
                .masked(true)
        });
        let section = cx.entity().downgrade();
        let current_user = self.nexus_user.clone();
        let width = window.rem_size() * 32.;
        window.open_dialog(cx, move |dialog, window, cx| {
            let theme = cx.theme();
            let hairline = hairline_color(cx);
            let input_for_save = key_input.clone();
            let sec_for_keys = section.clone();
            let sec_for_save = section.clone();
            let sec_for_disc = section.clone();

            if let Some(u) = current_user.clone() {
                let tier_badge = if u.is_premium {
                    ui::tonal_badge("Premium", theme.primary, None, cx)
                } else {
                    ui::neutral_badge("Free", None, false, cx)
                };
                let account_note = if u.is_premium {
                    t("manage.mod_store.nexus.premium_account_note")
                } else {
                    t("manage.mod_store.nexus.free_account_note")
                };
                return dialog
                    .title(t("manage.mod_store.nexus.account_title"))
                    .w(width)
                    .child(
                        v_flex()
                            .w_full()
                            .gap_4()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .p_4()
                                    .rounded(theme.radius_lg)
                                    .bg(theme.secondary)
                                    .border_1()
                                    .border_color(hairline)
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap_2p5()
                                            .child(icon_halo(
                                                IconName::Check,
                                                theme.success,
                                                rems(1.9),
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .text_color(theme.foreground)
                                                    .child(u.name.clone()),
                                            )
                                            .child(tier_badge),
                                    )
                                    .child(info_tip("nexus-account-note", account_note, cx)),
                            )
                            .child(
                                DialogFooter::new()
                                    .child(
                                        Button::new("mod-store-nexus-switch")
                                            .outline()
                                            .rounded_full()
                                            .label(t("manage.mod_store.nexus.switch_account"))
                                            .on_click(move |_, window, cx| {
                                                if !nexus_window::open_nexus_key_capture(
                                                    NEXUS_KEY_PAGE.to_string(),
                                                    sec_for_keys.clone(),
                                                    window,
                                                    cx,
                                                ) && let Some(u) = irori_ui::web_url(NEXUS_KEY_PAGE)
                                                {
                                                    cx.open_url(&u);
                                                }
                                            }),
                                    )
                                    .child(
                                        Button::new("mod-store-nexus-disconnect")
                                            .danger()
                                            .outline()
                                            .rounded_full()
                                            .label(t("manage.mod_store.nexus.disconnect"))
                                            .on_click(move |_, window, cx| {
                                                let b = backend(cx).clone();
                                                let sec = sec_for_disc.clone();
                                                let task =
                                                    run(
                                                        cx,
                                                        async move { b.forget_nexus_key().await },
                                                    );
                                                window
                                                    .spawn(cx, async move |cx| {
                                                        let _ = task.await;
                                                        let _ = cx.update(|w, cx| {
                                                            w.close_dialog(cx);
                                                            let _ = sec.update(cx, |s, cx| {
                                                                s.nexus_user = None;
                                                                s.load_catalog(1, false, w, cx);
                                                                s.reload_detail_page(w, cx);
                                                            });
                                                        });
                                                    })
                                                    .detach();
                                            }),
                                    )
                                    .child(
                                        Button::new("mod-store-nexus-done")
                                            .primary()
                                            .rounded_full()
                                            .label(t("manage.mod_store.nexus.done"))
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    ),
                            )
                            .into_any_element(),
                    );
            }

            let key_icon = Icon::new(IconName::KeyRound)
                .xsmall()
                .text_color(theme.muted_foreground)
                .into_any_element();

            dialog
                .title(t("manage.mod_store.nexus.dialog_title"))
                .w(width)
                .child(
                    v_flex()
                        .w_full()
                        .gap_4()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap_2p5()
                                .p_3p5()
                                .rounded(theme.radius_lg)
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(hairline)
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Button::new("mod-store-nexus-auto-connect")
                                            .primary()
                                            .w_full()
                                            .rounded_full()
                                            .icon(IconName::Link)
                                            .label(t("manage.mod_store.nexus.auto_connect"))
                                            .on_click(move |_, window, cx| {
                                                if !nexus_window::open_nexus_key_capture(
                                                    NEXUS_KEY_PAGE.to_string(),
                                                    sec_for_keys.clone(),
                                                    window,
                                                    cx,
                                                ) && let Some(u) = irori_ui::web_url(NEXUS_KEY_PAGE)
                                                {
                                                    cx.open_url(&u);
                                                }
                                            }),
                                    ),
                                )
                                .child(info_tip(
                                    "nexus-auto-connect",
                                    t("manage.mod_store.nexus.auto_connect_hint"),
                                    cx,
                                )),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(theme.muted_foreground)
                                        .child(t("manage.mod_store.nexus.manual_divider")),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .child(div().flex_1().min_w_0().child(capsule_input(
                                            &key_input,
                                            Some(key_icon),
                                            true,
                                            true,
                                            window,
                                            cx,
                                        )))
                                        .child(
                                            Button::new("mod-store-nexus-save")
                                                .outline()
                                                .small()
                                                .rounded_full()
                                                .label(t("manage.mod_store.nexus.connect"))
                                                .on_click(move |_, window, cx| {
                                                    let key = input_for_save
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .to_string();
                                                    if key.is_empty() {
                                                        return;
                                                    }
                                                    let b = backend(cx).clone();
                                                    let sec = sec_for_save.clone();
                                                    let task = run(cx, async move {
                                                        let user = b.set_nexus_key(key).await?;
                                                        let _ = b.handle_nxm_links().await;
                                                        Ok::<_, anyhow::Error>(user)
                                                    });
                                                    window
                                                        .spawn(cx, async move |cx| {
                                                            let res = task.await;
                                                            let _ = cx.update(|w, cx| match res {
                                                                Ok(user) => {
                                                                    w.close_dialog(cx);
                                                                    notify_success(
                                                                        t_args(
                                                                            "manage.mod_store.nexus.saved",
                                                                            &[(
                                                                                "user",
                                                                                user.name.as_str(),
                                                                            )],
                                                                        ),
                                                                        w,
                                                                        cx,
                                                                    );
                                                                    let _ =
                                                                        sec.update(cx, |s, cx| {
                                                                            s.nexus_user =
                                                                                Some(user);
                                                                            s.load_catalog(
                                                                                1, false, w, cx,
                                                                            );
                                                                            s.reload_detail_page(
                                                                                w, cx,
                                                                            );
                                                                        });
                                                                }
                                                                Err(e) => {
                                                                    ui::push_error_toast(&e, w, cx);
                                                                }
                                                            });
                                                        })
                                                        .detach();
                                                }),
                                        ),
                                ),
                        )
                        .into_any_element(),
                )
        });
    }
}
