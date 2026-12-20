//! Asynchronous tool, shader pack, and OptiScaler install/remove actions for Performance Studio.

use std::future::Future;
use std::sync::Arc;

use gpui_kit::{Context, SharedString};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services::frame_gen::FrameGenInstallKind;
use irori_services::vkbasalt::ShaderPackId;
use irori_ui::i18n::{t, t_args};

use super::super::PerfStudioState;
use crate::view::BigPictureView;

fn set_err_toast(st: &mut PerfStudioState, err: anyhow::Error) {
    st.set_toast(SharedString::from(format!("{err:#}")), true);
}

impl BigPictureView {
    pub(crate) fn install_perf_rtss(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        self.spawn_perf_install(
            t_args("bigpicture.perf.installing", &[("name", "RTSS")]),
            |_| {},
            async move {
                let res = b
                    .install_or_update_rtss(
                        CancellationToken::new(),
                        irori_core::install::ignore_progress(),
                    )
                    .await;
                let status = b.rtss_status();
                (res, status)
            },
            |_, st, (res, status), _| {
                st.rtss_status = status;
                match res {
                    Ok(ver) => st.set_toast(
                        t_args(
                            "bigpicture.perf.installed_ok",
                            &[("name", "RTSS"), ("ver", ver.as_str())],
                        ),
                        false,
                    ),
                    Err(err) => set_err_toast(st, err),
                }
            },
            cx,
        );
    }

    fn spawn_perf_install<T: Send + 'static>(
        &mut self,
        busy_label: SharedString,
        setup: impl FnOnce(&mut PerfStudioState),
        work: impl Future<Output = T> + Send + 'static,
        finish: impl FnOnce(&mut BigPictureView, &mut PerfStudioState, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.perf_studio.as_mut() else {
            return;
        };
        if st.busy_label.is_some() {
            return;
        }
        st.busy_label = Some(busy_label);
        st.status_msg = None;
        setup(st);
        let task = irori_ui::backend(cx).spawn(work);
        st._install_task = Some(cx.spawn(async move |this, cx| {
            let Ok(out) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(mut st) = this.perf_studio.take() {
                    st.busy_label = None;
                    finish(this, &mut st, out, cx);
                    this.perf_studio = Some(st);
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
        let label = kind.label();
        let b = irori_ui::backend(cx);
        self.spawn_perf_install(
            t_args("bigpicture.perf.installing", &[("name", label)]),
            |st| st.busy_fg = Some(kind),
            async move {
                let res = b.install_frame_gen_tool(kind).await;
                (res, b.frame_gen_status().await)
            },
            move |_, st, (res, fg_status), _| {
                st.busy_fg = None;
                st.frame_gen_status = fg_status;
                match res {
                    Ok(tag) => st.set_toast(
                        t_args(
                            "bigpicture.perf.installed_ok",
                            &[("name", label), ("ver", tag.as_str())],
                        ),
                        false,
                    ),
                    Err(err) => set_err_toast(st, err),
                }
            },
            cx,
        );
    }

    fn run_shader_pack_op(&mut self, pack: ShaderPackId, installing: bool, cx: &mut Context<Self>) {
        let name = pack.spec().name;
        let busy_key = if installing {
            "bigpicture.perf.installing"
        } else {
            "bigpicture.perf.uninstalling"
        };
        let done_key = if installing {
            "bigpicture.perf.pack_installed"
        } else {
            "bigpicture.perf.pack_uninstalled"
        };
        let b = irori_ui::backend(cx);
        self.spawn_perf_install(
            t_args(busy_key, &[("name", name)]),
            |st| st.busy_pack = Some(pack),
            async move {
                let res = if installing {
                    b.install_vkbasalt_shader_pack(pack, Arc::new(|_| {}), CancellationToken::new())
                        .await
                } else {
                    b.uninstall_vkbasalt_shader_pack(pack).await
                };
                (res, b.vkbasalt_status().await)
            },
            move |_, st, (res, vk_status), _| {
                st.busy_pack = None;
                st.vkbasalt_status = vk_status;
                match res {
                    Ok(count) => st.set_toast(
                        t_args(done_key, &[("name", name), ("count", &count.to_string())]),
                        false,
                    ),
                    Err(err) => set_err_toast(st, err),
                }
            },
            cx,
        );
    }

    pub(crate) fn install_perf_shader_pack(&mut self, pack: ShaderPackId, cx: &mut Context<Self>) {
        self.run_shader_pack_op(pack, true, cx);
    }

    pub(crate) fn uninstall_perf_shader_pack(
        &mut self,
        pack: ShaderPackId,
        cx: &mut Context<Self>,
    ) {
        self.run_shader_pack_op(pack, false, cx);
    }

    fn run_opti_op<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        &mut self,
        busy_label: Option<SharedString>,
        make_work: impl FnOnce(GameId, &PerfStudioState, &mut Context<Self>) -> F,
        apply: impl FnOnce(&mut BigPictureView, &mut PerfStudioState, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .perf_studio
            .as_ref()
            .filter(|st| st.busy_label.is_none() && !st.opti_busy)
            .and_then(|st| st.scope.game_id().cloned())
        else {
            return;
        };
        let clear_busy_label = busy_label.is_some();
        let Some(st) = self.perf_studio.as_ref() else {
            return;
        };
        let work = make_work(id.clone(), st, cx);
        let task = irori_ui::backend(cx).spawn(work);
        if let Some(st) = self.perf_studio.as_mut() {
            st.opti_busy = true;
            st.busy_label = busy_label;
            st.status_msg = None;
            st._install_task = Some(cx.spawn(async move |this, cx| {
                let Ok(out) = task.await else {
                    return;
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(mut st) = this.perf_studio.take() {
                        let same_game = st.scope.game_id() == Some(&id);
                        if same_game {
                            st.opti_busy = false;
                            if clear_busy_label {
                                st.busy_label = None;
                            }
                            apply(this, &mut st, out, cx);
                        }
                        this.perf_studio = Some(st);
                        if same_game {
                            this.refresh_perf_game_probes(cx);
                        }
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    pub(crate) fn install_perf_optiscaler(
        &mut self,
        overwrite_proxy: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_opti_op(
            Some(t_args(
                "bigpicture.perf.installing",
                &[("name", "OptiScaler")],
            )),
            |id, st, cx| {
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
                async move {
                    let res = b
                        .install_optiscaler(
                            &id,
                            params,
                            Arc::new(|_| {}),
                            Arc::new(|_| {}),
                            CancellationToken::new(),
                        )
                        .await;
                    match res {
                        Ok(manifest) => {
                            let _ = b
                                .sync_installed_optiscaler_defaults(
                                    &id,
                                    &opti_defaults.0,
                                    opti_defaults.1,
                                )
                                .await;
                            Ok(manifest)
                        }
                        Err(err) if !overwrite_proxy => {
                            if let Some(file) = irori_services::optiscaler_dll_taken_name(&err) {
                                let kind = b.inspect_optiscaler_conflict(&id, &file, None).await;
                                return Err((err, Some((file, kind))));
                            }
                            Err((err, None))
                        }
                        Err(err) => Err((err, None)),
                    }
                }
            },
            |this, st, res, cx| match res {
                Ok(manifest) => {
                    st.optiscaler_installed = Some(true);
                    st.optiscaler_enabled = Some(manifest.enabled);
                    st.optiscaler_version = Some(SharedString::from(manifest.version.clone()));
                    st.optiscaler_anr_fg = manifest
                        .optiscaler
                        .as_ref()
                        .is_some_and(|c| c.enable_anr_fg);
                    st.optiscaler_unmanaged = None;
                    st.set_toast(
                        t_args(
                            "bigpicture.perf.installed_ok",
                            &[("name", "OptiScaler"), ("ver", manifest.version.as_str())],
                        ),
                        false,
                    );
                }
                Err((_, Some((file, kind)))) => {
                    st.optiscaler_unmanaged = Some(kind);
                    this.open_picker(
                        crate::view::picker::PickerKind::OptiscalerOverwrite { file, kind },
                        cx,
                    );
                }
                Err((err, None)) => set_err_toast(st, err),
            },
            cx,
        );
    }

    pub(crate) fn toggle_perf_optiscaler_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        self.run_opti_op(
            None,
            |id, _, cx| {
                let b = irori_ui::backend(cx);
                async move { b.set_optiscaler_enabled(&id, enable).await }
            },
            move |_, st, res, _| match res {
                Ok(()) => {
                    st.optiscaler_enabled = Some(enable);
                    st.set_toast(
                        t(if enable {
                            "bigpicture.perf.opti_enabled_msg"
                        } else {
                            "bigpicture.perf.opti_disabled_msg"
                        }),
                        false,
                    );
                }
                Err(err) => set_err_toast(st, err),
            },
            cx,
        );
    }

    pub(crate) fn remove_perf_optiscaler(&mut self, cx: &mut Context<Self>) {
        self.run_opti_op(
            Some(t_args(
                "bigpicture.perf.uninstalling",
                &[("name", "OptiScaler")],
            )),
            |id, _, cx| {
                let b = irori_ui::backend(cx);
                async move { b.remove_optiscaler(&id).await }
            },
            |_, st, res, _| match res {
                Ok(report) => {
                    st.optiscaler_installed = Some(false);
                    st.optiscaler_enabled = Some(false);
                    st.optiscaler_anr_fg = false;
                    st.set_toast(
                        t_args(
                            "bigpicture.perf.pack_uninstalled",
                            &[
                                ("name", "OptiScaler"),
                                ("count", &report.removed.to_string()),
                            ],
                        ),
                        false,
                    );
                }
                Err(err) => set_err_toast(st, err),
            },
            cx,
        );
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
