//! Asynchronous tool, shader pack, and OptiScaler install/remove actions for Performance Studio.

use gpui_kit::{Context, SharedString};
use irori_core::process::CancellationToken;
use irori_services::frame_gen::FrameGenInstallKind;
use irori_services::vkbasalt::ShaderPackId;
use irori_ui::i18n::t_args;

use crate::view::BigPictureView;

impl BigPictureView {
    pub(crate) fn install_perf_rtss(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        st.busy_label = Some(t_args("bigpicture.perf.installing", &[("name", "RTSS")]));
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let task = b.clone().spawn(async move {
            let res = b
                .install_or_update_rtss(
                    CancellationToken::new(),
                    irori_core::install::ignore_progress(),
                )
                .await;
            let status = b.rtss_status();
            (res, status)
        });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok((res, status)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.busy_label = None;
                    st.rtss_status = status;
                    let msg = match res {
                        Ok(ver) => (
                            t_args(
                                "bigpicture.perf.installed_ok",
                                &[("name", "RTSS"), ("ver", ver.as_str())],
                            ),
                            false,
                        ),
                        Err(err) => (SharedString::from(format!("{err:#}")), true),
                    };
                    st.status_msg = Some(msg.clone());
                    st.pending_toast = Some(msg);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn install_perf_fg_tool(
        &mut self,
        kind: FrameGenInstallKind,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        let label = kind.label();
        st.busy_label = Some(t_args("bigpicture.perf.installing", &[("name", label)]));
        st.busy_fg = Some(kind);
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let task = b.clone().spawn(async move {
            let res = b.install_frame_gen_tool(kind).await;
            let fg_status = b.frame_gen_status().await;
            (res, fg_status)
        });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok((res, fg_status)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.busy_label = None;
                    st.busy_fg = None;
                    st.frame_gen_status = fg_status;
                    let msg = match res {
                        Ok(tag) => (
                            t_args(
                                "bigpicture.perf.installed_ok",
                                &[("name", label), ("ver", tag.as_str())],
                            ),
                            false,
                        ),
                        Err(err) => (SharedString::from(format!("{err:#}")), true),
                    };
                    st.status_msg = Some(msg.clone());
                    st.pending_toast = Some(msg);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn install_perf_shader_pack(&mut self, pack: ShaderPackId, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        let name = pack.spec().name;
        st.busy_label = Some(t_args("bigpicture.perf.installing", &[("name", name)]));
        st.busy_pack = Some(pack);
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let task = b.clone().spawn(async move {
            let res = b
                .install_vkbasalt_shader_pack(
                    pack,
                    std::sync::Arc::new(|_| {}),
                    CancellationToken::new(),
                )
                .await;
            let vk_status = b.vkbasalt_status().await;
            (res, vk_status)
        });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok((res, vk_status)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.busy_label = None;
                    st.busy_pack = None;
                    st.vkbasalt_status = vk_status;
                    let msg = match res {
                        Ok(count) => {
                            let c_str = count.to_string();
                            (
                                t_args(
                                    "bigpicture.perf.pack_installed",
                                    &[("name", name), ("count", c_str.as_str())],
                                ),
                                false,
                            )
                        }
                        Err(err) => (SharedString::from(format!("{err:#}")), true),
                    };
                    st.status_msg = Some(msg.clone());
                    st.pending_toast = Some(msg);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn uninstall_perf_shader_pack(
        &mut self,
        pack: ShaderPackId,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        let name = pack.spec().name;
        st.busy_label = Some(t_args("bigpicture.perf.uninstalling", &[("name", name)]));
        st.busy_pack = Some(pack);
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let task = b.clone().spawn(async move {
            let res = b.uninstall_vkbasalt_shader_pack(pack).await;
            let vk_status = b.vkbasalt_status().await;
            (res, vk_status)
        });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok((res, vk_status)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.busy_label = None;
                    st.busy_pack = None;
                    st.vkbasalt_status = vk_status;
                    let msg = match res {
                        Ok(count) => {
                            let c_str = count.to_string();
                            (
                                t_args(
                                    "bigpicture.perf.pack_uninstalled",
                                    &[("name", name), ("count", c_str.as_str())],
                                ),
                                false,
                            )
                        }
                        Err(err) => (SharedString::from(format!("{err:#}")), true),
                    };
                    st.status_msg = Some(msg.clone());
                    st.pending_toast = Some(msg);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn install_perf_optiscaler(
        &mut self,
        overwrite_proxy: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() || st.opti_busy {
            return;
        }
        let Some(id) = st.scope.game_id().cloned() else {
            return;
        };
        st.opti_busy = true;
        st.busy_label = Some(t_args(
            "bigpicture.perf.installing",
            &[("name", "OptiScaler")],
        ));
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let opti_defaults = st
            .game_settings
            .as_ref()
            .map(|g| (g.optiscaler.clone(), g.fsr4_upgrade))
            .unwrap_or_else(|| {
                let gs = b.settings.game(&id);
                (gs.optiscaler, gs.fsr4_upgrade)
            });
        let params = irori_services::OptiscalerInstallParams::from_defaults(
            &opti_defaults.0,
            overwrite_proxy,
        );
        let target_id = id.clone();
        let task = b.clone().spawn(async move {
            let res = b
                .install_optiscaler(
                    &target_id,
                    params,
                    std::sync::Arc::new(|_| {}),
                    std::sync::Arc::new(|_| {}),
                    CancellationToken::new(),
                )
                .await;
            match res {
                Ok(manifest) => {
                    let _ = b
                        .sync_installed_optiscaler_defaults(
                            &target_id,
                            &opti_defaults.0,
                            opti_defaults.1,
                        )
                        .await;
                    Ok(manifest)
                }
                Err(err) if !overwrite_proxy => {
                    if let Some(file) = irori_services::optiscaler_dll_taken_name(&err) {
                        let kind = b.inspect_optiscaler_conflict(&target_id, &file, None).await;
                        return Err((err, Some((file, kind))));
                    }
                    Err((err, None))
                }
                Err(err) => Err((err, None)),
            }
        });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let mut open_overwrite: Option<(String, irori_services::ExistingDllKind)> = None;
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&id)
                {
                    st.opti_busy = false;
                    st.busy_label = None;
                    match res {
                        Ok(manifest) => {
                            st.optiscaler_installed = Some(true);
                            st.optiscaler_enabled = Some(manifest.enabled);
                            st.optiscaler_version =
                                Some(SharedString::from(manifest.version.clone()));
                            st.optiscaler_unmanaged = None;
                            let msg = (
                                t_args(
                                    "bigpicture.perf.installed_ok",
                                    &[("name", "OptiScaler"), ("ver", manifest.version.as_str())],
                                ),
                                false,
                            );
                            st.status_msg = Some(msg.clone());
                            st.pending_toast = Some(msg);
                        }
                        Err((_, Some((file, kind)))) => {
                            st.optiscaler_unmanaged = Some(kind);
                            open_overwrite = Some((file, kind));
                        }
                        Err((err, None)) => {
                            let msg = (SharedString::from(format!("{err:#}")), true);
                            st.status_msg = Some(msg.clone());
                            st.pending_toast = Some(msg);
                        }
                    }
                    this.refresh_perf_game_probes(cx);
                }
                if let Some((file, kind)) = open_overwrite {
                    this.open_picker(
                        crate::view::picker::PickerKind::OptiscalerOverwrite { file, kind },
                        cx,
                    );
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn toggle_perf_optiscaler_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() || st.opti_busy {
            return;
        }
        let Some(id) = st.scope.game_id().cloned() else {
            return;
        };
        st.opti_busy = true;
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let task = b
            .clone()
            .spawn(async move { b.set_optiscaler_enabled(&target_id, enable).await });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&id)
                {
                    st.opti_busy = false;
                    match res {
                        Ok(()) => {
                            st.optiscaler_enabled = Some(enable);
                            let msg = (
                                irori_ui::i18n::t(if enable {
                                    "bigpicture.perf.opti_enabled_msg"
                                } else {
                                    "bigpicture.perf.opti_disabled_msg"
                                }),
                                false,
                            );
                            st.status_msg = Some(msg.clone());
                            st.pending_toast = Some(msg);
                        }
                        Err(err) => {
                            let msg = (SharedString::from(format!("{err:#}")), true);
                            st.status_msg = Some(msg.clone());
                            st.pending_toast = Some(msg);
                        }
                    }
                    this.refresh_perf_game_probes(cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn remove_perf_optiscaler(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() || st.opti_busy {
            return;
        }
        let Some(id) = st.scope.game_id().cloned() else {
            return;
        };
        st.opti_busy = true;
        st.busy_label = Some(t_args(
            "bigpicture.perf.uninstalling",
            &[("name", "OptiScaler")],
        ));
        st.status_msg = None;
        let b = irori_ui::backend(cx);
        let target_id = id.clone();
        let task = b
            .clone()
            .spawn(async move { b.remove_optiscaler(&target_id).await });
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok(res) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut()
                    && st.scope.game_id() == Some(&id)
                {
                    st.opti_busy = false;
                    st.busy_label = None;
                    let msg = match res {
                        Ok(report) => {
                            st.optiscaler_installed = Some(false);
                            st.optiscaler_enabled = Some(false);
                            let count = report.removed.to_string();
                            (
                                t_args(
                                    "bigpicture.perf.pack_uninstalled",
                                    &[("name", "OptiScaler"), ("count", count.as_str())],
                                ),
                                false,
                            )
                        }
                        Err(err) => (SharedString::from(format!("{err:#}")), true),
                    };
                    st.status_msg = Some(msg.clone());
                    st.pending_toast = Some(msg);
                    this.refresh_perf_game_probes(cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn perf_studio_restart_game(&mut self, cx: &mut Context<Self>) {
        let running = irori_ui::backend(cx).running_games();
        if let Some(id) = running.first().cloned() {
            self.enhancer_restart_needed = false;
            self.close_perf_studio(cx);
            self.restart_running_game(id, cx);
        }
    }
}
