//! Windows RTSS actionable-only top banner, hardware adapter conversion,
//! and asynchronous install/update/remove operations for [`HudPanel`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, px, rems,
};
use irori_core::github_releases::CheckKind;
use irori_core::process::CancellationToken;
use irori_core::{HudBackend, RtssSettings, RtssSource};
use irori_runtime::hud::hardware_linux::{DetectedGpu, LinuxHudEnv};
use irori_services::rtss::RtssStatusSnapshot;
use irori_services::rtss::hardware_windows::WindowsHudEnv;
use irori_services::rtss::installer::RtssInstallStage;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::widgets::CAPSULE_RADIUS;

use super::HudPanel;

/// Async operation state for RTSS management inside [`HudPanel`].
#[derive(Clone, Default)]
pub(super) enum RtssOpState {
    #[default]
    Idle,
    Installing {
        percent: u8,
        stage: RtssInstallStage,
        cancel: CancellationToken,
    },
    CheckingUpdate,
    Removing,
    Failed(SharedString),
}

fn install_stage_label(stage: RtssInstallStage) -> SharedString {
    t(match stage {
        RtssInstallStage::CheckingRelease => "settings.hud.rtss.stage.checking",
        RtssInstallStage::Downloading => "settings.hud.rtss.stage.downloading",
        RtssInstallStage::Verifying => "settings.hud.rtss.stage.verifying",
        RtssInstallStage::Extracting => "settings.hud.rtss.stage.extracting",
        RtssInstallStage::InstallingRuntime => "settings.hud.rtss.stage.runtime",
        RtssInstallStage::InstallingDirectX => "settings.hud.rtss.stage.directx",
        RtssInstallStage::Configuring => "settings.hud.rtss.stage.configuring",
        RtssInstallStage::Idle | RtssInstallStage::InstallingRtss => "settings.hud.rtss.installing",
    })
}

/// Consolidated RTSS UI state held inside [`HudPanel`] (keeps `panel.rs` compact).
pub(super) struct RtssPanelState {
    pub(super) status: RtssStatusSnapshot,
    pub(super) refresh_rate_hz: Option<u32>,
    pub(super) has_nvidia_gpu: bool,
    pub(super) op: RtssOpState,
    pub(super) confirm_remove: bool,
}

impl RtssPanelState {
    pub(super) fn new(hud_backend: HudBackend, cx: &App) -> Self {
        let (status, refresh_rate_hz, has_nvidia_gpu) = if hud_backend == HudBackend::Rtss {
            let b = backend(cx);
            let env = b.windows_hud_env();
            let has_nv = env
                .gpus
                .iter()
                .any(|g| g.vendor == irori_core::HardwareVendor::Nvidia);
            (b.rtss_status(), env.refresh_rate_hz, has_nv)
        } else {
            (RtssStatusSnapshot::default(), None, false)
        };
        Self {
            status,
            refresh_rate_hz,
            has_nvidia_gpu,
            op: RtssOpState::Idle,
            confirm_remove: false,
        }
    }

    pub(super) fn has_active_work(&self) -> bool {
        matches!(
            self.op,
            RtssOpState::Installing { .. } | RtssOpState::CheckingUpdate | RtssOpState::Removing
        )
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
        vkcube_bin_path: None,
        cpu_label: win.cpu_label.clone(),
        cpu_vendor: win.cpu_vendor,
        gpus,
        has_battery: win.has_battery,
    }
}

impl HudPanel {
    pub(super) fn refresh_rtss_status(&mut self, cx: &mut Context<Self>) {
        if self.backend != HudBackend::Rtss {
            return;
        }
        self.rtss.status = backend(cx).rtss_status();
        cx.notify();
    }

    pub(super) fn edit_rtss(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut RtssSettings),
    ) {
        f(&mut self.global.rtss);
        self.rtss.confirm_remove = false;
        self.persist_current(cx);
        self.rtss.status = backend(cx).rtss_status();
        cx.notify();
    }

    pub(super) fn start_rtss_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.rtss.op,
            RtssOpState::Installing { .. } | RtssOpState::Removing
        ) {
            return;
        }
        let cancel = CancellationToken::new();
        let pct_atomic = Arc::new(AtomicU8::new(5));
        let pct_sink = pct_atomic.clone();
        let sink: irori_core::install::ProgressSink = Arc::new(move |p| {
            if let Some(val) = p.percent {
                pct_sink.store(val.clamp(0.0, 100.0).round() as u8, Ordering::Relaxed);
            }
        });

        self.rtss.op = RtssOpState::Installing {
            percent: 5,
            stage: RtssInstallStage::CheckingRelease,
            cancel: cancel.clone(),
        };
        self.rtss.confirm_remove = false;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.install_or_update_rtss(cancel, sink).await },
        );

        // Poll atomic percent + install stage smoothly while installation runs.
        let pct_poll = pct_atomic;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let pct = pct_poll.load(Ordering::Relaxed);
                let still_installing = this
                    .update(cx, |this, cx| {
                        let cur_stage = backend(cx).rtss_install_stage();
                        if let RtssOpState::Installing { percent, stage, .. } = &mut this.rtss.op {
                            let next_stage = if cur_stage == RtssInstallStage::Idle {
                                *stage
                            } else {
                                cur_stage
                            };
                            if *percent != pct || *stage != next_stage {
                                *percent = pct;
                                *stage = next_stage;
                                cx.notify();
                            }
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !still_installing {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.rtss.status = backend(cx).rtss_status();
                match res {
                    Ok(version) => {
                        this.rtss.op = RtssOpState::Idle;
                        this.global.rtss.source = RtssSource::Managed;
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.hud.rtss.installed_toast",
                                &[("version", version.as_str())],
                            )),
                            cx,
                        );
                    }
                    Err(err) => {
                        if err
                            .downcast_ref::<irori_runtime::download::Cancelled>()
                            .is_some()
                        {
                            this.rtss.op = RtssOpState::Idle;
                        } else {
                            this.rtss.op =
                                RtssOpState::Failed(SharedString::from(format!("{err:#}")));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_rtss_install(&mut self, cx: &mut Context<Self>) {
        if let RtssOpState::Installing { cancel, .. } = &self.rtss.op {
            cancel.cancel();
        }
        cx.notify();
    }

    pub(super) fn check_rtss_update_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rtss.has_active_work() {
            return;
        }
        self.rtss.op = RtssOpState::CheckingUpdate;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.check_rtss_update(CheckKind::Manual).await },
        );

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.rtss.status = backend(cx).rtss_status();
                match res {
                    Ok(Some(ver)) => {
                        this.rtss.op = RtssOpState::Idle;
                        window.push_notification(
                            Notification::info(t_args(
                                "settings.hud.rtss.update_desc",
                                &[("version", ver.as_str())],
                            )),
                            cx,
                        );
                    }
                    Ok(None) => {
                        this.rtss.op = RtssOpState::Idle;
                        window.push_notification(
                            Notification::success(t("settings.hud.rtss.up_to_date_toast")),
                            cx,
                        );
                    }
                    Err(err) => {
                        this.rtss.op = RtssOpState::Failed(SharedString::from(format!("{err:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove_managed_rtss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rtss.has_active_work() {
            return;
        }
        self.rtss.op = RtssOpState::Removing;
        self.rtss.confirm_remove = false;
        cx.notify();

        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.uninstall_managed_rtss().await });

        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.rtss.status = backend(cx).rtss_status();
                match res {
                    Ok(()) => {
                        this.rtss.op = RtssOpState::Idle;
                        window.push_notification(
                            Notification::success(t("settings.hud.rtss.removed_toast")),
                            cx,
                        );
                    }
                    Err(err) => {
                        this.rtss.op = RtssOpState::Failed(SharedString::from(format!("{err:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Actionable-only top RTSS banner. Returns `None` when RTSS is installed,
    /// accessible, and up to date.
    pub(super) fn render_rtss_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::Rtss {
            return None;
        }
        let st = &self.rtss.status;
        let (radius, bg, warning, primary, danger, muted_fg, mono_font) = {
            let th = cx.theme();
            (
                th.radius,
                th.background,
                th.warning,
                th.primary,
                th.danger,
                th.muted_foreground,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        if let RtssOpState::Installing { percent, stage, .. } = &self.rtss.op {
            let pct = *percent;
            let bar_w = f32::from(pct).clamp(4.0, 100.0) / 100.0;
            let stage_text = install_stage_label(*stage);
            let directx_hint = (*stage == RtssInstallStage::InstallingDirectX)
                .then(|| t("settings.hud.rtss.stage.directx_hint"));
            return Some(
                div()
                    .w_full()
                    .pb_1()
                    .child(
                        v_flex()
                            .id("hud-rtss-installing-banner")
                            .w_full()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .rounded(radius)
                            .bg(primary.opacity(0.08))
                            .border_1()
                            .border_color(primary.opacity(0.35))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(Spinner::new().xsmall())
                                            .child(div().text_sm().font_medium().child(stage_text))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family(mono_font)
                                                    .text_color(muted_fg)
                                                    .child(format!("{pct}%")),
                                            ),
                                    )
                                    .child(
                                        Button::new("hud-rtss-install-cancel")
                                            .outline()
                                            .xsmall()
                                            .rounded(CAPSULE_RADIUS)
                                            .label(t("settings.hud.rtss.cancel"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_rtss_install(cx);
                                            })),
                                    ),
                            )
                            .when_some(directx_hint, |col, hint| {
                                col.child(div().text_xs().text_color(muted_fg).child(hint))
                            })
                            .child(
                                div()
                                    .w_full()
                                    .h(px(4.0))
                                    .rounded_full()
                                    .bg(border)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui_kit::relative(bar_w))
                                            .rounded_full()
                                            .bg(primary),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let RtssOpState::Failed(err) = &self.rtss.op {
            return Some(
                div()
                    .w_full()
                    .pb_1()
                    .child(
                        h_flex()
                            .id("hud-rtss-error-banner")
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .rounded(radius)
                            .bg(danger.opacity(0.08))
                            .border_1()
                            .border_color(danger.opacity(0.4))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(14.))
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(IconName::TriangleAlert)
                                            .small()
                                            .text_color(danger),
                                    )
                                    .child(div().text_xs().child(err.clone())),
                            )
                            .child(
                                Button::new("hud-rtss-retry")
                                    .outline()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.hud.rtss.retry"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_rtss_install(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if st.elevation_blocked {
            let warning_fg =
                irori_ui::style::legible(warning, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
            return Some(
                div()
                    .w_full()
                    .pb_1()
                    .child(
                        h_flex()
                            .id("hud-rtss-uac-banner")
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .rounded(radius)
                            .bg(warning.opacity(0.08))
                            .border_1()
                            .border_color(warning.opacity(0.4))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(rems(14.))
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(warning_fg)
                                            .child(Icon::new(IconName::ShieldAlert).small())
                                            .child(t("settings.hud.rtss.uac_title")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("settings.hud.rtss.uac_desc")),
                                    ),
                            )
                            .child(
                                Button::new("hud-rtss-recheck-uac")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RefreshCw)
                                    .label(t("settings.hud.rtss.recheck"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_rtss_status(cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if !st.installed {
            let warning_fg =
                irori_ui::style::legible(warning, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
            let show_use_system =
                st.system_detected && self.global.rtss.source == RtssSource::Managed;
            return Some(
                div()
                    .w_full()
                    .pb_1()
                    .child(
                        h_flex()
                            .id("hud-rtss-missing-banner")
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .rounded(radius)
                            .bg(warning.opacity(0.08))
                            .border_1()
                            .border_color(warning.opacity(0.4))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(rems(14.))
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(warning_fg)
                                            .child(Icon::new(IconName::Download).small())
                                            .child(t("settings.hud.rtss.missing_title")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("settings.hud.rtss.missing_desc")),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .when(show_use_system, |row| {
                                        row.child(
                                            Button::new("hud-rtss-use-system")
                                                .outline()
                                                .small()
                                                .rounded(CAPSULE_RADIUS)
                                                .label(t("settings.hud.rtss.use_system"))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.edit_rtss(window, cx, |r| {
                                                        r.source = RtssSource::System;
                                                    });
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("hud-rtss-install")
                                            .primary()
                                            .small()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::Download)
                                            .disabled(self.rtss.has_active_work())
                                            .label(t("settings.hud.rtss.install"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.start_rtss_install(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if st.update_available && st.active_source == RtssSource::Managed {
            let desc = t_args(
                "settings.hud.rtss.update_desc",
                &[("version", st.latest_version.as_str())],
            );
            let accent_fg =
                irori_ui::style::legible(primary, &[bg], irori_ui::style::TEXT_CONTRAST, cx);
            return Some(
                div()
                    .w_full()
                    .pb_1()
                    .child(
                        h_flex()
                            .id("hud-rtss-update-banner")
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .rounded(radius)
                            .bg(primary.opacity(0.08))
                            .border_1()
                            .border_color(primary.opacity(0.35))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(rems(14.))
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(accent_fg)
                                            .child(Icon::new(IconName::Download).small())
                                            .child(t("settings.hud.rtss.update_title")),
                                    )
                                    .child(div().text_xs().text_color(muted_fg).child(desc)),
                            )
                            .child(
                                Button::new("hud-rtss-update-now")
                                    .primary()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Download)
                                    .disabled(self.rtss.has_active_work())
                                    .label(t("settings.hud.rtss.update"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.start_rtss_install(window, cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }

        None
    }
}
