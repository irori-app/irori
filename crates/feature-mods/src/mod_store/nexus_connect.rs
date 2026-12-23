//! Nexus Mods account connection / status dialog for the Mod Store.

use irori_services_mods::ModsServiceExt as _;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{
    Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, IntoElement as _, ParentElement as _, Styled as _, WeakEntity,
    Window, div, rems,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{icon_halo, surface_box};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{
    cap_btn, capsule_input, info_tip, modal_close_btn, muted_xs, notify_success, title_sm,
};

use super::{ModStoreSection, nexus_window, ui};

const NEXUS_KEY_PAGE: &str = "https://www.nexusmods.com/settings/api-keys";

fn open_key_page(sec: &WeakEntity<ModStoreSection>, window: &mut Window, cx: &mut App) {
    if !nexus_window::open_nexus_key_capture(NEXUS_KEY_PAGE.to_string(), sec.clone(), window, cx)
        && let Some(u) = irori_ui::web_url(NEXUS_KEY_PAGE)
    {
        cx.open_url(&u);
    }
}

impl ModStoreSection {
    pub(super) fn open_nexus_connect_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let section = cx.entity().downgrade();
        if let Some(u) = self.nexus_user.clone() {
            let spec = ModalShellSpec::new(t("manage.mod_store.nexus.account_title"), 32.0);
            let body = Rc::new(move |_: &mut Window, cx: &mut App| {
                let c = UiColors::of(cx);
                let tier = if u.is_premium {
                    ui::tonal_badge("Premium", c.primary, None, cx)
                } else {
                    ui::neutral_badge("Free", None, false, cx)
                };
                let note = if u.is_premium {
                    t("manage.mod_store.nexus.premium_account_note")
                } else {
                    t("manage.mod_store.nexus.free_account_note")
                };
                surface_box(cx)
                    .flex()
                    .flex_row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .p_4()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(icon_halo(IconName::Check, c.success, rems(1.9), cx))
                            .child(title_sm(u.name.clone()).text_color(c.fg))
                            .child(tier),
                    )
                    .child(info_tip("nexus-account-note", note, cx))
                    .into_any_element()
            });
            let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
                let (sec_keys, sec_disc) = (section.clone(), section.clone());
                let switch_btn = CapsuleBtn {
                    size: Size::Medium,
                    ..cap_btn(
                        "mod-store-nexus-switch",
                        CapsuleBtnVariant::Outline,
                        None,
                        t("manage.mod_store.nexus.switch_account"),
                        move |_, w, cx| open_key_page(&sec_keys, w, cx),
                    )
                }
                .into_any_element();
                let disc_btn = Button::new("mod-store-nexus-disconnect")
                    .danger()
                    .outline()
                    .rounded_full()
                    .label(t("manage.mod_store.nexus.disconnect"))
                    .on_click(move |_, window, cx| {
                        let (b, sec) = (backend(cx), sec_disc.clone());
                        let task = run(cx, async move { b.forget_nexus_key().await });
                        window
                            .spawn(cx, async move |cx| {
                                let _ = task.await;
                                let _ = cx.update(|w, cx| {
                                    w.close_dialog(cx);
                                    let _ = sec.update(cx, |s, cx| {
                                        s.set_nexus_user_and_reload(None, w, cx)
                                    });
                                });
                            })
                            .detach();
                    })
                    .into_any_element();
                let done_btn = modal_close_btn(
                    "mod-store-nexus-done",
                    t("manage.mod_store.nexus.done"),
                    true,
                );
                modal_footer(None, vec![switch_btn, disc_btn, done_btn], cx)
            });
            open_modal_shell(spec, body, Some(footer), window, cx);
            return;
        }

        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.mod_store.nexus.key_placeholder"))
                .masked(true)
        });
        let spec = ModalShellSpec::new(t("manage.mod_store.nexus.dialog_title"), 32.0);
        let body = Rc::new(move |window: &mut Window, cx: &mut App| {
            let c = UiColors::of(cx);
            let (sec_keys, sec_save, input_save) =
                (section.clone(), section.clone(), key_input.clone());
            let key_icon = Icon::new(IconName::KeyRound)
                .xsmall()
                .text_color(c.muted)
                .into_any_element();

            v_flex()
                .w_full()
                .gap_4()
                .child(
                    surface_box(cx)
                        .flex()
                        .flex_row()
                        .w_full()
                        .items_center()
                        .gap_2p5()
                        .p_3p5()
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("mod-store-nexus-auto-connect")
                                    .primary()
                                    .w_full()
                                    .rounded_full()
                                    .icon(IconName::Link)
                                    .label(t("manage.mod_store.nexus.auto_connect"))
                                    .on_click(move |_, w, cx| open_key_page(&sec_keys, w, cx)),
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
                            muted_xs(t("manage.mod_store.nexus.manual_divider"), cx).font_medium(),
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
                                .child(cap_btn(
                                    "mod-store-nexus-save",
                                    CapsuleBtnVariant::Outline,
                                    None,
                                    t("manage.mod_store.nexus.connect"),
                                    move |_, window, cx| {
                                        let key = input_save.read(cx).value().trim().to_string();
                                        if key.is_empty() {
                                            return;
                                        }
                                        let (b, sec) = (backend(cx), sec_save.clone());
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
                                                                &[("user", user.name.as_str())],
                                                            ),
                                                            w,
                                                            cx,
                                                        );
                                                        let _ = sec.update(cx, |s, cx| {
                                                            s.set_nexus_user_and_reload(
                                                                Some(user),
                                                                w,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                    Err(e) => ui::push_error_toast(&e, w, cx),
                                                });
                                            })
                                            .detach();
                                    },
                                )),
                        ),
                )
                .into_any_element()
        });
        open_modal_shell(spec, body, None, window, cx);
    }
}
