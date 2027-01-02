//! Unified external Windows RTSS status card and hardware adapter conversion
//! for [`HudPanel`].
//!
//! Displays one consistent status card across Global and Per-Game scopes
//! covering all external RTSS states (`NotInstalled`, `InstalledNotRunning`,
//! `RunningStandard`, `RunningElevated`, `ElevationMismatchForGame`), with an
//! explicit user-triggered `Install RTSS` button strictly when not installed,
//! an explicit `Open RTSS` action when installed, and zero automatic
//! downloads, launches, or profile mutations.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, Window, div, rems,
};
use irori_core::cmd_spec::CancellationToken;
use irori_runtime::hud::hardware_linux::{DetectedGpu, LinuxHudEnv};
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_services_media_tuning::rtss::hardware_windows::WindowsHudEnv;
use irori_services_media_tuning::rtss::installer::RtssInstallStage;
use irori_services_media_tuning::rtss::{RtssState, RtssStatusSnapshot};
use irori_settings_schema::HudBackend;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::{CAPSULE_RADIUS, neutral_pill_tag, semantic_pill_tag};
use irori_ui::surface::hairline_color;

use super::{HudPanel, HudPanelScope};

pub(super) struct RtssInstallOp {
    pub(super) percent: u8,
    pub(super) stage: RtssInstallStage,
    pub(super) cancel: CancellationToken,
}

enum RtssInstallEvent {
    Stage(RtssInstallStage),
    Percent(u8),
    Finished(anyhow::Result<String>, RtssStatusSnapshot),
}

fn install_stage_label(stage: RtssInstallStage) -> SharedString {
    t(match stage {
        RtssInstallStage::CheckingRelease => "settings.hud.rtss.stage.checking",
        RtssInstallStage::Downloading => "settings.hud.rtss.stage.downloading",
        RtssInstallStage::Verifying => "settings.hud.rtss.stage.verifying",
        RtssInstallStage::Extracting => "settings.hud.rtss.stage.extracting",
        RtssInstallStage::StartingRtss => "settings.hud.rtss.stage.starting",
        RtssInstallStage::Idle | RtssInstallStage::InstallingRtss => "settings.hud.rtss.installing",
    })
}

/// Consolidated external RTSS UI state held inside [`HudPanel`].
pub(super) struct RtssPanelState {
    pub(super) status: RtssStatusSnapshot,
    pub(super) installing: Option<RtssInstallOp>,
}

impl RtssPanelState {
    pub(super) fn new(hud_backend: HudBackend, cx: &App) -> Self {
        let status = if hud_backend == HudBackend::Rtss {
            backend(cx).rtss_status()
        } else {
            RtssStatusSnapshot::default()
        };
        Self {
            status,
            installing: None,
        }
    }

    pub(super) fn has_active_work(&self) -> bool {
        self.installing.is_some()
    }
}

/// Convert [`WindowsHudEnv`] into [`LinuxHudEnv`] so [`HudPanel`] and
/// [`HudPreview`] reuse the same GPU picker, placeholders, and hardware palette.
pub(super) fn windows_env_to_hud_env(win: &WindowsHudEnv) -> LinuxHudEnv {
    let gpus = win
        .gpus
        .iter()
        .enumerate()
        .map(|(ix, g)| DetectedGpu {
            slot: format!("dxgi:{ix}"),
            vendor_id: g.vendor_id.clone(),
            device_id: g.device_id.clone(),
            subvendor_id: None,
            subdevice_id: None,
            vram_bytes: (g.dedicated_vram_mb > 0).then_some(g.dedicated_vram_mb * 1024 * 1024),
            display_name: g.name.clone(),
            short_label: g.short_label.clone(),
            is_dedicated: !g.is_software && g.dedicated_vram_mb >= 512,
        })
        .collect();
    LinuxHudEnv {
        has_vulkan_layer: true,
        mangohud_bin_path: None,
        mangohud_next_bin_path: None,
        vkcube_bin_path: None,
        cpu_label: win.cpu_label.clone(),
        cpu_vendor: win.cpu_vendor,
        gpus,
        has_battery: win.has_battery,
    }
}

/// Visual tone for the unified RTSS status card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RtssCardTone {
    Success,
    Warning,
    Neutral,
}

/// Presentation descriptor for the unified RTSS status card (pure, testable).
pub(super) struct RtssCardPresentation {
    pub(super) tone: RtssCardTone,
    pub(super) icon: IconName,
    pub(super) title: SharedString,
    pub(super) desc: SharedString,
    pub(super) badge: SharedString,
    pub(super) show_install_rtss: bool,
    pub(super) show_open_rtss: bool,
    pub(super) open_is_primary: bool,
}

pub(super) fn describe_rtss_card(st: &RtssStatusSnapshot) -> RtssCardPresentation {
    let has_path = st.detected_path.is_some();
    match st.state {
        RtssState::NotInstalled => RtssCardPresentation {
            tone: RtssCardTone::Warning,
            icon: IconName::TriangleAlert,
            title: t("settings.hud.rtss.status.not_installed"),
            desc: t("settings.hud.rtss.desc.not_installed"),
            badge: t("settings.hud.rtss.not_installed"),
            show_install_rtss: true,
            show_open_rtss: false,
            open_is_primary: false,
        },
        RtssState::InstalledNotRunning => RtssCardPresentation {
            tone: RtssCardTone::Neutral,
            icon: IconName::Monitor,
            title: t("settings.hud.rtss.status.not_running"),
            desc: t("settings.hud.rtss.desc.not_running"),
            badge: t("settings.hud.rtss.badge.not_running"),
            show_install_rtss: false,
            show_open_rtss: has_path,
            open_is_primary: true,
        },
        RtssState::RunningStandard => RtssCardPresentation {
            tone: RtssCardTone::Success,
            icon: IconName::CircleCheck,
            title: t("settings.hud.rtss.status.running_standard"),
            desc: t("settings.hud.rtss.desc.running_standard"),
            badge: t("settings.hud.rtss.badge.standard"),
            show_install_rtss: false,
            show_open_rtss: has_path,
            open_is_primary: false,
        },
        RtssState::RunningElevated => {
            if st.osd_writable {
                RtssCardPresentation {
                    tone: RtssCardTone::Success,
                    icon: IconName::CircleCheck,
                    title: t("settings.hud.rtss.status.running_elevated"),
                    desc: t("settings.hud.rtss.desc.running_elevated_ready"),
                    badge: t("settings.hud.rtss.badge.elevated"),
                    show_install_rtss: false,
                    show_open_rtss: has_path,
                    open_is_primary: false,
                }
            } else {
                RtssCardPresentation {
                    tone: RtssCardTone::Warning,
                    icon: IconName::ShieldAlert,
                    title: t("settings.hud.rtss.status.running_elevated"),
                    desc: t("settings.hud.rtss.desc.running_elevated_blocked"),
                    badge: t("settings.hud.rtss.badge.elevated"),
                    show_install_rtss: false,
                    show_open_rtss: has_path,
                    open_is_primary: false,
                }
            }
        }
        RtssState::ElevationMismatchForGame => RtssCardPresentation {
            tone: RtssCardTone::Warning,
            icon: IconName::ShieldAlert,
            title: t("settings.hud.rtss.status.elevation_mismatch"),
            desc: t("settings.hud.rtss.desc.elevation_mismatch"),
            badge: t("settings.hud.rtss.badge.elevation_mismatch"),
            show_install_rtss: false,
            show_open_rtss: has_path,
            open_is_primary: false,
        },
    }
}

impl HudPanel {
    pub(super) fn refresh_rtss_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backend != HudBackend::Rtss {
            return;
        }
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            tokio::task::spawn_blocking(move || b.rtss_status())
                .await
                .ok()
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(Some(status)) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.rtss.status = status;
                    cx.notify();
                })
            {
                tracing::debug!(%err, "rtss panel dropped before status refresh");
            }
        })
        .detach();
    }

    fn trigger_install_rtss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rtss.installing.is_some() || self.rtss.status.state != RtssState::NotInstalled {
            return;
        }
        let cancel = CancellationToken::new();
        self.rtss.installing = Some(RtssInstallOp {
            percent: 0,
            stage: RtssInstallStage::CheckingRelease,
            cancel: cancel.clone(),
        });
        cx.notify();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let b = backend(cx);
        let worker_tx = tx.clone();
        let _bg = irori_ui::state::run_infallible(cx, async move {
            let pct_tx = worker_tx.clone();
            let progress: irori_core::install::ProgressSink = Arc::new(move |p| {
                if let Some(pct) = p.percent {
                    drop(pct_tx.send(RtssInstallEvent::Percent(
                        pct.round().clamp(0.0, 100.0) as u8
                    )));
                }
            });
            let stage_tx = worker_tx.clone();
            let on_stage: Arc<dyn Fn(RtssInstallStage) + Send + Sync> = Arc::new(move |stage| {
                drop(stage_tx.send(RtssInstallEvent::Stage(stage)));
            });
            let res = b.install_external_rtss(cancel, progress, on_stage).await;
            let status = irori_core::task::spawn_blocking(move || b.rtss_status())
                .await
                .unwrap_or_default();
            drop(worker_tx.send(RtssInstallEvent::Finished(res, status)));
        });
        drop(tx);

        cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let done = matches!(ev, RtssInstallEvent::Finished(_, _));
                if let Err(err) = this.update_in(cx, |this, window, cx| {
                    match ev {
                        RtssInstallEvent::Stage(stage) => {
                            if let Some(op) = this.rtss.installing.as_mut() {
                                op.stage = stage;
                            }
                        }
                        RtssInstallEvent::Percent(pct) => {
                            if let Some(op) = this.rtss.installing.as_mut() {
                                op.percent = pct;
                            }
                        }
                        RtssInstallEvent::Finished(res, status) => {
                            this.rtss.installing = None;
                            this.rtss.status = status;
                            match res {
                                Ok(version) => {
                                    window.push_notification(
                                        Notification::success(t_args(
                                            "settings.hud.rtss.installed_toast",
                                            &[("version", &version)],
                                        )),
                                        cx,
                                    );
                                }
                                Err(err)
                                    if !err.chain().any(|e| {
                                        e.to_string().eq_ignore_ascii_case("cancelled")
                                    }) =>
                                {
                                    window.push_notification(
                                        Notification::warning(SharedString::from(format!(
                                            "{err:#}"
                                        ))),
                                        cx,
                                    );
                                }
                                Err(_) => {}
                            }
                        }
                    }
                    cx.notify();
                }) {
                    tracing::debug!(%err, "rtss panel dropped during install");
                    break;
                }
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    fn trigger_open_rtss_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            tokio::task::spawn_blocking(move || {
                let res = b.open_rtss_ui();
                let status = b.rtss_status();
                (res, status)
            })
            .await
            .map_err(|e| anyhow::anyhow!("RTSS open task failed: {e}"))
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match outcome {
                    Ok((Ok(()), status)) => {
                        this.rtss.status = status;
                    }
                    Ok((Err(err), status)) => {
                        this.rtss.status = status;
                        window.push_notification(
                            Notification::warning(SharedString::from(format!("{err:#}"))),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::warning(SharedString::from(format!("{err:#}"))),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(%err, "rtss panel dropped before open completed");
            }
        })
        .detach();
    }

    fn choose_external_rtss_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.hud.rtss.system_path_label")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let folder = dir.to_string_lossy().to_string();
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.save_external_rtss_folder(folder, window, cx);
            }) {
                tracing::debug!(%err, "rtss panel dropped before folder selection");
            }
        })
        .detach();
    }

    fn save_external_rtss_folder(
        &mut self,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            tokio::task::spawn_blocking(move || {
                let res = b.set_rtss_custom_system_path(folder);
                let status = b.rtss_status();
                (res, status)
            })
            .await
            .map_err(|e| anyhow::anyhow!("saving RTSS folder failed: {e}"))
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match outcome {
                    Ok((Ok(()), status)) => {
                        this.rtss.status = status;
                    }
                    Ok((Err(_), status)) => {
                        this.rtss.status = status;
                        window.push_notification(
                            Notification::warning(t("settings.hud.rtss.path_inside_irori_error")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::warning(SharedString::from(format!("{err:#}"))),
                            cx,
                        );
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(%err, "rtss panel dropped before folder save completed");
            }
        })
        .detach();
    }

    fn render_rtss_card_actions(
        &self,
        desc: &RtssCardPresentation,
        show_folder_controls: bool,
        has_custom_path: bool,
        muted_fg: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let install_controls = if let Some(op) = &self.rtss.installing {
            let label = if op.percent > 0 {
                SharedString::from(format!(
                    "{} ({}%)",
                    install_stage_label(op.stage),
                    op.percent
                ))
            } else {
                install_stage_label(op.stage)
            };
            let cancel = op.cancel.clone();
            Some(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Spinner::new().small())
                    .child(div().text_xs().text_color(muted_fg).child(label))
                    .child(
                        Button::new("hud-rtss-cancel")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.hud.rtss.cancel"))
                            .on_click(move |_, _, _| cancel.cancel()),
                    )
                    .into_any_element(),
            )
        } else if desc.show_install_rtss {
            Some(
                Button::new("hud-rtss-install")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Download)
                    .label(t("settings.hud.rtss.install"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_install_rtss(window, cx);
                    }))
                    .into_any_element(),
            )
        } else {
            None
        };

        let idle = self.rtss.installing.is_none();
        let open_btn = (idle && desc.show_open_rtss).then(|| {
            let btn = Button::new("hud-rtss-open-ui")
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ExternalLink)
                .label(t("settings.hud.rtss.open_ui"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.trigger_open_rtss_ui(window, cx);
                }));
            if desc.open_is_primary {
                btn.primary()
            } else {
                btn.outline()
            }
        });
        let recheck_btn = idle.then(|| {
            Button::new("hud-rtss-recheck")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RefreshCw)
                .label(t("settings.hud.rtss.recheck"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.refresh_rtss_status(window, cx);
                }))
        });
        let browse_btn = (idle && show_folder_controls).then(|| {
            Button::new("hud-rtss-browse-folder")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderOpen)
                .label(t("settings.hud.rtss.browse"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.choose_external_rtss_folder(window, cx);
                }))
        });
        let reset_path_btn = (idle && show_folder_controls && has_custom_path).then(|| {
            Button::new("hud-rtss-reset-folder")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.hud.rtss.system_path_auto"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.save_external_rtss_folder(String::new(), window, cx);
                }))
        });

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(install_controls)
            .children(open_btn)
            .children(recheck_btn)
            .children(browse_btn)
            .children(reset_path_btn)
            .into_any_element()
    }

    /// Unified external RTSS status card rendered inside `HudPanel` on Windows.
    pub(super) fn render_rtss_status_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::Rtss {
            return None;
        }
        let st = &self.rtss.status;
        let desc = describe_rtss_card(st);
        let (radius, bg, fg, muted_fg, success, warning, mono_font) = {
            let th = cx.theme();
            (
                th.radius,
                th.background,
                th.foreground,
                th.muted_foreground,
                th.success,
                th.warning,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let (card_bg, card_border, accent_fg, pill) = match desc.tone {
            RtssCardTone::Success => (
                success.opacity(0.07),
                success.opacity(0.32),
                irori_ui::style::legible(success, &[bg], irori_ui::style::TEXT_CONTRAST, cx),
                semantic_pill_tag(desc.badge.clone(), success, cx),
            ),
            RtssCardTone::Warning => (
                warning.opacity(0.08),
                warning.opacity(0.40),
                irori_ui::style::legible(warning, &[bg], irori_ui::style::TEXT_CONTRAST, cx),
                semantic_pill_tag(desc.badge.clone(), warning, cx),
            ),
            RtssCardTone::Neutral => (
                fg.opacity(0.04),
                border,
                fg,
                neutral_pill_tag(desc.badge.clone(), cx),
            ),
        };

        let show_folder_controls =
            matches!(self.scope, HudPanelScope::Global) || !st.installed || !st.running;
        let has_custom_path = !st.custom_path.trim().is_empty();
        let path_display = st
            .detected_path
            .as_ref()
            .map(|p| SharedString::from(p.display().to_string()))
            .or_else(|| has_custom_path.then(|| SharedString::from(st.custom_path.clone())));
        let actions = self.render_rtss_card_actions(
            &desc,
            show_folder_controls,
            has_custom_path,
            muted_fg,
            cx,
        );

        Some(
            div()
                .w_full()
                .pb_1()
                .child(
                    v_flex()
                        .id("hud-rtss-status-card")
                        .w_full()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .rounded(radius)
                        .bg(card_bg)
                        .border_1()
                        .border_color(card_border)
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w(rems(14.))
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    Icon::new(desc.icon)
                                                        .small()
                                                        .flex_shrink_0()
                                                        .text_color(accent_fg),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(accent_fg)
                                                        .child(desc.title),
                                                )
                                                .child(pill),
                                        )
                                        .child(
                                            div().text_xs().text_color(muted_fg).child(desc.desc),
                                        ),
                                )
                                .child(actions),
                        )
                        .when_some(path_display, |col, path_text| {
                            col.child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .pt_1()
                                    .border_t_1()
                                    .border_color(border)
                                    .child(
                                        Icon::new(IconName::FolderOpen)
                                            .xsmall()
                                            .flex_shrink_0()
                                            .text_color(muted_fg),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_family(mono_font)
                                            .text_color(muted_fg)
                                            .child(path_text),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(crate) fn set_rtss_status_for_test(
        &mut self,
        status: RtssStatusSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.rtss.status = status;
        cx.notify();
    }
}
