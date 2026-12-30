//! Prefix-level Settings section of [`super::PrefixDetailView`]: Wine/Proton
//! build, Wine runtime toggles, DLL overrides, and environment variables.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::DllOverride;
use irori_services_prefixes::{PrefixDetail, PrefixServiceExt as _};
use irori_settings_schema::EnvVar;
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::PrefixDetailView;
use crate::common::notify_error;
use crate::wine::ui::{PillTone, eid, muted_xs, pill, pill_btn};

impl PrefixDetailView {
    pub(super) fn select_prefix_wine(
        &mut self,
        bin: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = bin
            .filter(|s| !s.is_empty())
            .and_then(|b| self.wines.iter().find(|w| w.bin == b))
            .and_then(|w| serde_json::to_value(w).ok());
        self.write_prefix_setting("wineVersion", value, window, cx);
    }

    pub(super) fn write_prefix_setting(
        &mut self,
        key: &'static str,
        value: Option<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, path) = (backend(cx), self.path.clone());
        let task = irori_ui::run(cx, async move {
            b.update_prefix_settings(&path, key, value)
                .await
                .map(|_| ())
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                if let Err(e) = res {
                    notify_error(
                        t("manage.wine.prefixes.detail.settings_failed"),
                        &e,
                        window,
                        cx,
                    );
                }
                this.reload(window, cx);
            }) {
                tracing::debug!("prefix detail closed after setting update: {e:#}");
            }
        })
        .detach();
    }

    fn add_env_var(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.env_key_input.read(cx).value().trim().to_string();
        if key.is_empty() {
            return;
        }
        let val = self.env_val_input.read(cx).value().to_string();
        let mut vars = self
            .detail
            .as_ref()
            .and_then(|d| d.prefix_overrides.0.get("enviromentOptions"))
            .and_then(|v| serde_json::from_value::<Vec<EnvVar>>(v.clone()).ok())
            .unwrap_or_default();
        vars.retain(|e| e.key != key);
        vars.push(EnvVar { key, value: val });
        self.env_key_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.env_val_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        if let Ok(json) = serde_json::to_value(vars) {
            self.write_prefix_setting("enviromentOptions", Some(json), window, cx);
        }
    }

    fn remove_env_var(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut vars = self
            .detail
            .as_ref()
            .and_then(|d| d.prefix_overrides.0.get("enviromentOptions"))
            .and_then(|v| serde_json::from_value::<Vec<EnvVar>>(v.clone()).ok())
            .unwrap_or_default();
        vars.retain(|e| e.key != key);
        let next = (!vars.is_empty())
            .then(|| serde_json::to_value(vars).ok())
            .flatten();
        self.write_prefix_setting("enviromentOptions", next, window, cx);
    }

    fn add_dll_override(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dll = self.dll_name_input.read(cx).value().trim().to_string();
        if dll.is_empty() {
            return;
        }
        let mode = self.dll_mode_input.read(cx).value().trim().to_string();
        let mode = if mode.is_empty() {
            "n,b".to_string()
        } else {
            mode
        };
        let mut list = self
            .detail
            .as_ref()
            .and_then(|d| d.prefix_overrides.0.get("iroriDllOverrides"))
            .and_then(|v| serde_json::from_value::<Vec<DllOverride>>(v.clone()).ok())
            .unwrap_or_default();
        list.retain(|d| !d.dll.eq_ignore_ascii_case(&dll));
        list.push(DllOverride { dll, mode });
        self.dll_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.dll_mode_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        if let Ok(json) = serde_json::to_value(list) {
            self.write_prefix_setting("iroriDllOverrides", Some(json), window, cx);
        }
    }

    fn remove_dll_override(&mut self, dll: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut list = self
            .detail
            .as_ref()
            .and_then(|d| d.prefix_overrides.0.get("iroriDllOverrides"))
            .and_then(|v| serde_json::from_value::<Vec<DllOverride>>(v.clone()).ok())
            .unwrap_or_default();
        list.retain(|d| !d.dll.eq_ignore_ascii_case(&dll));
        let next = (!list.is_empty())
            .then(|| serde_json::to_value(list).ok())
            .flatten();
        self.write_prefix_setting("iroriDllOverrides", next, window, cx);
    }

    pub(super) fn render_settings_section(
        &self,
        detail: &PrefixDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let eff = &detail.effective_settings;
        let ov = &detail.prefix_overrides;

        let toggles: [(&'static str, SharedString, bool); 8] = [
            (
                "autoInstallDxvk",
                t("manage.wine.prefixes.detail.opt_dxvk"),
                eff.auto_install_dxvk,
            ),
            (
                "autoInstallVkd3d",
                t("manage.wine.prefixes.detail.opt_vkd3d"),
                eff.auto_install_vkd3d,
            ),
            (
                "enableEsync",
                t("manage.wine.prefixes.detail.opt_esync"),
                eff.enable_esync,
            ),
            (
                "enableFsync",
                t("manage.wine.prefixes.detail.opt_fsync"),
                eff.enable_fsync,
            ),
            (
                "iroriNtsync",
                t("manage.wine.prefixes.detail.opt_ntsync"),
                eff.ntsync,
            ),
            (
                "enableWineWayland",
                t("manage.wine.prefixes.detail.opt_wayland"),
                eff.enable_wine_wayland,
            ),
            (
                "enableHDR",
                t("manage.wine.prefixes.detail.opt_hdr"),
                eff.enable_hdr,
            ),
            (
                "disableUmu",
                t("manage.wine.prefixes.detail.opt_disable_umu"),
                eff.disable_umu,
            ),
        ];

        let mut toggle_rows = v_flex().w_full();
        for (ix, (key, label, val)) in toggles.into_iter().enumerate() {
            let overridden = ov.is_overridden(key);
            toggle_rows = toggle_rows.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .py_2()
                    .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().text_sm().child(label))
                            .when(overridden, |r| {
                                r.child(pill(
                                    t("manage.wine.prefixes.detail.prefix_override"),
                                    PillTone::Primary,
                                    false,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .when(overridden, |r| {
                                r.child(
                                    Button::new(eid("pfx-reset", key))
                                        .ghost()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::Undo2)
                                        .tooltip(t("manage.wine.prefixes.detail.reset_global"))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.write_prefix_setting(key, None, w, cx);
                                        })),
                                )
                            })
                            .child(Switch::new(eid("pfx-toggle", key)).checked(val).on_change(
                                cx.listener(move |this, on: &bool, w, cx| {
                                    this.write_prefix_setting(
                                        key,
                                        Some(serde_json::Value::Bool(*on)),
                                        w,
                                        cx,
                                    );
                                }),
                            )),
                    ),
            );
        }

        let env_vars: Vec<EnvVar> =
            ov.0.get("enviromentOptions")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
        let dlls: Vec<DllOverride> =
            ov.0.get("iroriDllOverrides")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

        let wine_overridden = ov.is_overridden("wineVersion");
        surface_box(cx)
            .w_full()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("manage.wine.prefixes.detail.settings_title")),
                    )
                    .child(muted_xs(t("manage.wine.prefixes.detail.settings_hint"), cx))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .child(t("manage.wine.prefixes.new.build_label")),
                                            )
                                            .when(wine_overridden, |r| {
                                                r.child(pill(
                                                    t("manage.wine.prefixes.detail.prefix_override"),
                                                    PillTone::Primary,
                                                    false,
                                                    cx,
                                                ))
                                            }),
                                    )
                                    .when(wine_overridden, |r| {
                                        r.child(
                                            Button::new("pfx-reset-wine")
                                                .ghost()
                                                .xsmall()
                                                .rounded_full()
                                                .icon(IconName::Undo2)
                                                .tooltip(t("manage.wine.prefixes.detail.reset_global"))
                                                .on_click(cx.listener(|this, _, w, cx| {
                                                    this.write_prefix_setting("wineVersion", None, w, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(Select::new(&self.wine_select)),
                    )
                    .child(toggle_rows)
                    .child(self.render_dll_section(dlls, cx))
                    .child(self.render_env_section(env_vars, cx)),
            )
            .into_any_element()
    }

    fn input_shell(
        input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let c = UiColors::of(cx);
        h_flex()
            .flex_1()
            .min_w_0()
            .px_2p5()
            .rounded_full()
            .bg(c.secondary.opacity(0.6))
            .border_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(input).appearance(false)),
            )
    }

    fn render_dll_section(&self, dlls: Vec<DllOverride>, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        v_flex()
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .child(t("manage.wine.prefixes.detail.dll_title")),
            )
            .children(dlls.into_iter().enumerate().map(|(ix, d)| {
                let name = d.dll.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(SharedString::from(format!("{}={}", d.dll, d.mode))),
                    )
                    .child(
                        Button::new(eid("pfx-dll-rm", ix))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::X)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.remove_dll_override(name.clone(), w, cx);
                            })),
                    )
            }))
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(Self::input_shell(&self.dll_name_input, cx))
                    .child(Self::input_shell(&self.dll_mode_input, cx))
                    .child(
                        pill_btn("pfx-dll-add", t("manage.wine.prefixes.detail.add"))
                            .outline()
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.add_dll_override(w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_env_section(&self, env_vars: Vec<EnvVar>, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        v_flex()
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .child(t("manage.wine.prefixes.detail.env_title")),
            )
            .children(env_vars.into_iter().enumerate().map(|(ix, v)| {
                let k = v.key.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .truncate()
                            .child(SharedString::from(format!("{}={}", v.key, v.value))),
                    )
                    .child(
                        Button::new(eid("pfx-env-rm", ix))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::X)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.remove_env_var(k.clone(), w, cx);
                            })),
                    )
            }))
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(Self::input_shell(&self.env_key_input, cx))
                    .child(Self::input_shell(&self.env_val_input, cx))
                    .child(
                        pill_btn("pfx-env-add", t("manage.wine.prefixes.detail.add"))
                            .outline()
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.add_env_var(w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
