//! Tactile Engine selector tiles, contextual hardware/install blocker banner,
//! and cross-tab OptiFG conflict banner for [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{AfmfSettings, LsfgSettings};
use irori_runtime::frame_gen_install::FrameGenTool;
use irori_runtime::graphics::{LsfgBlocker, SmoothMotionBlocker};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, caption, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};

use crate::optiscaler::fg_output_display;
use crate::widgets::CAPSULE_RADIUS;

use super::logos::{afmf_logo, logo_img_sized, lsfg_logo, mako_logo, nvidia_logo};
use super::{FrameGenPanel, Method, OpenOptiscalerFgRequested};

impl Method {
    pub(super) fn display_name(self) -> SharedString {
        match self {
            Method::None => t("settings.framegen.method.none"),
            Method::LsfgVk => SharedString::new_static("LSFG-VK"),
            Method::Mako => SharedString::new_static("MAKO"),
            Method::Afmf => SharedString::new_static("AFMF"),
            Method::SmoothMotion => SharedString::new_static("Smooth Motion"),
        }
    }
}

impl FrameGenPanel {
    pub(super) fn method_ready(&self, method: Method) -> Option<bool> {
        let g = self.graphics()?;
        Some(match method {
            Method::None => true,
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
        let theme = cx.theme();
        let (success, warning, primary) = (theme.success, theme.warning, theme.primary);
        if method == Method::None {
            return (None, t("settings.framegen.engine.native"));
        }
        let installing_this = matches!(
            (method, self.installing),
            (Method::LsfgVk, Some(FrameGenTool::LsfgVk))
                | (Method::Mako, Some(FrameGenTool::Mako))
                | (Method::Afmf, Some(FrameGenTool::Afmf))
        );
        if installing_this {
            return (Some(primary), t("settings.reshade.step.writing"));
        }
        let Some(g) = self.graphics() else {
            return (None, SharedString::new_static(""));
        };
        match method {
            Method::None => (None, t("settings.framegen.engine.native")),
            Method::LsfgVk => match g.lsfg_blocker() {
                None => (Some(success), t("settings.framegen.engine.ready")),
                Some(LsfgBlocker::NotInstalled) => {
                    (Some(warning), t("settings.framegen.engine.not_installed"))
                }
                Some(LsfgBlocker::Outdated) => {
                    (Some(warning), t("settings.framegen.engine.outdated"))
                }
                Some(LsfgBlocker::NoLosslessScaling) => {
                    (Some(warning), t("settings.framegen.engine.needs_dll"))
                }
            },
            Method::Mako => {
                if g.mako.is_some() {
                    (Some(success), t("settings.framegen.engine.ready"))
                } else {
                    (Some(warning), t("settings.framegen.engine.not_installed"))
                }
            }
            Method::Afmf => {
                if g.afmf {
                    (Some(success), t("settings.framegen.engine.ready"))
                } else {
                    (Some(warning), t("settings.framegen.engine.not_installed"))
                }
            }
            Method::SmoothMotion => match g.smooth_motion_blocker() {
                None => (Some(success), t("settings.framegen.engine.ready")),
                Some(SmoothMotionBlocker::OldDriver) => {
                    (Some(warning), t("settings.framegen.engine.needs_driver"))
                }
                Some(SmoothMotionBlocker::NoNvidia | SmoothMotionBlocker::OldCard) => {
                    (Some(warning), t("settings.framegen.engine.needs_rtx40"))
                }
            },
        }
    }

    pub(super) fn render_engine_tiles(
        &self,
        current: Method,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_afmf = current == Method::Afmf || self.has_amd_gpu();
        let show_smooth = current == Method::SmoothMotion || self.has_nvidia_gpu();

        let mut methods = vec![Method::None, Method::LsfgVk, Method::Mako];
        if show_afmf {
            methods.push(Method::Afmf);
        }
        if show_smooth {
            methods.push(Method::SmoothMotion);
        }

        let tiles = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2p5()
            .items_stretch()
            .children(
                methods
                    .into_iter()
                    .map(|target| self.render_engine_tile(target, current == target, cx)),
            );

        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .px_1()
                    .child(caption(t("settings.framegen.engine.heading"), cx)),
            )
            .child(tiles)
            .into_any_element()
    }

    fn render_engine_tile(
        &self,
        target: Method,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (primary, primary_fg, fg, muted_fg, secondary) = (
            theme.primary,
            theme.primary_foreground,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
        );
        let border = hairline_color(cx);
        let strong_border = hairline_strong(cx);
        let hover = hover_wash(cx);

        let id = match target {
            Method::None => "fg-method-none",
            Method::LsfgVk => "fg-method-lsfg",
            Method::Mako => "fg-method-mako",
            Method::Afmf => "fg-method-afmf",
            Method::SmoothMotion => "fg-method-smooth",
        };
        let emblem: AnyElement = match target {
            Method::None => div()
                .size(rems(2.0))
                .rounded_lg()
                .flex()
                .items_center()
                .justify_center()
                .bg(secondary)
                .border_1()
                .border_color(strong_border)
                .text_color(muted_fg)
                .child(Icon::new(IconName::Power).small())
                .into_any_element(),
            Method::LsfgVk => logo_img_sized(lsfg_logo(), rems(2.0)).into_any_element(),
            Method::Mako => logo_img_sized(mako_logo(), rems(2.0)).into_any_element(),
            Method::Afmf => logo_img_sized(afmf_logo(), rems(2.0)).into_any_element(),
            Method::SmoothMotion => logo_img_sized(nvidia_logo(), rems(2.0)).into_any_element(),
        };
        let (dot_color, status_text) = self.engine_status_label(target, cx);

        v_flex()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex_1()
            .min_w(rems(8.75))
            .min_h(rems(6.0))
            .p_3()
            .gap_2p5()
            .rounded(theme.radius_lg)
            .border_1()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .bg(if active {
                primary.opacity(0.08)
            } else {
                secondary.opacity(0.45)
            })
            .border_color(if active {
                primary.opacity(0.55)
            } else {
                border
            })
            .when(!active, |d| {
                d.hover(move |s| s.bg(hover).border_color(strong_border))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.set_method(target, cx)))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(emblem)
                    .when(active, |row| {
                        row.child(
                            div()
                                .size(rems(1.25))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(primary)
                                .text_color(primary_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Check).xsmall()),
                        )
                    }),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(fg)
                            .truncate()
                            .child(target.display_name()),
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
                                    .text_color(muted_fg)
                                    .child(status_text),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_optifg_conflict_banner(
        &self,
        method: Method,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let fg_out = self.optiscaler_fg_conflict(method, cx)?;
        let output_name = fg_output_display(fg_out);
        let engine_name = method.display_name();
        let theme = cx.theme();
        let warning = theme.warning;
        let warn_fg = legible(
            warning,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let message = t_args(
            "settings.framegen.optifg_conflict",
            &[("output", output_name.as_ref())],
        );
        let turn_off_label = t_args(
            "settings.framegen.turn_off_engine",
            &[("engine", engine_name.as_ref())],
        );

        Some(
            h_flex()
                .id("fg-optifg-conflict")
                .debug_selector(|| "fg-optifg-conflict".into())
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .rounded(theme.radius_lg)
                .bg(warning.opacity(0.10))
                .border_1()
                .border_color(warning.opacity(0.42))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .flex_shrink_0()
                                .text_color(warn_fg),
                        )
                        .child(div().min_w_0().text_sm().font_medium().child(message)),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("fg-conflict-turn-off")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(turn_off_label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_method(Method::None, cx);
                                })),
                        )
                        .child(
                            Button::new("fg-conflict-open-optiscaler")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ArrowRight)
                                .label(t("settings.framegen.open_optiscaler"))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(OpenOptiscalerFgRequested);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_blocker_banner(
        &self,
        method: Method,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let g = self.graphics()?;
        let (warning, bg, secondary, muted_fg, radius_lg) = {
            let theme = cx.theme();
            (
                theme.warning,
                theme.background,
                theme.secondary,
                theme.muted_foreground,
                theme.radius_lg,
            )
        };
        let warn_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);
        let busy = self.installing.is_some();

        let (text, detail, action): (SharedString, Option<SharedString>, Option<AnyElement>) =
            match method {
                Method::None => return None,
                Method::LsfgVk => match g.lsfg_blocker() {
                    None => return None,
                    Some(LsfgBlocker::NotInstalled) => (
                        t("settings.framegen.status.lsfg_missing"),
                        None,
                        self.install_button(
                            "fg-install-lsfg",
                            FrameGenTool::LsfgVk,
                            t("settings.framegen.install_lsfg"),
                            busy,
                            cx,
                        ),
                    ),
                    Some(LsfgBlocker::Outdated) => (
                        t("settings.framegen.status.lsfg_outdated"),
                        None,
                        self.install_button(
                            "fg-install-lsfg",
                            FrameGenTool::LsfgVk,
                            t("settings.framegen.update_lsfg"),
                            busy,
                            cx,
                        ),
                    ),
                    Some(LsfgBlocker::NoLosslessScaling) => (
                        t("settings.framegen.status.lsfg_needs_dll"),
                        Some(t("settings.needs.lossless_scaling")),
                        None,
                    ),
                },
                Method::Mako => {
                    if g.mako.is_some() {
                        return None;
                    }
                    (
                        t("settings.framegen.status.mako_missing"),
                        None,
                        self.install_button(
                            "fg-install-mako",
                            FrameGenTool::Mako,
                            t("settings.framegen.install_mako"),
                            busy,
                            cx,
                        ),
                    )
                }
                Method::Afmf => {
                    if g.afmf {
                        return None;
                    }
                    (
                        t("settings.framegen.status.afmf_missing"),
                        None,
                        self.install_button(
                            "fg-install-afmf",
                            FrameGenTool::Afmf,
                            t("settings.framegen.install_afmf"),
                            busy,
                            cx,
                        ),
                    )
                }
                Method::SmoothMotion => match g.smooth_motion_blocker() {
                    None => return None,
                    Some(SmoothMotionBlocker::OldDriver) => {
                        (t("settings.framegen.status.smooth_old_driver"), None, None)
                    }
                    Some(SmoothMotionBlocker::NoNvidia | SmoothMotionBlocker::OldCard) => {
                        (t("settings.framegen.status.smooth_missing"), None, None)
                    }
                },
            };

        Some(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .rounded(radius_lg)
                .bg(warning.opacity(0.10))
                .border_1()
                .border_color(warning.opacity(0.42))
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .items_center()
                        .gap_2p5()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .flex_shrink_0()
                                .text_color(warn_fg),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(div().text_sm().font_medium().child(text))
                                .when_some(detail, |col, sub| {
                                    col.child(div().text_xs().text_color(muted_fg).child(sub))
                                }),
                        ),
                )
                .children(action)
                .into_any_element(),
        )
    }

    pub(super) fn method_is_modified(
        method: Method,
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_graphics_queue: bool,
    ) -> bool {
        match method {
            Method::None => false,
            Method::LsfgVk => {
                let d = LsfgSettings::default();
                lsfg.multiplier != d.multiplier
                    || lsfg.flow_scale != d.flow_scale
                    || lsfg.performance_mode != d.performance_mode
                    || lsfg.fp16_acceleration != d.fp16_acceleration
                    || lsfg.override_present_mode != d.override_present_mode
                    || lsfg.preserve_swapchain_image_count != d.preserve_swapchain_image_count
            }
            Method::Mako => {
                let baseline = LsfgSettings {
                    enabled: lsfg.enabled,
                    layer: lsfg.layer.clone(),
                    ..Default::default()
                };
                *lsfg != baseline
            }
            Method::Afmf => {
                let baseline = AfmfSettings {
                    enabled: afmf.enabled,
                    ..Default::default()
                };
                *afmf != baseline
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
            Method::None => None,
            Method::LsfgVk => {
                let base = format!(
                    "{}× · {}%",
                    lsfg.multiplier.clamp(2, 20),
                    lsfg.flow_scale.clamp(25, 100)
                );
                if lsfg.performance_mode {
                    Some(
                        format!("{base} · {}", t("settings.framegen.afmf.mode_performance")).into(),
                    )
                } else {
                    Some(base.into())
                }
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
            Method::SmoothMotion => {
                if smooth_graphics_queue {
                    Some(
                        format!(
                            "2× · {}",
                            t("settings.framegen.smooth_motion.graphics_queue_short")
                        )
                        .into(),
                    )
                } else {
                    Some(SharedString::new_static("2×"))
                }
            }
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
            Button::new(id)
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Download)
                .loading(self.installing == Some(tool))
                .disabled(busy)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.install_tool(tool, window, cx);
                }))
                .into_any_element()
        })
    }
}
