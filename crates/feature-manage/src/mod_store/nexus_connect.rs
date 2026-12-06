//! Nexus Mods account connection / status dialog for the Mod Store.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use super::{ModStoreSection, nexus_window};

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
        window.open_dialog(cx, move |dialog, _, cx| {
            let theme = cx.theme();
            let input_for_save = key_input.clone();
            let sec_for_keys = section.clone();
            let sec_for_save = section.clone();
            let sec_for_disc = section.clone();

            if let Some(u) = current_user.clone() {
                let tier = if u.is_premium { "Premium" } else { "Free" };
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
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .p_4()
                                    .rounded(theme.radius_lg)
                                    .bg(theme.secondary)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Icon::new(IconName::Check)
                                                    .small()
                                                    .text_color(theme.success),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child(u.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(theme.background.opacity(0.6))
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(tier),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(account_note),
                                    ),
                            )
                            .child(
                                DialogFooter::new()
                                    .child(
                                        Button::new("mod-store-nexus-switch")
                                            .outline()
                                            .rounded(gpui_kit::px(999.0))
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
                                            .rounded(gpui_kit::px(999.0))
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
                                                            });
                                                        });
                                                    })
                                                    .detach();
                                            }),
                                    )
                                    .child(
                                        Button::new("mod-store-nexus-done")
                                            .primary()
                                            .rounded(gpui_kit::px(999.0))
                                            .label(t("manage.mod_store.nexus.done"))
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    ),
                            )
                            .into_any_element(),
                    );
            }

            dialog
                .title(t("manage.mod_store.nexus.dialog_title"))
                .w(width)
                .child(
                    v_flex()
                        .w_full()
                        .gap_4()
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .p_4()
                                .rounded(theme.radius_lg)
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    Button::new("mod-store-nexus-auto-connect")
                                        .primary()
                                        .w_full()
                                        .rounded(gpui_kit::px(999.0))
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
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(t("manage.mod_store.nexus.auto_connect_hint")),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(t("manage.mod_store.nexus.manual_divider")),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .child(div().flex_1().child(Input::new(&key_input).small()))
                                        .child(
                                            Button::new("mod-store-nexus-save")
                                                .outline()
                                                .small()
                                                .rounded(gpui_kit::px(999.0))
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
                                                                    w.push_notification(
                                                                        Notification::success(
                                                                            t_args(
                                                                                "manage.mod_store.nexus.saved",
                                                                                &[(
                                                                                    "user",
                                                                                    user.name
                                                                                        .as_str(),
                                                                                )],
                                                                            ),
                                                                        ),
                                                                        cx,
                                                                    );
                                                                    let _ =
                                                                        sec.update(cx, |s, cx| {
                                                                            s.nexus_user =
                                                                                Some(user);
                                                                            s.load_catalog(
                                                                                1, false, w, cx,
                                                                            );
                                                                        });
                                                                }
                                                                Err(e) => {
                                                                    w.push_notification(
                                                                        Notification::error(
                                                                            format!("{e:#}"),
                                                                        ),
                                                                        cx,
                                                                    );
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
