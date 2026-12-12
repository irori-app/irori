//! Hero card, method capsule selector, readiness/blocker footer, and live
//! profile summary for [`FrameGenPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{AfmfSettings, LsfgSettings};
use irori_runtime::frame_gen_install::FrameGenTool;
use irori_runtime::graphics::{LsfgBlocker, SmoothMotionBlocker};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};

use super::logos::{afmf_logo, logo_img, lsfg_logo, mako_logo, nvidia_logo};
use super::{FrameGenPanel, Method};
use crate::widgets::{CAPSULE_RADIUS, group_panel, neutral_pill_tag};

impl FrameGenPanel {
    fn method_ready(&self, method: Method) -> Option<bool> {
        let g = self.graphics()?;
        Some(match method {
            Method::None => true,
            Method::LsfgVk => g.lsfg_blocker().is_none(),
            Method::Mako => g.mako.is_some(),
            Method::Afmf => g.afmf,
            Method::SmoothMotion => g.smooth_motion_blocker().is_none(),
        })
    }

    pub(crate) fn render_method_selector(&self, entity: Entity<Self>, cx: &App) -> AnyElement {
        let method = self.current_method_app(cx);
        let show_afmf = method == Method::Afmf || self.has_amd_gpu();
        let show_smooth = method == Method::SmoothMotion || self.has_nvidia_gpu();
        let theme = cx.theme();
        let (primary, bg, muted_fg, success, warning) = (
            theme.primary,
            theme.background,
            theme.muted_foreground,
            theme.success,
            theme.warning,
        );
        let active_fg = legible(primary, &[bg, theme.secondary], TEXT_CONTRAST, cx);
        let border = hairline_strong(cx);
        let hover_bg = hover_wash(cx);

        let method_item =
            |id: &'static str, emblem: AnyElement, label: SharedString, target: Method| {
                let active = method == target;
                let ready_dot = (target != Method::None)
                    .then(|| self.method_ready(target))
                    .flatten()
                    .map(|ready| {
                        div()
                            .size(rems(0.4))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if ready { success } else { warning })
                    });
                let entity = entity.clone();
                h_flex()
                    .id(id)
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .items_center()
                    .gap_1p5()
                    .px_3()
                    .py_1()
                    .rounded(CAPSULE_RADIUS)
                    .border_1()
                    .text_xs()
                    .whitespace_nowrap()
                    .when(active, |d| {
                        d.font_semibold()
                            .bg(primary.opacity(0.14))
                            .border_color(primary.opacity(0.5))
                            .text_color(active_fg)
                    })
                    .when(!active, |d| {
                        d.font_medium()
                            .border_color(gpui_kit::transparent_black())
                            .text_color(muted_fg)
                            .hover(move |s| s.bg(hover_bg))
                    })
                    .child(emblem)
                    .child(label)
                    .children(ready_dot)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.set_method(target, cx));
                    })
            };

        let mut rail = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(CAPSULE_RADIUS)
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(method_item(
                "fg-method-none",
                Icon::new(IconName::Close).xsmall().into_any_element(),
                t("settings.framegen.method.none"),
                Method::None,
            ))
            .child(method_item(
                "fg-method-lsfg",
                logo_img(lsfg_logo()).into_any_element(),
                SharedString::new_static("LSFG-VK"),
                Method::LsfgVk,
            ))
            .child(method_item(
                "fg-method-mako",
                logo_img(mako_logo()).into_any_element(),
                SharedString::new_static("MAKO"),
                Method::Mako,
            ));
        if show_afmf {
            rail = rail.child(method_item(
                "fg-method-afmf",
                logo_img(afmf_logo()).into_any_element(),
                SharedString::new_static("AFMF"),
                Method::Afmf,
            ));
        }
        if show_smooth {
            rail = rail.child(method_item(
                "fg-method-smooth",
                logo_img(nvidia_logo()).into_any_element(),
                SharedString::new_static("Smooth Motion"),
                Method::SmoothMotion,
            ));
        }
        rail.into_any_element()
    }

    pub(super) fn render_hero_card(
        &self,
        method: Method,
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_queue: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary_pill = Self::active_summary(method, lsfg, afmf, smooth_queue)
            .map(|text| neutral_pill_tag(text, cx).into_any_element());
        let reset_btn = Self::method_is_modified(method, lsfg, afmf, smooth_queue).then(|| {
            Button::new("fg-reset-method")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .label(t("settings.framegen.reset"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reset_current_method(method, cx);
                }))
                .into_any_element()
        });

        group_panel(cx)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2p5()
                    .px_4()
                    .py_3()
                    .child(self.render_method_selector(cx.entity(), cx))
                    .when(summary_pill.is_some() || reset_btn.is_some(), |row| {
                        row.child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .children(summary_pill)
                                .children(reset_btn),
                        )
                    }),
            )
            .children(self.render_hero_footer(method, cx))
            .into_any_element()
    }

    fn method_is_modified(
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

    fn active_summary(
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
                Some(format!("{mode} · {floor}").into())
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

    fn render_hero_footer(&self, method: Method, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = self.graphics()?;
        let theme = cx.theme();
        let (muted_fg, success, warning, bg) = (
            theme.muted_foreground,
            theme.success,
            theme.warning,
            theme.background,
        );
        let border = hairline_color(cx);
        let warn_fg = legible(warning, &[bg, theme.secondary], TEXT_CONTRAST, cx);
        let busy = self.installing.is_some();

        let (dot_color, text_color, text, action): (
            gpui_kit::Hsla,
            gpui_kit::Hsla,
            SharedString,
            Option<AnyElement>,
        ) = match method {
            Method::None => {
                let mut ready: Vec<&str> = Vec::new();
                if g.lsfg_blocker().is_none() {
                    ready.push("LSFG-VK");
                }
                if g.mako.is_some() {
                    ready.push("MAKO");
                }
                if self.has_amd_gpu() && g.afmf {
                    ready.push("AFMF");
                }
                if self.has_nvidia_gpu() && g.smooth_motion_blocker().is_none() {
                    ready.push("Smooth Motion");
                }
                if ready.is_empty() {
                    (
                        warning,
                        muted_fg,
                        t("settings.framegen.status.none_ready"),
                        None,
                    )
                } else {
                    let joined = ready.join(", ");
                    (
                        success,
                        muted_fg,
                        t_args(
                            "settings.framegen.status.ready_summary",
                            &[("engines", joined.as_str())],
                        ),
                        None,
                    )
                }
            }
            Method::LsfgVk => match g.lsfg_blocker() {
                None => (
                    success,
                    muted_fg,
                    t("settings.framegen.status.lsfg_ready"),
                    None,
                ),
                Some(LsfgBlocker::NotInstalled) => (
                    warning,
                    warn_fg,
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
                    warning,
                    warn_fg,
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
                    warning,
                    warn_fg,
                    t("settings.framegen.status.lsfg_needs_dll"),
                    None,
                ),
            },
            Method::Mako => {
                if g.mako.is_some() {
                    (
                        success,
                        muted_fg,
                        t("settings.framegen.status.mako_ready"),
                        None,
                    )
                } else {
                    (
                        warning,
                        warn_fg,
                        t("settings.framegen.status.mako_missing"),
                        self.install_button(
                            "fg-install-mako",
                            FrameGenTool::Mako,
                            t("settings.framegen.install_mako"),
                            busy,
                            cx,
                        ),
                    )
                }
            }
            Method::Afmf => {
                if g.afmf {
                    (
                        success,
                        muted_fg,
                        t("settings.framegen.status.afmf_ready"),
                        None,
                    )
                } else {
                    (
                        warning,
                        warn_fg,
                        t("settings.framegen.status.afmf_missing"),
                        self.install_button(
                            "fg-install-afmf",
                            FrameGenTool::Afmf,
                            t("settings.framegen.install_afmf"),
                            busy,
                            cx,
                        ),
                    )
                }
            }
            Method::SmoothMotion => match g.smooth_motion_blocker() {
                None => (
                    success,
                    muted_fg,
                    t("settings.framegen.status.smooth_ready"),
                    None,
                ),
                Some(SmoothMotionBlocker::OldDriver) => (
                    warning,
                    warn_fg,
                    t("settings.framegen.status.smooth_old_driver"),
                    None,
                ),
                Some(SmoothMotionBlocker::NoNvidia | SmoothMotionBlocker::OldCard) => (
                    warning,
                    warn_fg,
                    t("settings.framegen.status.smooth_missing"),
                    None,
                ),
            },
        };

        Some(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2p5()
                .bg(bg.opacity(0.45))
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .items_center()
                        .gap_2()
                        .child(div().size_2().rounded_full().flex_shrink_0().bg(dot_color))
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .text_color(text_color)
                                .truncate()
                                .child(text),
                        ),
                )
                .children(action)
                .into_any_element(),
        )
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
                .xsmall()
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
