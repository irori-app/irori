//! Tactile Engine selector tiles, contextual hardware/install blocker banner,
//! and cross-tab OptiFG conflict banner for [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Rems,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_runtime::graphics::{LsfgBlocker, SmoothMotionBlocker};
use irori_services_media_tuning::frame_gen_install::FrameGenTool;
use irori_settings_schema::{AfmfSettings, LsfgSettings};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, PillTone, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui_dialogs::perf::perf_domain::visible_frame_gen_methods;

use super::logos::{afmf_logo, logo_img_sized, lsfg_logo, mako_logo, nvidia_logo};
use super::{FrameGenPanel, Method, OpenOptiscalerFgRequested};

pub(super) fn method_display_name(method: Method) -> SharedString {
    method
        .brand_name()
        .map(SharedString::new_static)
        .unwrap_or_else(|| t("settings.framegen.method.none"))
}

pub(super) fn method_logo(method: Method, size: Rems) -> Option<AnyElement> {
    let img = match method {
        Method::Off => return None,
        Method::LsfgVk => lsfg_logo(),
        Method::Mako => mako_logo(),
        Method::Afmf => afmf_logo(),
        Method::SmoothMotion => nvidia_logo(),
    };
    Some(logo_img_sized(img, size).into_any_element())
}

impl FrameGenPanel {
    pub(super) fn method_ready(&self, method: Method) -> Option<bool> {
        let g = self.graphics()?;
        Some(match method {
            Method::Off => true,
            Method::LsfgVk => g.lsfg_blocker().is_none(),
            Method::Mako => g.mako.is_some(),
            Method::Afmf => g.afmf,
            Method::SmoothMotion => g.smooth_motion_blocker().is_none(),
        })
    }

    /// True when the selected engine cannot run due to missing external
    /// software or GPU/driver requirements (as opposed to an in-app 1-click
    /// layer download).
    pub(super) fn is_hardware_blocked(&self, method: Method) -> bool {
        let Some(g) = self.graphics() else {
            return false;
        };
        match method {
            Method::LsfgVk => matches!(g.lsfg_blocker(), Some(LsfgBlocker::NoLosslessScaling)),
            Method::SmoothMotion => g.smooth_motion_blocker().is_some(),
            _ => false,
        }
    }

    fn engine_status_label(
        &self,
        method: Method,
        cx: &Context<Self>,
    ) -> (Option<gpui_kit::Hsla>, SharedString) {
        let c = UiColors::of(cx);
        if method == Method::Off {
            return (None, t("settings.framegen.engine.native"));
        }
        let installing_this = matches!(
            (method, self.installing),
            (Method::LsfgVk, Some(FrameGenTool::LsfgVk))
                | (Method::Mako, Some(FrameGenTool::Mako))
                | (Method::Afmf, Some(FrameGenTool::Afmf))
        );
        if installing_this {
            return (Some(c.primary), t("settings.reshade.step.writing"));
        }
        let Some(g) = self.graphics() else {
            return (None, SharedString::new_static(""));
        };
        match method {
            Method::Off => (None, t("settings.framegen.engine.native")),
            Method::LsfgVk => match g.lsfg_blocker() {
                None => (Some(c.success), t("settings.framegen.engine.ready")),
                Some(LsfgBlocker::NotInstalled) => {
                    (Some(c.warning), t("settings.framegen.engine.not_installed"))
                }
                Some(LsfgBlocker::Outdated) => {
                    (Some(c.warning), t("settings.framegen.engine.outdated"))
                }
                Some(LsfgBlocker::NoLosslessScaling) => {
                    (Some(c.warning), t("settings.framegen.engine.needs_dll"))
                }
            },
            Method::Mako if g.mako.is_some() => {
                (Some(c.success), t("settings.framegen.engine.ready"))
            }
            Method::Afmf if g.afmf => (Some(c.success), t("settings.framegen.engine.ready")),
            Method::Mako | Method::Afmf => {
                (Some(c.warning), t("settings.framegen.engine.not_installed"))
            }
            Method::SmoothMotion => match g.smooth_motion_blocker() {
                None => (Some(c.success), t("settings.framegen.engine.ready")),
                Some(SmoothMotionBlocker::OldDriver) => {
                    (Some(c.warning), t("settings.framegen.engine.needs_driver"))
                }
                Some(SmoothMotionBlocker::NoNvidia | SmoothMotionBlocker::OldCard) => {
                    (Some(c.warning), t("settings.framegen.engine.needs_rtx40"))
                }
            },
        }
    }

    pub(super) fn render_engine_tiles(
        &self,
        current: Method,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut methods =
            visible_frame_gen_methods(self.has_amd_gpu(), self.has_nvidia_gpu(), true, current);
        methods.sort_by_key(|method| match method {
            Method::Off => 0,
            Method::Mako => 1,
            Method::LsfgVk => 2,
            Method::Afmf => 3,
            Method::SmoothMotion => 4,
        });
        let unavailable = self.graphics().is_some() && !methods.contains(&Method::SmoothMotion);
        let mut choices = irori_ui::settings_widgets::group_panel(cx)
            .rounded_xl()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .pb_2()
                    .child(irori_ui::surface::icon_halo(
                        IconName::FastForward,
                        cx.theme().primary,
                        rems(2.),
                        cx,
                    ))
                    .child(
                        div()
                            .font_semibold()
                            .child(t("settings.framegen.engine.heading")),
                    ),
            );
        for target in methods {
            choices = choices.child(self.render_engine_tile(
                target,
                current == target && !(target == Method::Off && self.opti_generating(cx)),
                cx,
            ));
            if target == Method::Off && self.opti.as_ref().is_some_and(|o| o.read(cx).applies(cx)) {
                let selected = self.opti_generating(cx);
                let c = UiColors::of(cx);
                let hover = hover_wash(cx);
                let detail = self
                    .optiscaler_fg_display
                    .as_ref()
                    .and_then(|get| get(cx))
                    .unwrap_or_else(|| SharedString::new_static("OptiFG · Apex Neural Rendering"));
                choices = choices.child(
                    h_flex()
                        .id("fg-opti-method")
                        .w_full()
                        .gap_2p5()
                        .items_center()
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .rounded(cx.theme().radius_lg)
                        .p_3()
                        .bg(if selected {
                            c.primary.opacity(0.08)
                        } else {
                            c.secondary.opacity(0.45)
                        })
                        .border_1()
                        .border_color(if selected {
                            c.primary.opacity(0.55)
                        } else {
                            c.hairline
                        })
                        .hover(move |s| s.bg(hover))
                        .child(irori_ui::surface::icon_halo(
                            IconName::Sparkles,
                            c.info,
                            rems(2.),
                            cx,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_sm().font_semibold().child("OptiScaler FG"))
                                .child(div().text_xs().text_color(c.muted).child(detail)),
                        )
                        .child(
                            Icon::new(if selected {
                                IconName::Check
                            } else {
                                IconName::ChevronRight
                            })
                            .small(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.show_opti_editor(true, cx))),
                );
            }
        }
        if unavailable {
            choices = choices.child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2p5()
                    .p_3()
                    .rounded(cx.theme().radius_lg)
                    .bg(cx.theme().secondary.opacity(0.3))
                    .children(method_logo(Method::SmoothMotion, rems(2.)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(method_display_name(Method::SmoothMotion)),
                            )
                            .child(div().text_xs().child(t("settings.needs.nvidia"))),
                    ),
            );
        }
        choices.child(self.inheritance_row(cx)).into_any_element()
    }

    fn render_engine_tile(
        &self,
        target: Method,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let primary_fg = cx.theme().primary_foreground;
        let strong_border = hairline_strong(cx);
        let hover = hover_wash(cx);

        let id = match target {
            Method::Off => "fg-method-none",
            Method::LsfgVk => "fg-method-lsfg",
            Method::Mako => "fg-method-mako",
            Method::Afmf => "fg-method-afmf",
            Method::SmoothMotion => "fg-method-smooth",
        };
        let emblem = method_logo(target, rems(2.0)).unwrap_or_else(|| {
            div()
                .size(rems(2.0))
                .rounded_lg()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.secondary)
                .border_1()
                .border_color(strong_border)
                .text_color(c.muted)
                .child(Icon::new(IconName::Power).small())
                .into_any_element()
        });
        let (dot_color, status_text) = self.engine_status_label(target, cx);

        h_flex()
            .id(id)
            .debug_selector(move || id.to_string())
            .w_full()
            .min_w_0()
            .items_center()
            .p_3()
            .gap_2p5()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .bg(if active {
                c.primary.opacity(0.08)
            } else {
                c.secondary.opacity(0.45)
            })
            .border_color(if active {
                c.primary.opacity(0.55)
            } else {
                c.hairline
            })
            .when(!active, |d| {
                d.hover(move |s| s.bg(hover).border_color(strong_border))
            })
            .on_click(
                cx.listener(move |this, _, window, cx| this.request_method(target, window, cx)),
            )
            .child(emblem)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.fg)
                            .truncate()
                            .child(method_display_name(target)),
                    )
                    .child(
                        h_flex()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .when_some(dot_color, |row, color| {
                                row.child(
                                    div()
                                        .size(rems(0.4))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(color),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(status_text),
                            ),
                    ),
            )
            .child(if active {
                div()
                    .size(rems(1.25))
                    .rounded_full()
                    .bg(c.primary)
                    .text_color(primary_fg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Check).xsmall())
            } else {
                div()
                    .text_color(c.muted)
                    .child(Icon::new(IconName::ChevronRight).small())
            })
            .into_any_element()
    }

    pub(super) fn render_optifg_conflict_banner(
        &self,
        method: Method,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let output_name = self.optiscaler_fg_conflict(method, cx)?;
        let engine_name = method_display_name(method);
        let message = t_args(
            "settings.framegen.optifg_conflict",
            &[("output", output_name.as_ref())],
        );

        let mut turn_off = CapsuleBtn::ghost(
            "fg-conflict-turn-off",
            t_args(
                "settings.framegen.turn_off_engine",
                &[("engine", engine_name.as_ref())],
            ),
        );
        turn_off.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
            this.set_method(Method::Off, cx);
        })));

        let mut open_opti = CapsuleBtn::outline(
            "fg-conflict-open-optiscaler",
            t("settings.framegen.open_optiscaler"),
        );
        open_opti.icon = Some(IconName::ArrowRight);
        open_opti.on_click = Some(Box::new(cx.listener(|_, _, _, cx| {
            cx.emit(OpenOptiscalerFgRequested);
        })));

        let actions = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(turn_off)
            .child(open_opti)
            .into_any_element();

        Some(
            div()
                .w_full()
                .debug_selector(|| "fg-optifg-conflict".into())
                .child(status_banner(
                    "fg-optifg-conflict".into(),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    message,
                    Some(actions),
                    cx,
                ))
                .into_any_element(),
        )
    }

    pub(super) fn render_blocker_banner(
        &self,
        method: Method,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let g = self.graphics()?;
        let busy = self.installing.is_some();

        let (tone, icon, text, action): (PillTone, IconName, SharedString, Option<AnyElement>) =
            match method {
                Method::Off => return None,
                Method::LsfgVk => match g.lsfg_blocker() {
                    Some(LsfgBlocker::NotInstalled) => (
                        PillTone::Warning,
                        IconName::TriangleAlert,
                        t("settings.framegen.status.lsfg_missing"),
                        self.install_button(
                            "fg-install-lsfg",
                            FrameGenTool::LsfgVk,
                            t("settings.framegen.install_lsfg"),
                            busy,
                            cx,
                        ),
                    ),
                    Some(LsfgBlocker::Outdated) => (
                        PillTone::Warning,
                        IconName::TriangleAlert,
                        t("settings.framegen.status.lsfg_outdated"),
                        self.install_button(
                            "fg-install-lsfg",
                            FrameGenTool::LsfgVk,
                            t("settings.framegen.update_lsfg"),
                            busy,
                            cx,
                        ),
                    ),
                    Some(LsfgBlocker::NoLosslessScaling) => (
                        PillTone::Warning,
                        IconName::TriangleAlert,
                        format!(
                            "{} {}",
                            t("settings.framegen.status.lsfg_needs_dll"),
                            t("settings.needs.lossless_scaling")
                        )
                        .into(),
                        None,
                    ),
                    None => {
                        let ver = self.lsfg_update_available.as_deref()?;
                        (
                            PillTone::Primary,
                            IconName::Download,
                            t_args(
                                "settings.framegen.status.tool_update_available",
                                &[("name", "LSFG-VK"), ("version", ver)],
                            ),
                            self.install_button(
                                "fg-update-lsfg",
                                FrameGenTool::LsfgVk,
                                t("settings.framegen.update_lsfg"),
                                busy,
                                cx,
                            ),
                        )
                    }
                },
                Method::Mako if g.mako.is_some() => {
                    let ver = self.mako_update_available.as_deref()?;
                    (
                        PillTone::Primary,
                        IconName::Download,
                        t_args(
                            "settings.framegen.status.tool_update_available",
                            &[("name", "MAKO"), ("version", ver)],
                        ),
                        self.install_button(
                            "fg-update-mako",
                            FrameGenTool::Mako,
                            t_args("settings.framegen.update_tool", &[("name", "MAKO")]),
                            busy,
                            cx,
                        ),
                    )
                }
                Method::Mako => (
                    PillTone::Warning,
                    IconName::TriangleAlert,
                    t("settings.framegen.status.mako_missing"),
                    self.install_button(
                        "fg-install-mako",
                        FrameGenTool::Mako,
                        t("settings.framegen.install_mako"),
                        busy,
                        cx,
                    ),
                ),
                Method::Afmf if g.afmf => {
                    let ver = self.afmf_update_available.as_deref()?;
                    (
                        PillTone::Primary,
                        IconName::Download,
                        t_args(
                            "settings.framegen.status.tool_update_available",
                            &[("name", "AFMF"), ("version", ver)],
                        ),
                        self.install_button(
                            "fg-update-afmf",
                            FrameGenTool::Afmf,
                            t_args("settings.framegen.update_tool", &[("name", "AFMF")]),
                            busy,
                            cx,
                        ),
                    )
                }
                Method::Afmf => (
                    PillTone::Warning,
                    IconName::TriangleAlert,
                    t("settings.framegen.status.afmf_missing"),
                    self.install_button(
                        "fg-install-afmf",
                        FrameGenTool::Afmf,
                        t("settings.framegen.install_afmf"),
                        busy,
                        cx,
                    ),
                ),
                Method::SmoothMotion => match g.smooth_motion_blocker()? {
                    SmoothMotionBlocker::OldDriver => (
                        PillTone::Warning,
                        IconName::TriangleAlert,
                        t("settings.framegen.status.smooth_old_driver"),
                        None,
                    ),
                    SmoothMotionBlocker::NoNvidia | SmoothMotionBlocker::OldCard => (
                        PillTone::Warning,
                        IconName::TriangleAlert,
                        t("settings.framegen.status.smooth_missing"),
                        None,
                    ),
                },
            };

        Some(status_banner(
            "fg-blocker-banner".into(),
            icon,
            tone,
            text,
            action,
            cx,
        ))
    }

    pub(super) fn method_is_modified(
        method: Method,
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_graphics_queue: bool,
    ) -> bool {
        match method {
            Method::Off => false,
            Method::LsfgVk => {
                let d = LsfgSettings::default();
                lsfg.multiplier != d.multiplier
                    || lsfg.flow_scale != d.flow_scale
                    || lsfg.performance_mode != d.performance_mode
                    || lsfg.fp16_acceleration != d.fp16_acceleration
                    || lsfg.override_present_mode != d.override_present_mode
                    || lsfg.preserve_swapchain_image_count != d.preserve_swapchain_image_count
                    || !lsfg.normalized_lsfg_model().is_empty()
                    || !lsfg.normalized_color_space().is_empty()
                    || !lsfg.normalized_transfer_function().is_empty()
            }
            Method::Mako => {
                *lsfg
                    != LsfgSettings {
                        enabled: lsfg.enabled,
                        layer: lsfg.layer.clone(),
                        ..Default::default()
                    }
            }
            Method::Afmf => {
                *afmf
                    != AfmfSettings {
                        enabled: afmf.enabled,
                        ..Default::default()
                    }
            }
            Method::SmoothMotion => smooth_graphics_queue,
        }
    }

    pub(super) fn active_summary(
        method: Method,
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_graphics_queue: bool,
    ) -> Option<SharedString> {
        match method {
            Method::Off => None,
            Method::LsfgVk => {
                let mut parts = vec![
                    format!("{}×", lsfg.multiplier.clamp(2, 20)),
                    format!("{}%", lsfg.flow_scale.clamp(25, 100)),
                ];
                match lsfg.normalized_lsfg_model() {
                    irori_settings_schema::LSFG_MODEL_4_0 => parts.push("LSFG 4.0".into()),
                    irori_settings_schema::LSFG_MODEL_3_1 => parts.push("LSFG 3.1".into()),
                    _ => {}
                }
                if lsfg.is_hdr_color_space() {
                    parts.push("HDR".into());
                }
                if lsfg.performance_mode
                    && lsfg.normalized_lsfg_model() != irori_settings_schema::LSFG_MODEL_4_0
                {
                    parts.push(t("settings.framegen.afmf.mode_performance").to_string());
                }
                Some(parts.join(" · ").into())
            }
            Method::Mako => {
                let rate = if lsfg.adaptive_mode && lsfg.adaptive_target_refresh_rate {
                    format!(
                        "{} (≤{}×)",
                        t("settings.framegen.mako.display_hz_short"),
                        lsfg.adaptive_max_multiplier.clamp(2, 5)
                    )
                } else if lsfg.adaptive_mode {
                    format!(
                        "{} FPS (≤{}×)",
                        lsfg.target_fps,
                        lsfg.adaptive_max_multiplier.clamp(2, 5)
                    )
                } else {
                    format!("{}×", lsfg.multiplier.clamp(2, 5))
                };
                Some(format!("{rate} · {}%", lsfg.flow_scale.clamp(25, 100)).into())
            }
            Method::Afmf => {
                let mode = match afmf.performance_mode.trim().to_ascii_lowercase().as_str() {
                    "quality" => t("settings.framegen.afmf.mode_quality"),
                    "performance" => t("settings.framegen.afmf.mode_performance"),
                    _ => t("settings.framegen.afmf.auto"),
                };
                let floor = if afmf.min_fps == 0 {
                    t("settings.framegen.method.none").to_string()
                } else {
                    format!("≥{} FPS", afmf.min_fps)
                };
                Some(format!("2× · {mode} · {floor}").into())
            }
            Method::SmoothMotion => Some(if smooth_graphics_queue {
                format!(
                    "2× · {}",
                    t("settings.framegen.smooth_motion.graphics_queue_short")
                )
                .into()
            } else {
                SharedString::new_static("2×")
            }),
        }
    }

    fn install_button(
        &self,
        id: &'static str,
        tool: FrameGenTool,
        label: SharedString,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        cfg!(target_arch = "x86_64").then(|| {
            let mut btn = CapsuleBtn::primary(id, label);
            btn.icon = Some(IconName::Download);
            btn.loading = self.installing == Some(tool);
            btn.disabled = busy;
            btn.on_click = Some(Box::new(cx.listener(move |this, _, window, cx| {
                this.install_tool(tool, window, cx);
            })));
            btn.into_any_element()
        })
    }
}
