//! Keep edits staged. A conflicting external layer can be turned off directly.
//! Enabling a new layer waits for the OptiScaler INI write to succeed.
use super::*;
use crate::frame_gen::Method;
use gpui_kit::InteractiveElement as _;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use irori_ui::components::status_banner;
use irori_ui::settings_widgets::{ConfirmDialogSpec, open_confirm_dialog};

pub(super) fn disable_fg(config: &mut OptiscalerConfig) {
    config.enable_anr_fg = false;
    config.fg_input = FgInput::Auto;
    config.fg_output = FgOutput::NoFg;
}

fn generates(config: &OptiscalerConfig) -> bool {
    config.enable_anr_fg || is_generating_fg_output(config.fg_output)
}

pub(super) fn latency_conflict(c: &OptiscalerConfig) -> bool {
    c.gpu_driver != GpuDriverMode::Nvidia
        && !c.enable_anr_fg
        && c.effective_low_latency() == LowLatencyOutput::AntiLag2
        && (c.fg_input == FgInput::FsrFg || c.fg_output == FgOutput::FsrFg)
}

impl OptiscalerPanel {
    pub(crate) fn embedded_fg(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .children(self.generation_warnings(cx))
            .child(self.render_framegen_editor(self.busy.is_some(), cx))
            .into_any_element()
    }

    pub(super) fn block_incompatible(
        &self,
        c: &OptiscalerConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if latency_conflict(c) {
            window.push_notification(
                Notification::error(t("settings.optiscaler.fg_al2_conflict")),
                cx,
            );
            return true;
        }
        if generates(c)
            && let Some(engine) = active_frame_gen_engine_name(&backend(cx).settings.game(&self.id))
        {
            window.push_notification(
                Notification::info(t_args(
                    "settings.optiscaler.fg_conflict",
                    &[("engine", engine)],
                )),
                cx,
            );
            cx.emit(OpenFrameGenRequested);
            return true;
        }
        false
    }

    pub(crate) fn guard_switch(
        &mut self,
        target: Method,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy.is_some() || self.probing_manifest || matches!(self.load, Load::Loading) {
            window.push_notification(Notification::info(t("settings.common.loading")), cx);
            return true;
        }
        if !self.is_installed_and_enabled() {
            return false;
        }
        let installed = self.current_manifest().and_then(|m| m.optiscaler.as_ref());
        if !installed.is_some_and(generates) && !generates(&self.config) {
            return false;
        }
        let Some(status) = self.status() else {
            if let Load::Failed(reason) = &self.load {
                window.push_notification(Notification::error(reason.clone()), cx);
                self.reload(window, cx);
                return true;
            }
            self.activate(window, cx);
            window.push_notification(Notification::info(t("settings.common.loading")), cx);
            return true;
        };
        // A method switch must never commit unrelated edits in other lanes.
        if pending_change_count(status, &self.config, self.chosen_exe.as_deref()) != 0 {
            window.push_notification(Notification::info(t("settings.graphics.review_fg")), cx);
            return true;
        }
        let panel = cx.entity().downgrade();
        let name = target
            .brand_name()
            .map(SharedString::new_static)
            .unwrap_or_else(|| t("settings.framegen.method.none"));
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "switch-optiscaler-fg",
                icon: IconName::TriangleAlert,
                title: t_args(
                    "settings.optiscaler.switch_channel",
                    &[("channel", name.as_ref())],
                ),
                description: t("settings.graphics.switch_fg"),
                confirm_label: t("settings.optiscaler.apply"),
                danger: false,
            },
            move |w, cx| {
                drop(panel.update(cx, |p, cx| {
                    if p.status().is_some_and(|s| {
                        pending_change_count(s, &p.config, p.chosen_exe.as_deref()) == 0
                    }) && p.is_installed_and_enabled()
                    {
                        p.run_change(false, false, Some(target), w, cx);
                    }
                }));
            },
            window,
            cx,
        );
        true
    }

    pub(super) fn request_channel(
        &mut self,
        next: OptiscalerChannel,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.enable_anr_fg && next == OptiscalerChannel::Stable {
            self.confirm_anr(false, w, cx);
        } else {
            self.set_channel(next, w, cx);
        }
    }

    pub(super) fn toggle_anr(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        if on {
            self.confirm_anr(true, w, cx);
        } else {
            stage_anr(&mut self.config, &mut self.manual_fg, false);
            self.config_initialized = true;
            cx.notify();
        }
    }

    fn confirm_anr(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.entity().downgrade();
        let spec = if on {
            ConfirmDialogSpec {
                id_prefix: "anr-nightly",
                icon: IconName::Sparkles,
                title: t("settings.optiscaler.anr_fg.label"),
                description: t("settings.optiscaler.anr_fg.confirm"),
                confirm_label: t("settings.optiscaler.anr_fg.enable"),
                danger: false,
            }
        } else {
            ConfirmDialogSpec {
                id_prefix: "anr-stable",
                icon: IconName::TriangleAlert,
                title: t("settings.optiscaler.anr_fg.stop"),
                description: t("settings.optiscaler.anr_fg.stable"),
                confirm_label: t("settings.optiscaler.channel.stable"),
                danger: false,
            }
        };
        open_confirm_dialog(
            spec,
            move |window, cx| {
                drop(panel.update(cx, |p, cx| {
                    if p.busy.is_some() {
                        return;
                    }
                    stage_anr(&mut p.config, &mut p.manual_fg, on);
                    p.config_initialized = true;
                    p.set_channel(
                        if on {
                            OptiscalerChannel::Nightly
                        } else {
                            OptiscalerChannel::Stable
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }));
            },
            w,
            cx,
        );
    }

    pub(super) fn generation_warnings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut alerts = Vec::new();
        let busy = self.busy.is_some();
        if self.config.enable_anr_fg && self.config.channel != OptiscalerChannel::Nightly {
            let mut night = CapsuleBtn::outline(
                "optiscaler-anr-switch-nightly",
                t("settings.optiscaler.anr_fg.switch_nightly"),
            );
            night.disabled = busy;
            night.on_click =
                Some(Box::new(cx.listener(|p, _, w, cx| {
                    p.set_channel(OptiscalerChannel::Nightly, w, cx)
                })));
            alerts.push(status_banner(
                "optiscaler-anr-nightly-banner".into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                t("settings.optiscaler.anr_fg.needs_nightly"),
                Some(night.into_any_element()),
                cx,
            ));
        }
        if latency_conflict(&self.config) {
            let mut fix = CapsuleBtn::outline("fg-use-latencyflex", "LatencyFlex".into());
            fix.disabled = busy;
            fix.on_click = Some(Box::new(cx.listener(|p, _, w, cx| {
                p.edit_fg(
                    |c| {
                        c.low_latency_output = LowLatencyOutput::LatencyFlex;
                        c.force_latency_flex = true;
                    },
                    w,
                    cx,
                )
            })));
            alerts.push(status_banner(
                "optiscaler-latency-conflict".into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                t("settings.optiscaler.fg_al2_conflict"),
                Some(fix.into_any_element()),
                cx,
            ));
        }
        if generates(&self.config)
            && let Some(engine) = active_frame_gen_engine_name(&backend(cx).settings.game(&self.id))
        {
            let panel = cx.entity().downgrade();
            let choose = Button::new("optiscaler-choose-generator")
                .small()
                .outline()
                .disabled(busy)
                .debug_selector(|| "optiscaler-choose-generator".into())
                .label(t("settings.optiscaler.fg_choose"))
                .dropdown_menu(move |menu, _, _| {
                    let keep = panel.clone();
                    let use_opti = panel.clone();
                    let open = panel.clone();
                    menu.item(
                        PopupMenuItem::new(t_args(
                            "settings.optiscaler.fg_use",
                            &[("engine", engine)],
                        ))
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            drop(use_opti.update(cx, |p, cx| {
                                if p.busy.is_none()
                                    && active_frame_gen_engine_name(
                                        &backend(cx).settings.game(&p.id),
                                    ) == Some(engine)
                                {
                                    crate::frame_gen::save_method(&p.id, Method::Off, cx);
                                    cx.notify();
                                }
                            }));
                        }),
                    )
                    .item(
                        PopupMenuItem::new(t_args(
                            "settings.optiscaler.fg_keep",
                            &[("engine", engine)],
                        ))
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            drop(keep.update(cx, |p, cx| {
                                if p.busy.is_none() {
                                    stage_anr(&mut p.config, &mut p.manual_fg, false);
                                    p.config.fg_output = FgOutput::NoFg;
                                    p.config_initialized = true;
                                    cx.notify();
                                }
                            }));
                        }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(t("settings.optiscaler.open_frame_gen")).on_click(
                            move |_, _, cx| {
                                drop(open.update(cx, |_, cx| cx.emit(OpenFrameGenRequested)));
                            },
                        ),
                    )
                });
            alerts.push(status_banner(
                "optiscaler-fg-conflict-banner".into(),
                IconName::TriangleAlert,
                PillTone::Warning,
                t_args("settings.optiscaler.fg_conflict", &[("engine", engine)]),
                Some(choose.into_any_element()),
                cx,
            ));
        }
        alerts
    }

    pub(super) fn edit_fg(
        &mut self,
        edit: impl FnOnce(&mut OptiscalerConfig),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.config.clone();
        edit(&mut next);
        if !latency_conflict(&next) {
            self.config = next;
            self.config_initialized = true;
            cx.notify();
            return;
        }
        let panel = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "switch-latency-flex",
                icon: IconName::TriangleAlert,
                title: t_args(
                    "settings.optiscaler.switch_channel",
                    &[("channel", "LatencyFlex")],
                ),
                description: t("settings.optiscaler.fg_al2_conflict"),
                confirm_label: "LatencyFlex".into(),
                danger: false,
            },
            move |_, cx| {
                drop(panel.update(cx, |p, cx| {
                    let mut next = next.clone();
                    next.low_latency_output = LowLatencyOutput::LatencyFlex;
                    next.force_latency_flex = true;
                    p.config = next;
                    p.config_initialized = true;
                    cx.notify();
                }));
            },
            window,
            cx,
        );
    }
}

fn stage_anr(c: &mut OptiscalerConfig, manual: &mut Option<(FgInput, FgOutput)>, on: bool) {
    if c.enable_anr_fg == on {
        return;
    }
    c.enable_anr_fg = on;
    if on {
        *manual = Some((c.fg_input, c.fg_output));
        c.fg_input = FgInput::NvngxFg;
        c.fg_output = FgOutput::Auto;
    } else if let Some((input, output)) = manual.take() {
        (c.fg_input, c.fg_output) = (input, output);
    } else if c.fg_input == FgInput::NvngxFg {
        c.fg_input = FgInput::Auto;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anr_round_trip_and_discard_recover_manual_settings() {
        let mut cfg = OptiscalerConfig {
            fg_input: FgInput::XeFg,
            fg_output: FgOutput::OptiFg,
            anr_fg_max_generated: 4,
            anr_fg_scene_cut: Some(false),
            ..Default::default()
        };
        let original = cfg.clone();
        let mut manual = None;
        stage_anr(&mut cfg, &mut manual, true);
        assert!(cfg.enable_anr_fg);
        assert_eq!(cfg.fg_input, FgInput::NvngxFg);
        assert_eq!(cfg.fg_output, FgOutput::Auto);
        let saved = (cfg.clone(), manual);
        stage_anr(&mut cfg, &mut manual, false);
        assert_eq!(cfg, original);
        (cfg, manual) = saved;
        stage_anr(&mut cfg, &mut manual, true);
        stage_anr(&mut cfg, &mut manual, false);
        assert_eq!(cfg, original);
        assert!(manual.is_none());
    }
    #[test]
    fn old_anr_manifest_without_manual_snapshot_resets_only_the_provider() {
        let mut cfg = OptiscalerConfig {
            enable_anr_fg: true,
            fg_input: FgInput::NvngxFg,
            fg_output: FgOutput::NoFg,
            ..Default::default()
        };
        stage_anr(&mut cfg, &mut None, false);
        assert!(!cfg.enable_anr_fg);
        assert_eq!(cfg.fg_input, FgInput::Auto);
        assert_eq!(cfg.fg_output, FgOutput::NoFg);
    }
    #[test]
    fn switching_preserves_anr_preferences() {
        let mut c = OptiscalerConfig {
            enable_anr_fg: true,
            anr_fg_max_generated: 4,
            anr_fg_scene_cut: Some(false),
            ..Default::default()
        };
        assert!(generates(&c));
        disable_fg(&mut c);
        assert!(!generates(&c));
        assert_eq!(c.anr_fg_max_generated, 4);
        assert_eq!(c.anr_fg_scene_cut, Some(false));
    }
    #[test]
    fn latency_guard_covers_input_and_output() {
        let mut c = OptiscalerConfig {
            low_latency_output: LowLatencyOutput::AntiLag2,
            fg_input: FgInput::FsrFg,
            ..Default::default()
        };
        assert!(latency_conflict(&c));
        c.fg_input = FgInput::Auto;
        c.fg_output = FgOutput::FsrFg;
        assert!(latency_conflict(&c));
        c.low_latency_output = LowLatencyOutput::LatencyFlex;
        assert!(!latency_conflict(&c));
    }
}
