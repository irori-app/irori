//! Collapsed Deployment & Tools disclosure card for [`ModsQuickPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement as _, SharedString, Styled as _,
    div, rems,
};
use irori_services_mods::ModDeployMethod;
use irori_services_mods::ModsView;
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, RowState, capsule_choice, disclosure_row, field_row, group_panel,
    label_with_tooltip,
};

use super::ModsQuickPanel;
use super::render_hero::seg_opt;

impl ModsQuickPanel {
    fn render_deploy_method_row(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut opts = vec![seg_opt(
            "mq-method-auto",
            t(irori_services_mods::mod_batch::deploy_method_key(
                ModDeployMethod::Auto,
            )),
            view.list.method == ModDeployMethod::Auto,
            cx.listener(|this, _, w, cx| {
                this.set_deploy_method(ModDeployMethod::Auto, w, cx);
            }),
        )];
        if cfg!(target_os = "linux") && view.overlay_available {
            opts.push(seg_opt(
                "mq-method-vfs",
                t(irori_services_mods::mod_batch::deploy_method_key(
                    ModDeployMethod::Vfs,
                )),
                view.list.method == ModDeployMethod::Vfs,
                cx.listener(|this, _, w, cx| {
                    this.set_deploy_method(ModDeployMethod::Vfs, w, cx);
                }),
            ));
        }
        opts.push(seg_opt(
            "mq-method-hardlinks",
            t(irori_services_mods::mod_batch::deploy_method_key(
                ModDeployMethod::Hardlinks,
            )),
            view.list.method == ModDeployMethod::Hardlinks,
            cx.listener(|this, _, w, cx| {
                this.set_deploy_method(ModDeployMethod::Hardlinks, w, cx);
            }),
        ));
        opts.push(seg_opt(
            "mq-method-symlinks",
            t(irori_services_mods::mod_batch::deploy_method_key(
                ModDeployMethod::Symlinks,
            )),
            view.list.method == ModDeployMethod::Symlinks,
            cx.listener(|this, _, w, cx| {
                this.set_deploy_method(ModDeployMethod::Symlinks, w, cx);
            }),
        ));
        let method_ctrl = capsule_choice(opts, running, cx);
        field_row(
            RowState {
                label: t("settings.mods_quick.deploy_method_label"),
                tooltip: Some((
                    "mq-deploy-method".into(),
                    t("settings.mods_quick.deploy_method_tip"),
                )),
                ..Default::default()
            },
            method_ctrl,
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_deployment_disclosure(
        &self,
        view: &ModsView,
        running: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let deploy_label = t(irori_services_mods::mod_batch::deploy_method_key(
            view.list.method,
        ));

        let mut summary_parts: Vec<String> = vec![deploy_label.to_string()];
        if let Some(se) = view
            .script_extender
            .as_ref()
            .filter(|se| se.available || se.in_use)
        {
            let part = if se.in_use {
                t_args("settings.mods_quick.extender_active", &[("name", se.name)])
            } else {
                t_args("settings.mods_quick.extender_ready", &[("name", se.name)])
            };
            summary_parts.push(part.to_string());
        }
        if !view.list.tools.is_empty() {
            summary_parts.push(
                t_args(
                    "settings.mods_quick.tools_summary",
                    &[("count", &view.list.tools.len().to_string())],
                )
                .to_string(),
            );
        }
        if view.written_files > 0 {
            summary_parts.push(
                t_args(
                    "settings.mods_quick.written_summary",
                    &[("count", &view.written_files.to_string())],
                )
                .to_string(),
            );
        }
        if view.rar_missing {
            summary_parts.push(t("settings.mods_quick.rar_summary").to_string());
        }
        let summary: Option<SharedString> =
            (!summary_parts.is_empty()).then(|| summary_parts.join(" · ").into());

        let mut card = group_panel(cx).overflow_hidden().child(disclosure_row(
            "mq-deployment-disclosure",
            Some(IconName::ShieldCheck),
            t("settings.mods_quick.deployment_title"),
            summary,
            self.disclosure_open,
            cx,
            cx.listener(|this, _, _, cx| {
                this.disclosure_open = !this.disclosure_open;
                cx.notify();
            }),
        ));

        if !self.disclosure_open {
            return Some(card.into_any_element());
        }

        let border_row =
            |child: AnyElement| div().border_t_1().border_color(c.hairline).child(child);

        card = card.child(border_row(self.render_deploy_method_row(view, running, cx)));

        if cfg!(target_os = "linux") {
            let alias_switch = Switch::new("mq-case-aliases")
                .checked(view.list.case_alias_symlinks)
                .disabled(running)
                .on_click(cx.listener(|this, checked: &bool, w, cx| {
                    this.set_case_alias_symlinks(*checked, w, cx);
                }))
                .into_any_element();
            card = card.child(border_row(
                field_row(
                    RowState {
                        label: t("settings.mods_quick.case_alias_label"),
                        help: t("settings.mods_quick.case_alias_help"),
                        ..Default::default()
                    },
                    alias_switch,
                    cx,
                )
                .into_any_element(),
            ));
        }

        let tools_btn = Button::new("mq-open-mod-tools")
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Wrench)
            .label(t("settings.mods_quick.mod_tools_open"))
            .on_click(cx.listener(|this, _, w, cx| this.open_mod_tools(w, cx)))
            .into_any_element();
        card = card.child(border_row(
            field_row(
                RowState {
                    label: t("settings.mods_quick.mod_tools_label"),
                    help: t("settings.mods_quick.mod_tools_help"),
                    ..Default::default()
                },
                tools_btn,
                cx,
            )
            .into_any_element(),
        ));

        if let Some(se) = view
            .script_extender
            .as_ref()
            .filter(|se| se.available || se.in_use || se.steam)
        {
            let help: SharedString = if se.steam {
                t_args("settings.mods_quick.extender_steam", &[("name", se.name)])
            } else {
                se.loader.clone().into()
            };
            let se_switch = Switch::new("mq-script-extender")
                .checked(se.in_use)
                .disabled(running || se.steam)
                .on_click(cx.listener(|this, checked: &bool, w, cx| {
                    this.set_script_extender(*checked, w, cx);
                }))
                .into_any_element();
            card = card.child(border_row(
                field_row(
                    RowState {
                        label: t_args("settings.mods_quick.extender_label", &[("name", se.name)]),
                        help,
                        tooltip: Some((
                            "mq-script-extender".into(),
                            t_args(
                                "settings.mods_quick.extender_tip",
                                &[("loader", &se.loader)],
                            ),
                        )),
                        ..Default::default()
                    },
                    se_switch,
                    cx,
                )
                .into_any_element(),
            ));
        }

        if view.written_files > 0 {
            let count = view.written_files;
            let clear_btn = Button::new("mq-clear-written")
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .disabled(running)
                .label(t("settings.mods_quick.written_clear"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.confirm_clear_written(count, w, cx);
                }))
                .into_any_element();
            card = card.child(border_row(
                field_row(
                    RowState {
                        label: t_args(
                            "settings.mods_quick.written_label",
                            &[("count", &count.to_string())],
                        ),
                        help: t("settings.mods_quick.written_help"),
                        ..Default::default()
                    },
                    clear_btn,
                    cx,
                )
                .into_any_element(),
            ));
        }

        if view.rar_missing {
            let (radius, mono) = {
                let th = cx.theme();
                (th.radius, th.mono_font_family.clone())
            };
            let cmd_ctrl: AnyElement = match view.seven_zip_command {
                Some(cmd) => h_flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded(radius)
                            .bg(c.bg)
                            .border_1()
                            .border_color(c.hairline)
                            .font_family(mono)
                            .text_xs()
                            .child(cmd),
                    )
                    .child(
                        Button::new("mq-copy-7zip")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Copy)
                            .label(t("settings.mods_quick.copy_command"))
                            .on_click(move |_, w, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(cmd.to_string()));
                                w.push_notification(
                                    Notification::success(t("settings.mods_quick.command_copied")),
                                    cx,
                                );
                            }),
                    )
                    .into_any_element(),
                None => div().into_any_element(),
            };
            card = card.child(border_row(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_2p5()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(12.))
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(label_with_tooltip(
                                        t("settings.mods_quick.rar_label"),
                                        None,
                                        c.muted,
                                    ))
                                    .child(Pill::tonal(
                                        t("settings.mods_quick.rar_optional"),
                                        PillTone::Warning,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(t("settings.mods_quick.rar_help")),
                            ),
                    )
                    .child(cmd_ctrl)
                    .into_any_element(),
            ));
        }

        Some(card.into_any_element())
    }
}
