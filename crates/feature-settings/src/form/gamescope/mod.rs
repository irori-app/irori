//! Unified tactile Gamescope Studio rendered inside `SettingsForm` for both
//! Global defaults (`Settings -> Game defaults -> Performance`) and Per-Game
//! settings (`Game Settings -> Display & Performance -> Gamescope`).

mod features;
mod scaling;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, Context, Div, ElementId, InteractiveElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash, icon_halo, surface_inset};
use serde_json::Value;

use crate::displays::{hdr_badge, mode_compact};
use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, group_panel, label_with_tooltip, muted, neutral_pill_tag,
    semantic_pill_tag,
};

use super::{FormTarget, SettingsForm};

const GAMESCOPE_PATHS: [&str; 19] = [
    "gamescope.iroriEnabled",
    "gamescope.enableUpscaling",
    "gamescope.upscaleMethod",
    "gamescope.windowType",
    "gamescope.gameWidth",
    "gamescope.gameHeight",
    "gamescope.upscaleWidth",
    "gamescope.upscaleHeight",
    "gamescope.enableLimiter",
    "gamescope.fpsLimiter",
    "gamescope.fpsLimiterNoFocus",
    "gamescope.enableForceGrabCursor",
    "gamescope.enableHdr",
    "gamescope.enableAdaptiveSync",
    "gamescope.sharpness",
    "gamescope.preferOutput",
    "gamescope.exposeWayland",
    "gamescope.steamIntegration",
    "gamescope.additionalOptions",
];

pub(super) fn aspect_tag(w: u32, h: u32) -> SharedString {
    if w == 0 || h == 0 {
        return t("settings.gamescope.auto_short");
    }
    let r = w as f32 / h as f32;
    if (r - 21.0 / 9.0).abs() < 0.14 {
        "21:9".into()
    } else if (r - 32.0 / 9.0).abs() < 0.22 {
        "32:9".into()
    } else if (r - 16.0 / 9.0).abs() < 0.08 {
        "16:9".into()
    } else if (r - 16.0 / 10.0).abs() < 0.08 {
        "16:10".into()
    } else if (r - 4.0 / 3.0).abs() < 0.08 {
        "4:3".into()
    } else {
        format!("{r:.1}:1").into()
    }
}

pub(super) fn parse_dim(s: &str) -> Option<u32> {
    let v = s.trim().parse::<u32>().ok()?;
    (v >= 320).then_some(v)
}

pub(super) fn window_mode_label(mode: &str) -> SharedString {
    match mode {
        "borderless" => t("settings.option.window_type.borderless"),
        "windowed" => t("settings.option.window_type.windowed"),
        _ => t("settings.option.window_type.fullscreen"),
    }
}

pub(super) fn upscale_short_label(method: &str) -> &'static str {
    match method {
        "nis" => "NIS",
        "integer" => "Integer",
        "stretch" => "Stretch",
        _ => "FSR",
    }
}

impl SettingsForm {
    pub(super) fn string_value(&self, path: &str) -> String {
        self.value(path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn gamescope_snapshot(&self) -> GamescopeSettings {
        let mut gs = GamescopeSettings {
            enabled: Some(self.bool_value("gamescope.iroriEnabled")),
            enable_upscaling: self.bool_value("gamescope.enableUpscaling"),
            enable_limiter: self.bool_value("enableDXVKFpsLimit")
                || !self.string_value("gamescope.fpsLimiterNoFocus").is_empty(),
            enable_force_grab_cursor: self.bool_value("gamescope.enableForceGrabCursor"),
            enable_hdr: self.bool_value("gamescope.enableHdr"),
            enable_adaptive_sync: self.bool_value("gamescope.enableAdaptiveSync"),
            sharpness: self.string_value("gamescope.sharpness"),
            prefer_output: self.string_value("gamescope.preferOutput"),
            expose_wayland: self.bool_value("gamescope.exposeWayland"),
            steam_integration: self.bool_value("gamescope.steamIntegration"),
            window_type: {
                let s = self.string_value("gamescope.windowType");
                if s.is_empty() { "fullscreen".into() } else { s }
            },
            game_width: self.string_value("gamescope.gameWidth"),
            game_height: self.string_value("gamescope.gameHeight"),
            upscale_width: self.string_value("gamescope.upscaleWidth"),
            upscale_height: self.string_value("gamescope.upscaleHeight"),
            upscale_method: {
                let s = self.string_value("gamescope.upscaleMethod");
                if s.is_empty() { "fsr".into() } else { s }
            },
            fps_limiter: String::new(),
            fps_limiter_no_focus: self.string_value("gamescope.fpsLimiterNoFocus"),
            additional_options: self.string_value("gamescope.additionalOptions"),
        };
        if self.bool_value("enableDXVKFpsLimit") {
            let limiter = self.string_value("iroriFpsLimiter");
            if limiter.is_empty() || limiter == "gamescope" {
                let cap = self.string_value("DXVKFpsCap");
                if !cap.trim().is_empty() {
                    gs.enable_limiter = true;
                    gs.fps_limiter = cap;
                }
            }
        }
        gs
    }

    fn target_display<'a>(&'a self, prefer_output: &str) -> Option<&'a Display> {
        let report = self.displays.as_deref()?;
        if !prefer_output.is_empty()
            && let Some(found) = report
                .displays
                .iter()
                .find(|d| d.connector.eq_ignore_ascii_case(prefer_output))
        {
            return Some(found);
        }
        report
            .displays
            .iter()
            .find(|d| d.primary && d.enabled)
            .or_else(|| report.displays.iter().find(|d| d.enabled))
            .or_else(|| report.displays.first())
    }

    fn reset_gamescope_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.target {
            FormTarget::Game(_) => {
                if let Some(spec) = crate::registry::find("gamescope.iroriEnabled")
                    && self.is_overridden(spec)
                {
                    self.reset_field("gamescope.iroriEnabled", window, cx);
                }
            }
            FormTarget::App | FormTarget::Defaults => {
                backend(cx).settings.update_app(|s| {
                    s.game.gamescope = GamescopeSettings::default();
                });
                for path in GAMESCOPE_PATHS {
                    self.errors.remove(path);
                }
                self.reload(window, cx);
            }
        }
    }

    /// Render the unified Gamescope Studio card (compact when off, full
    /// pipeline + responsive 2-column Bento when on).
    pub(super) fn render_gamescope_studio(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let gs = self.gamescope_snapshot();
        let enabled = gs.enabled.unwrap_or(false);
        let theme = cx.theme();
        let border = hairline_color(cx);
        let strong_border = hairline_strong(cx);

        let is_game = matches!(self.target, FormTarget::Game(_));
        let has_reset = if is_game {
            crate::registry::find("gamescope.iroriEnabled").is_some_and(|s| self.is_overridden(s))
        } else {
            GAMESCOPE_PATHS
                .iter()
                .any(|p| crate::registry::find(p).is_some_and(|s| self.is_changed_from_default(s)))
        };

        let active_display = self.target_display(&gs.prefer_output);
        let display_summary = active_display.map(|d| {
            let mut parts: Vec<String> = Vec::new();
            let label = d.label();
            if !label.is_empty() {
                parts.push(label);
            }
            if let Some(m) = d.current {
                parts.push(mode_compact(&m).to_string());
            }
            if let Some((hdr_lbl, _)) = hdr_badge(d) {
                parts.push(hdr_lbl.to_string());
            }
            parts.join(" · ")
        });

        let version_badge = match &self.gamescope_version {
            Some(Some(ver)) => {
                let short = ver.split_whitespace().last().unwrap_or(ver.as_str());
                Some(semantic_pill_tag(
                    format!("gamescope {short}"),
                    theme.success,
                    cx,
                ))
            }
            Some(None) => Some(semantic_pill_tag(
                t("settings.gamescope.not_installed"),
                theme.warning,
                cx,
            )),
            None => None,
        };

        let wine_wayland_conflict = enabled && self.bool_value("enableWineWayland");

        let reset_btn = has_reset.then(|| {
            Button::new("gs-reset-group")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_gamescope_group(window, cx);
                }))
        });

        let master_head = h_flex()
            .w_full()
            .px_4()
            .py_3p5()
            .gap_3()
            .items_center()
            .justify_between()
            .flex_wrap()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .child(icon_halo(
                        IconName::Monitor,
                        if enabled {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        },
                        rems(2.25),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(label_with_tooltip(
                                        t("settings.field.gamescope_enabled.label"),
                                        Some((
                                            "gamescope.iroriEnabled".into(),
                                            t("settings.field.gamescope_enabled.tip"),
                                        )),
                                        theme.muted_foreground,
                                    ))
                                    .children(version_badge)
                                    .children(reset_btn),
                            )
                            .when_some(display_summary, |col, summary| {
                                col.child(muted(summary, cx).text_xs().min_w_0().truncate())
                            })
                            .when(wine_wayland_conflict, |col| {
                                col.child(div().pt_0p5().child(semantic_pill_tag(
                                    t("settings.gamescope.wine_wayland_note"),
                                    theme.warning,
                                    cx,
                                )))
                            }),
                    ),
            )
            .child(
                Switch::new("gs-enabled-switch")
                    .checked(enabled)
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        this.write("gamescope.iroriEnabled", Value::Bool(*checked), window, cx);
                    })),
            );

        let warning = theme.warning;
        let mut master_card = group_panel(cx)
            .when(!is_game && has_reset, |d| {
                d.bg(warning.opacity(0.08))
                    .border_color(warning.opacity(0.55))
            })
            .child(master_head);
        if enabled {
            master_card = master_card.child(self.render_gamescope_pipeline(
                &gs,
                active_display,
                border,
                strong_border,
                cx,
            ));
        }

        let mut root = v_flex().w_full().min_w_0().max_w(rems(72.)).gap_4();
        root = root.child(master_card);

        if !enabled {
            return root;
        }

        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let two_col = viewport_rem >= 76.0;

        let left_col = self.render_gamescope_scaling_column(&gs, active_display, border, cx);
        let right_col = self.render_gamescope_features_column(&gs, active_display, border, cx);

        if two_col {
            root.child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(v_flex().flex_1().min_w_0().child(left_col))
                    .child(v_flex().flex_1().min_w_0().child(right_col)),
            )
        } else {
            root.child(left_col).child(right_col)
        }
    }

    fn render_gamescope_pipeline(
        &self,
        gs: &GamescopeSettings,
        active_display: Option<&Display>,
        border: gpui_kit::Hsla,
        strong_border: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let disp_w = active_display
            .and_then(|d| d.current)
            .map_or(0, |m| m.width);
        let disp_h = active_display
            .and_then(|d| d.current)
            .map_or(0, |m| m.height);
        let out_w = parse_dim(&gs.upscale_width).unwrap_or(disp_w);
        let out_h = parse_dim(&gs.upscale_height).unwrap_or(disp_h);
        let game_w = parse_dim(&gs.game_width).unwrap_or(out_w);
        let game_h = parse_dim(&gs.game_height).unwrap_or(out_h);

        let fmt_res = |w: u32, h: u32| -> String {
            if w > 0 && h > 0 {
                format!("{w} × {h}")
            } else {
                t("settings.gamescope.auto_short").to_string()
            }
        };

        let out_text = format!(
            "{} · {}",
            fmt_res(out_w, out_h),
            window_mode_label(&gs.window_type)
        );
        let wire_box = |ratio: SharedString, primary_tint: bool| {
            h_flex()
                .w(if primary_tint { rems(2.75) } else { rems(2.3) })
                .h(rems(1.45))
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(if primary_tint {
                    theme.primary.opacity(0.6)
                } else {
                    strong_border
                })
                .bg(if primary_tint {
                    theme.primary.opacity(0.14)
                } else {
                    theme.background.opacity(0.5)
                })
                .text_xs()
                .text_color(if primary_tint {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .child(ratio)
        };

        let stage_chain = if gs.enable_upscaling {
            let method = upscale_short_label(&gs.upscale_method);
            let sharp_val = gs.sharpness.trim().parse::<u8>().ok().map(|v| v.min(20));
            let upscale_pill = if matches!(gs.upscale_method.as_str(), "fsr" | "nis")
                && let Some(sv) = sharp_val
            {
                format!("{method} · {} {sv}", t("settings.gamescope.sharp_short"))
            } else {
                method.to_string()
            };
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    h_flex()
                        .px_2p5()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .rounded_md()
                        .bg(theme.background.opacity(0.55))
                        .border_1()
                        .border_color(border)
                        .child(wire_box(aspect_tag(game_w, game_h), false))
                        .child(
                            v_flex()
                                .child(muted(t("settings.gamescope.stage_game"), cx).text_xs())
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .child(fmt_res(game_w, game_h)),
                                ),
                        ),
                )
                .child(muted("→", cx).text_xs())
                .child(semantic_pill_tag(upscale_pill, theme.primary, cx))
                .child(muted("→", cx).text_xs())
                .child(
                    h_flex()
                        .px_2p5()
                        .py_1p5()
                        .gap_2()
                        .items_center()
                        .rounded_md()
                        .bg(theme.background.opacity(0.55))
                        .border_1()
                        .border_color(border)
                        .child(wire_box(aspect_tag(out_w, out_h), true))
                        .child(
                            v_flex()
                                .child(muted(t("settings.gamescope.stage_output"), cx).text_xs())
                                .child(div().text_xs().font_semibold().child(out_text)),
                        ),
                )
        } else {
            h_flex()
                .px_2p5()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded_md()
                .bg(theme.background.opacity(0.55))
                .border_1()
                .border_color(border)
                .child(wire_box(aspect_tag(out_w, out_h), true))
                .child(
                    v_flex()
                        .child(muted(t("settings.gamescope.stage_native"), cx).text_xs())
                        .child(div().text_xs().font_semibold().child(out_text)),
                )
        };

        let mut feature_pills = h_flex().flex_wrap().items_center().gap_1p5();
        if gs.enable_adaptive_sync {
            feature_pills = feature_pills.child(semantic_pill_tag("VRR", theme.success, cx));
        }
        if gs.enable_hdr {
            feature_pills = feature_pills.child(semantic_pill_tag("HDR", theme.warning, cx));
        }
        if gs.enable_force_grab_cursor {
            feature_pills =
                feature_pills.child(neutral_pill_tag(t("settings.gamescope.pill_cursor"), cx));
        }
        if !gs.prefer_output.is_empty() {
            feature_pills = feature_pills.child(neutral_pill_tag(gs.prefer_output.clone(), cx));
        }
        if !gs.fps_limiter_no_focus.is_empty() {
            feature_pills = feature_pills.child(neutral_pill_tag(
                t_args(
                    "settings.gamescope.pill_idle_fps",
                    &[("fps", gs.fps_limiter_no_focus.as_str())],
                ),
                cx,
            ));
        }

        let raw_args = irori_runtime::wrappers::gamescope_args(gs, false, true);
        let cmd_text = format!(
            "gamescope {}",
            irori_runtime::wrappers::shell_join(&raw_args)
        );
        let cmd_for_copy = cmd_text.clone();

        let cli_bar = h_flex()
            .w_full()
            .min_w_0()
            .pl_3()
            .pr_1p5()
            .py_1()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded_full()
            .bg(theme.background.opacity(0.65))
            .border_1()
            .border_color(border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(cmd_text),
            )
            .child(
                Button::new("gs-copy-cli")
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Copy)
                    .label(t("settings.common.copy"))
                    .tooltip(t("settings.gamescope.copy_cli_tip"))
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(cmd_for_copy.clone()));
                        window.push_notification(
                            Notification::success(t("settings.common.copied")),
                            cx,
                        );
                    }),
            );

        surface_inset(cx)
            .flex()
            .flex_col()
            .w_full()
            .border_t_1()
            .border_color(border)
            .px_4()
            .py_3()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(stage_chain)
                    .child(feature_pills),
            )
            .child(cli_bar)
    }

    pub(super) fn render_res_pair(
        &self,
        width_path: &'static str,
        height_path: &'static str,
        cx: &App,
    ) -> Div {
        let w_el = self.texts.get(width_path).map(|s| {
            capsule_input_shell(cx)
                .w(rems(5.25))
                .child(Input::new(s).appearance(false))
        });
        let h_el = self.texts.get(height_path).map(|s| {
            capsule_input_shell(cx)
                .w(rems(5.25))
                .child(Input::new(s).appearance(false))
        });
        h_flex()
            .items_center()
            .gap_1p5()
            .children(w_el)
            .child(muted("×", cx).text_xs())
            .children(h_el)
    }

    pub(super) fn gamescope_chip(
        &self,
        id: String,
        label: SharedString,
        active: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let theme = cx.theme();
        let primary = theme.primary;
        let border = hairline_strong(cx);
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let hover = hover_wash(cx);
        h_flex()
            .id(ElementId::Name(id.into()))
            .items_center()
            .justify_center()
            .px_2p5()
            .py_1()
            .rounded_full()
            .border_1()
            .text_xs()
            .whitespace_nowrap()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .when(active, |d| {
                d.bg(primary.opacity(0.18))
                    .border_color(primary)
                    .text_color(active_fg)
                    .font_semibold()
            })
            .when(!active, |d| {
                d.bg(theme.background.opacity(0.45))
                    .border_color(border)
                    .text_color(theme.muted_foreground)
                    .hover(move |s| s.bg(hover).text_color(theme.foreground))
            })
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
            .child(label)
    }
}
