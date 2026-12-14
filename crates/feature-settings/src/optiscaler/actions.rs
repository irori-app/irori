//! Install, update, apply, enable/disable, and removal actions for [`OptiscalerPanel`].

use super::*;

impl OptiscalerPanel {
    pub(super) fn ask_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let anticheat = self
            .status()
            .map(|s| s.anticheat.join(", "))
            .unwrap_or_default();
        let installed = self.status().is_some_and(|s| s.manifest.is_some());
        if anticheat.is_empty() || installed {
            self.install(window, cx);
            return;
        }
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.optiscaler.anticheat.title",
                    &[("title", &title)],
                ))
                .description(t_args(
                    "settings.optiscaler.anticheat.description",
                    &[("title", &title), ("anticheat", &anticheat)],
                ))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.anticheat.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.install(window, cx)).ok();
                    true
                })
        });
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.labels.choose_prompt.clone()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(exe) = paths.into_iter().next()
            {
                this.update(cx, |this, cx| {
                    this.chosen_exe = Some(exe);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(true, false, window, cx);
    }

    pub(super) fn apply_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_change(false, false, window, cx);
    }

    pub(super) fn discard_pending_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(installed) = self.status().and_then(|s| s.installed_config()).cloned() {
            let channel_changed = self.config.channel != installed.channel;
            self.config = installed;
            self.chosen_exe = None;
            self.sync_selects(window, cx);
            if channel_changed && self.busy.is_none() {
                self.reload(window, cx);
                return;
            }
            cx.notify();
        }
    }

    pub(super) fn reset_lane(&mut self, lane: OptiLane, cx: &mut Context<Self>) {
        let g = &self.global_config;
        match lane {
            OptiLane::Upscaling => {
                self.config.dx12_upscaler = g.dx12_upscaler;
                self.config.dx11_upscaler = g.dx11_upscaler;
                let fsr4 = g.effective_fsr4_mode();
                self.config.fsr4_gpu_mode = fsr4;
                self.config.force_fsr4_i8 = fsr4.uses_int8();
                self.config.spoof_dxgi = g.spoof_dxgi;
            }
            OptiLane::FrameGen => {
                self.config.fg_input = g.fg_input;
                self.config.fg_output = g.fg_output;
                self.config.streamline_spoofing = g.streamline_spoofing;
                self.config.force_mlfg_rdna3 = g.force_mlfg_rdna3;
            }
            OptiLane::Latency => {
                let ll = g.effective_low_latency();
                self.config.low_latency_output = ll;
                self.config.force_latency_flex = ll == LowLatencyOutput::LatencyFlex;
                self.config.latency_flex_mode = g.latency_flex_mode;
                self.config.force_reflex = g.force_reflex;
            }
        }
        self.config_initialized = true;
        cx.notify();
    }

    pub(super) fn set_busy(&mut self, busy: Option<Busy>, cx: &mut Context<Self>) {
        self.busy = busy;
        let disabled = busy.is_some();
        self.key_capture
            .update(cx, |k, cx| k.set_disabled(disabled, cx));
    }

    /// Ask the user in a prominent centered AlertDialog whether to overwrite an
    /// unmanaged DLL already occupying the target proxy slot.
    pub(super) fn confirm_overwrite_proxy(
        &mut self,
        file: String,
        kind: ExistingDllKind,
        update_version: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.title(cx);
        let desc_key = match kind {
            ExistingDllKind::Optiscaler => "settings.optiscaler.overwrite.description_optiscaler",
            ExistingDllKind::Reshade => "settings.optiscaler.overwrite.description_reshade",
            ExistingDllKind::Unknown => "settings.optiscaler.overwrite.description_unknown",
        };
        let description = t_args(desc_key, &[("file", &file), ("title", &title)]);
        let dialog_title = t_args("settings.optiscaler.overwrite.title", &[("file", &file)]);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let this = this.clone();
            let warning = irori_ui::style::legible(
                cx.theme().warning,
                &[cx.theme().background],
                irori_ui::style::ICON_CONTRAST,
                cx,
            );
            alert
                .icon(Icon::new(IconName::TriangleAlert).text_color(warning))
                .title(dialog_title.clone())
                .description(description.clone())
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.overwrite.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let this = this.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.run_change(update_version, true, window, cx)
                            });
                        });
                    });
                    true
                })
        });
    }

    pub(super) fn run_change(
        &mut self,
        update_version: bool,
        overwrite_proxy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Installing), cx);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, mut rx) = progress_channel();
        let b = backend(cx);
        let id = self.id.clone();
        let chosen_for_inspect = self.chosen_exe.clone();
        let params = OptiscalerInstallParams {
            config: self.config.clone(),
            chosen_exe: self.chosen_exe.clone(),
            overwrite_proxy,
        };
        let task = irori_ui::run(cx, async move {
            if update_version {
                b.install_optiscaler(&id, params, step, progress, cancel)
                    .await
            } else {
                b.configure_optiscaler(&id, params, step, progress, cancel)
                    .await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(report) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match report {
                        Report::Step(s) => {
                            this.step = Some(s);
                            this.percent = None;
                        }
                        Report::Percent(p) => this.percent = p,
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let title = self.title(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                this.cancel = None;
                this.step = None;
                match result {
                    Ok(_) => {
                        this.chosen_exe = None;
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.optiscaler.installed_notice",
                                &[("title", &title)],
                            )),
                            cx,
                        );
                    }
                    Err(e) if irori_runtime::is_cancelled(&e) => window.push_notification(
                        Notification::info(t("settings.optiscaler.cancelled")),
                        cx,
                    ),
                    Err(e)
                        if !overwrite_proxy
                            && matches!(
                                ReshadeError::of(&e),
                                Some(ReshadeError::DllTaken { .. })
                            ) =>
                    {
                        let file = match ReshadeError::of(&e) {
                            Some(ReshadeError::DllTaken { name }) => name.clone(),
                            _ => this.config.proxy_dll.file_name().to_string(),
                        };
                        let b = backend(cx);
                        let id = this.id.clone();
                        let chosen = chosen_for_inspect.clone();
                        let file_for_inspect = file.clone();
                        let inspect = irori_ui::run(cx, async move {
                            Ok(
                                b.inspect_optiscaler_conflict(&id, &file_for_inspect, chosen)
                                    .await,
                            )
                        });
                        cx.spawn_in(window, async move |this, cx| {
                            let kind = inspect.await.unwrap_or(ExistingDllKind::Unknown);
                            let _ = this.update_in(cx, |this, window, cx| {
                                this.confirm_overwrite_proxy(
                                    file,
                                    kind,
                                    update_version,
                                    window,
                                    cx,
                                );
                            });
                        })
                        .detach();
                        return;
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e))
                            .title(t("settings.optiscaler.install_failed")),
                        cx,
                    ),
                }
                if update_version {
                    this.reload(window, cx);
                } else {
                    this.reload_local(window, cx);
                }
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn set_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Toggling), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.set_optiscaler_enabled(&id, enabled).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    );
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t_args(
                    "settings.optiscaler.remove.title",
                    &[("title", &title)],
                ))
                .description(t("settings.optiscaler.remove.description"))
                .show_cancel(true)
                .cancel_text(t("settings.common.cancel"))
                .ok_text(t("settings.optiscaler.remove.confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.remove(window, cx)).ok();
                    true
                })
        });
    }

    pub(super) fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(Busy::Removing), cx);
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.remove_optiscaler(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                match result {
                    Ok(report) => {
                        this.chosen_exe = None;
                        let removed =
                            t_args("settings.optiscaler.removed_notice", &[("title", &title)]);
                        window.push_notification(removed_notification(removed, &report), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                        cx,
                    ),
                }
                this.reload_local(window, cx);
                cx.emit(GraphicsModsChanged);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn apply_shortcut_to_all_games(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_opt = self.config.shortcut_key.clone();
        let next_str = next_opt.clone().unwrap_or_default();
        let b = backend(cx);
        b.settings
            .update_app(|app| app.game.optiscaler.shortcut_key = next_str);
        self.global_shortcut = next_opt.clone();
        self.key_capture
            .update(cx, |k, cx| k.set_inherited(next_opt.clone(), cx));
        let key_name = vk_display_name(next_opt.as_deref().unwrap_or(""));
        let task = irori_ui::run(cx, async move {
            b.sync_global_optiscaler_shortcut(next_opt).await
        });
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(_) => window.push_notification(
                    Notification::success(t_args(
                        "settings.optiscaler.shortcut.applied_all",
                        &[("key", key_name.as_ref())],
                    )),
                    cx,
                ),
                Err(e) => window.push_notification(
                    Notification::error(error_text(&e)).title(t("settings.optiscaler.failed")),
                    cx,
                ),
            });
        })
        .detach();
        cx.notify();
    }
}
