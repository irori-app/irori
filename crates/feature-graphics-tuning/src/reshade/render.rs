//! ReShade setup, preset controls, shortcuts, and optional maintenance.
use gpui_kit::assets::IconName;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_reshade::{Manifest, ReshadeConfig, ReshadeConfigPatch, reshade_ini};
use irori_services_media_tuning::ReshadeStatus;
use irori_ui::components::{
    CapsuleBtn, DisclosureRow, Pill, PillTone, SectionCard, SettingRow, art_img,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend};

use super::{ReshadePanel, card};
use crate::graphics_mods::{
    CapsuleBtnExt as _, ModBusy, ModStateLabels, anticheat_pill, label_with_tip, render_mod_state,
};
use irori_ui::settings_widgets::{capsule_input_shell, muted};

impl ReshadePanel {
    fn render_not_installed(&self, status: &ReshadeStatus, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let busy = self.state.busy.is_some();
        let target = status
            .target_exe
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| t("settings.reshade.target_auto"));
        let mut badges =
            vec![Pill::neutral(t("settings.reshade.not_installed")).into_any_element()];
        badges.extend(anticheat_pill(&status.anticheat));
        SectionCard::new()
            .row(card::header(
                IconName::Sparkles,
                c.info,
                t("settings.reshade.label"),
                badges,
                cx,
            ))
            .row(
                div()
                    .px_4()
                    .py_3()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("settings.reshade.help"))
                    .into_any_element(),
            )
            .row(
                card::row()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.field.target_exe.label")),
                    )
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2()
                            .child(div().min_w_0().truncate().text_sm().child(target))
                            .child(
                                CapsuleBtn::icon_only(
                                    "reshade-choose",
                                    IconName::FolderOpen,
                                    t("settings.reshade.choose_program"),
                                )
                                .with_disabled(busy)
                                .on_click_fn(
                                    cx.listener(|this, _, w, cx| this.choose_program(w, cx)),
                                ),
                            ),
                    )
                    .into_any_element(),
            )
            .row(
                card::row()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.reshade.graphics_api")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.muted)
                            .child(t("settings.reshade.target_auto")),
                    )
                    .into_any_element(),
            )
            .row(
                card::row()
                    .justify_end()
                    .child(
                        CapsuleBtn::primary(
                            "reshade-install",
                            t("settings.reshade.install_button"),
                        )
                        .with_icon(IconName::Download)
                        .with_disabled(busy)
                        .on_click_fn(cx.listener(|this, _, w, cx| this.ask_install(None, w, cx))),
                    )
                    .into_any_element(),
            )
            .into_any_element()
    }

    fn render_installed(
        &self,
        status: &ReshadeStatus,
        m: &Manifest,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let busy =
            self.state.busy.is_some() || self.saving_config || self.installing_pack.is_some();
        let mut actions = Vec::new();
        actions.extend(anticheat_pill(&status.anticheat));
        if !m.complete {
            actions.push(
                Pill::tonal(t("settings.renodx.badge.incomplete"), PillTone::Danger)
                    .into_any_element(),
            );
        } else {
            if status.update_available()
                && let Some(latest) = &status.latest
            {
                actions.push(
                    CapsuleBtn::outline(
                        "reshade-update",
                        t_args("settings.reshade.update", &[("version", latest)]),
                    )
                    .with_disabled(busy)
                    .on_click_fn(cx.listener(|this, _, w, cx| this.install(None, false, w, cx)))
                    .into_any_element(),
                );
            }
            actions.push(
                Switch::new("reshade-enabled")
                    .checked(m.enabled)
                    .disabled(busy)
                    .accessibility_label(t("settings.reshade.enabled"))
                    .on_change(cx.listener(|this, on: &bool, w, cx| this.set_enabled(*on, w, cx)))
                    .into_any_element(),
            );
        }
        let mut more = CapsuleBtn::icon_only(
            "reshade-manage",
            IconName::Ellipsis,
            t("settings.reshade.manage"),
        )
        .on_click_fn(cx.listener(|this, _, _, cx| {
            this.manage_open = !this.manage_open;
            cx.notify();
        }));
        more.toggled = Some(self.manage_open);
        actions.push(more.into_any_element());
        let mut main = SectionCard::new().row(card::header(
            IconName::Sparkles,
            c.info,
            t("settings.reshade.label"),
            actions,
            cx,
        ));
        if !m.complete {
            main = main.row(
                card::row()
                    .text_sm()
                    .text_color(c.warn_fg)
                    .child(t("settings.reshade.incomplete"))
                    .into_any_element(),
            );
        }
        if self.manage_open || !m.complete {
            let folder = m.dir.clone();
            main = main.row(
                card::row()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .child(Pill::neutral(format!("v{}", m.version).into()))
                            .child(Pill::neutral(m.dll.clone().into()))
                            .child(Pill::neutral(m.api.label().into()))
                            .when(m.addon, |d| {
                                d.child(Pill::tonal(
                                    t("settings.reshade.addon_badge"),
                                    PillTone::Primary,
                                ))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                CapsuleBtn::icon_only(
                                    "reshade-refresh",
                                    IconName::RefreshCw,
                                    t("settings.mods_quick.check_updates"),
                                )
                                .with_disabled(busy)
                                .on_click_fn(cx.listener(|this, _, w, cx| this.reload(w, cx))),
                            )
                            .child(
                                CapsuleBtn::icon_only(
                                    "reshade-manage-folder",
                                    IconName::FolderOpen,
                                    t("settings.reshade.config.open_folder"),
                                )
                                .on_click_fn(move |_, _, cx| cx.open_with_system(&folder)),
                            )
                            .child(
                                CapsuleBtn::danger("reshade-remove", t("settings.common.remove"))
                                    .with_loading(self.state.busy == Some(ModBusy::Removing))
                                    .with_disabled(busy)
                                    .on_click_fn(
                                        cx.listener(|this, _, w, cx| this.confirm_remove(w, cx)),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let config = status.config.as_ref().filter(|_| m.complete);
        if let Some(cfg) = config {
            main = main.row(self.preset_row(status, cfg, busy, cx));
        }
        if m.complete {
            main = main.row(self.render_shader_packs_disclosure(&m.dir, cx));
        }
        if config.is_some() {
            for (id, label, help, ctrl) in [
                (
                    "reshade-overlay-key-tip",
                    t("settings.reshade.config.overlay_key_label"),
                    t("settings.reshade.config.overlay_key_help"),
                    self.overlay_key.clone(),
                ),
                (
                    "reshade-effects-key-tip",
                    t("settings.reshade.config.effects_key_label"),
                    t("settings.reshade.config.effects_key_help"),
                    self.effects_key.clone(),
                ),
            ] {
                main = main.row(
                    card::row()
                        .child(label_with_tip(label, id, help, true, cx))
                        .child(ctrl)
                        .into_any_element(),
                );
            }
        }
        let advanced = DisclosureRow::new(
            "reshade-advanced".into(),
            t("settings.reshade.interface_performance"),
            self.advanced_open,
            Box::new(cx.listener(|this, _, _, cx| {
                this.advanced_open = !this.advanced_open;
                cx.notify();
            })),
        )
        .icon(IconName::SlidersHorizontal);
        let mut extra = SectionCard::new().row(div().py_2().child(advanced).into_any_element());
        if self.advanced_open {
            if let Some(cfg) = config {
                extra = extra.rows(self.interface_rows(cfg, busy, cx));
            }
            let dir = m.dir.clone();
            let ini = reshade_ini::ini_path(&dir);
            extra = extra.row(
                card::row()
                    .justify_start()
                    .child(
                        CapsuleBtn::outline(
                            "reshade-open-ini",
                            t("settings.reshade.config.open_ini"),
                        )
                        .with_icon(IconName::FileText)
                        .on_click_fn(move |_, _, cx| cx.open_with_system(&ini)),
                    )
                    .child(
                        CapsuleBtn::outline(
                            "reshade-open-folder",
                            t("settings.reshade.config.open_folder"),
                        )
                        .with_icon(IconName::FolderOpen)
                        .on_click_fn(move |_, _, cx| cx.open_with_system(&dir)),
                    )
                    .into_any_element(),
            );
        }
        v_flex()
            .w_full()
            .gap_3p5()
            .child(main)
            .child(extra)
            .into_any_element()
    }

    fn preset_row(
        &self,
        status: &ReshadeStatus,
        cfg: &ReshadeConfig,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let preview = cfg.preset_path.as_deref().and_then(|preset| {
            let game = backend(cx).game(&self.id)?;
            let art = art_img(game.wide_cover_art()?, 960, false, cx)?;
            Some(
                div()
                    .relative()
                    .w_full()
                    .h(rems(5.))
                    .rounded_lg()
                    .overflow_hidden()
                    .child(art.size_full().object_fit(ObjectFit::Cover))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .bottom_0()
                            .right_0()
                            .bg(c.bg.opacity(0.83))
                            .px_3()
                            .py_1()
                            .text_sm()
                            .text_color(c.fg)
                            .truncate()
                            .child(t_args(
                                "settings.reshade.preset_example",
                                &[("preset", preset)],
                            )),
                    ),
            )
        });
        v_flex()
            .w_full()
            .children(preview.map(|art| div().px_4().pt_3().child(art)))
            .child(
                card::row()
                    .child(label_with_tip(
                        t("settings.reshade.config.preset_label"),
                        "reshade-preset",
                        t("settings.reshade.config.preset_help"),
                        true,
                        cx,
                    ))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .min_w_0()
                            .gap_2()
                            .when(
                                !status.presets.is_empty() || cfg.preset_path.is_some(),
                                |row| {
                                    row.child(
                                        capsule_input_shell(cx).w(rems(10.)).min_w_0().child(
                                            Select::new(&self.preset_select)
                                                .appearance(false)
                                                .small()
                                                .disabled(busy)
                                                .accessibility_label(t(
                                                    "settings.reshade.config.preset_label",
                                                ))
                                                .placeholder(t(
                                                    "settings.reshade.config.preset_placeholder",
                                                )),
                                        ),
                                    )
                                },
                            )
                            .child(
                                CapsuleBtn::outline(
                                    "reshade-import-preset",
                                    t("settings.reshade.config.import_preset"),
                                )
                                .with_icon(IconName::Upload)
                                .with_disabled(busy)
                                .on_click_fn(
                                    cx.listener(|this, _, w, cx| this.choose_preset(w, cx)),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn interface_rows(
        &self,
        cfg: &ReshadeConfig,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let toggle = |id: &'static str,
                      label: SharedString,
                      help: SharedString,
                      on: bool,
                      patch: fn(bool) -> ReshadeConfigPatch| {
            let sw = Switch::new(id)
                .checked(on)
                .disabled(disabled)
                .accessibility_label(label.clone())
                .on_change(
                    cx.listener(move |this, v: &bool, w, cx| this.update_config(patch(*v), w, cx)),
                )
                .into_any_element();
            SettingRow::new(label, sw)
                .tooltip(format!("{id}-tip").into(), help)
                .into_any_element()
        };
        vec![
            toggle(
                "reshade-skip-tutorial",
                t("settings.reshade.config.skip_tutorial_label"),
                t("settings.reshade.config.skip_tutorial_help"),
                cfg.skip_tutorial,
                |on| ReshadeConfigPatch {
                    skip_tutorial: Some(on),
                    ..Default::default()
                },
            ),
            toggle(
                "reshade-performance-mode",
                t("settings.reshade.config.performance_mode_label"),
                t("settings.reshade.config.performance_mode_help"),
                cfg.performance_mode,
                |on| ReshadeConfigPatch {
                    performance_mode: Some(on),
                    ..Default::default()
                },
            ),
            toggle(
                "reshade-show-clock",
                t("settings.reshade.config.show_clock_label"),
                t("settings.reshade.config.show_clock_help"),
                cfg.show_clock,
                |on| ReshadeConfigPatch {
                    show_clock: Some(on),
                    ..Default::default()
                },
            ),
            toggle(
                "reshade-show-fps",
                t("settings.reshade.config.show_fps_label"),
                t("settings.reshade.config.show_fps_help"),
                cfg.show_fps,
                |on| ReshadeConfigPatch {
                    show_fps: Some(on),
                    ..Default::default()
                },
            ),
        ]
    }
}

impl Render for ReshadePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.applies(cx) {
            return div()
                .py_3()
                .child(muted(t("settings.reshade.unsupported"), cx))
                .into_any_element();
        }
        let on_cancel = Box::new(cx.listener(|this, _, _, cx| {
            this.state.cancel();
            cx.notify();
        }));
        let on_retry = Box::new(cx.listener(|this, _, w, cx| this.reload(w, cx)));
        render_mod_state(
            ModStateLabels {
                id_prefix: "reshade",
                debug_id: None,
                title: t("settings.reshade.label"),
                checking: t("settings.reshade.checking"),
            },
            &self.state,
            on_cancel,
            on_retry,
            |s, cx| match &s.manifest {
                Some(m) => self.render_installed(s, m, cx),
                None => self.render_not_installed(s, cx),
            },
            cx,
        )
    }
}
