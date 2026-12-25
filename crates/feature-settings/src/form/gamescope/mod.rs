//! Unified tactile Gamescope Studio rendered inside `SettingsForm` for both
//! Global defaults (`Settings -> Game defaults -> Performance`) and Per-Game
//! settings (`Game Settings -> Display & Performance -> Gamescope`).

mod features;
mod scaling;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Size, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, Context, Div, InteractiveElement as _, ParentElement as _, SharedString,
    Stateful, Styled as _, Window, div, rems,
};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::backend;
use irori_ui::components::{CapsuleBtnVariant, label_with_tooltip};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_strong, icon_halo, surface_inset};
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::displays::{hdr_badge, mode_compact};
use crate::widgets::{
    capsule_input_shell, group_panel, muted, neutral_pill_tag, semantic_pill_tag,
};

use super::render::{ChipSpec, capsule_btn, reset_icon_btn, selectable_chip, viewport_rem};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GamescopeStatus {
    Pending,
    Version(String),
    InstalledUnknownVersion,
    MissingInFlatpak,
    NotInstalled,
}

pub(super) fn gamescope_status(
    probed: Option<&Option<String>>,
    in_flatpak: bool,
) -> GamescopeStatus {
    match probed {
        None => GamescopeStatus::Pending,
        Some(Some(ver)) if ver.trim().is_empty() => GamescopeStatus::InstalledUnknownVersion,
        Some(Some(ver)) => GamescopeStatus::Version(ver.clone()),
        Some(None) if in_flatpak => GamescopeStatus::MissingInFlatpak,
        Some(None) => GamescopeStatus::NotInstalled,
    }
}

pub(super) fn aspect_tag(w: u32, h: u32) -> SharedString {
    if w == 0 || h == 0 {
        return t("settings.gamescope.auto_short");
    }
    let r = w as f32 / h as f32;
    for (target, tol, label) in [
        (21.0 / 9.0, 0.14, "21:9"),
        (32.0 / 9.0, 0.22, "32:9"),
        (16.0 / 9.0, 0.08, "16:9"),
        (16.0 / 10.0, 0.08, "16:10"),
        (4.0 / 3.0, 0.08, "4:3"),
    ] {
        if (r - target).abs() < tol {
            return label.into();
        }
    }
    format!("{r:.1}:1").into()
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

pub(super) fn gs_label(
    path: &'static str,
    label_key: &'static str,
    tip_key: &'static str,
    cx: &App,
) -> gpui_kit::AnyElement {
    label_with_tooltip(t(label_key), Some((path.into(), t(tip_key))), cx)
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
        let non_empty_or = |path: &str, fallback: &str| {
            let s = self.string_value(path);
            if s.is_empty() { fallback.into() } else { s }
        };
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
            window_type: non_empty_or("gamescope.windowType", "fullscreen"),
            game_width: self.string_value("gamescope.gameWidth"),
            game_height: self.string_value("gamescope.gameHeight"),
            upscale_width: self.string_value("gamescope.upscaleWidth"),
            upscale_height: self.string_value("gamescope.upscaleHeight"),
            upscale_method: non_empty_or("gamescope.upscaleMethod", "fsr"),
            fps_limiter: String::new(),
            fps_limiter_no_focus: self.string_value("gamescope.fpsLimiterNoFocus"),
            additional_options: self.string_value("gamescope.additionalOptions"),
        };
        if self.bool_value("enableDXVKFpsLimit") {
            let limiter = self.string_value("iroriFpsLimiter");
            if limiter.is_empty() || limiter == "gamescope" {
                let cap = self.string_value("DXVKFpsCap");
                if !cap.is_empty() {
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
            FormTarget::Game(id) => {
                backend(cx).settings.set_game_value(id, "gamescope", None);
                for path in GAMESCOPE_PATHS {
                    self.errors.remove(path);
                }
                self.reload(window, cx);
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
        let c = UiColors::of(cx);
        let is_game = matches!(self.target, FormTarget::Game(_));
        let has_reset = if is_game {
            self.overridden.contains("gamescope")
        } else {
            GAMESCOPE_PATHS
                .iter()
                .any(|p| crate::registry::find(p).is_some_and(|s| self.is_changed_from_default(s)))
        };
        let highlight_card = self.highlight_changed && has_reset;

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

        let status = gamescope_status(
            self.gamescope_version.as_ref(),
            irori_core::host::is_flatpak(),
        );
        let version_badge = match &status {
            GamescopeStatus::Version(ver) => {
                Some(semantic_pill_tag(format!("gamescope {ver}"), c.success, cx))
            }
            GamescopeStatus::InstalledUnknownVersion => Some(semantic_pill_tag(
                t("settings.gamescope.installed"),
                c.success,
                cx,
            )),
            GamescopeStatus::MissingInFlatpak => Some(semantic_pill_tag(
                t("settings.gamescope.flatpak_unavailable"),
                c.warning,
                cx,
            )),
            GamescopeStatus::NotInstalled => Some(semantic_pill_tag(
                t("settings.gamescope.not_installed"),
                c.warning,
                cx,
            )),
            GamescopeStatus::Pending => None,
        };

        let reset_btn = has_reset.then(|| {
            reset_icon_btn(
                "gs-reset-group",
                None,
                Box::new(cx.listener(|this, _, window, cx| this.reset_gamescope_group(window, cx))),
            )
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
                        if enabled { c.primary } else { c.muted },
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
                                    .child(gs_label(
                                        "gamescope.iroriEnabled",
                                        "settings.field.gamescope_enabled.label",
                                        "settings.field.gamescope_enabled.tip",
                                        cx,
                                    ))
                                    .when(is_game && has_reset && !self.highlight_changed, |r| {
                                        r.child(semantic_pill_tag(
                                            t("settings.field.overridden"),
                                            c.info,
                                            cx,
                                        ))
                                    })
                                    .children(version_badge)
                                    .children(reset_btn),
                            )
                            .when_some(display_summary, |col, summary| {
                                col.child(muted(summary, cx).text_xs().min_w_0().truncate())
                            })
                            .when(status == GamescopeStatus::MissingInFlatpak, |col| {
                                col.child(div().pt_0p5().child(
                                    muted(t("settings.gamescope.flatpak_note"), cx).text_xs(),
                                ))
                            })
                            .when(enabled && self.bool_value("enableWineWayland"), |col| {
                                col.child(div().pt_0p5().child(semantic_pill_tag(
                                    t("settings.gamescope.wine_wayland_note"),
                                    c.warning,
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

        let master_card = group_panel(cx)
            .debug_selector(|| "gamescope-master-card".into())
            .when(highlight_card, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_color(c.warning.opacity(0.55))
            })
            .child(master_head)
            .when(enabled, |d| {
                d.child(self.render_gamescope_pipeline(&gs, active_display, cx))
            });

        let root = v_flex()
            .w_full()
            .min_w_0()
            .max_w(rems(72.))
            .gap_4()
            .child(master_card);
        if !enabled {
            return root;
        }
        let left_col = self.render_gamescope_scaling_column(&gs, active_display, cx);
        let right_col = self.render_gamescope_features_column(&gs, active_display, cx);
        if viewport_rem(window) >= 76.0 {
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
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let strong_border = hairline_strong(cx);
        let (disp_w, disp_h) = active_display
            .and_then(|d| d.current)
            .map_or((0, 0), |m| (m.width, m.height));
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
        let stage_box =
            |ratio: SharedString, label: SharedString, detail: String, primary: bool| {
                h_flex()
                    .px_2p5()
                    .py_1p5()
                    .gap_2()
                    .items_center()
                    .rounded_md()
                    .bg(c.bg.opacity(0.55))
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        h_flex()
                            .w(if primary { rems(2.75) } else { rems(2.3) })
                            .h(rems(1.45))
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .border_1()
                            .border_color(if primary {
                                c.primary.opacity(0.6)
                            } else {
                                strong_border
                            })
                            .bg(if primary {
                                c.primary.opacity(0.14)
                            } else {
                                c.bg.opacity(0.5)
                            })
                            .text_xs()
                            .text_color(if primary { c.fg } else { c.muted })
                            .child(ratio),
                    )
                    .child(
                        v_flex()
                            .child(muted(label, cx).text_xs())
                            .child(div().text_xs().font_semibold().child(detail)),
                    )
            };

        let out_text = format!(
            "{} · {}",
            fmt_res(out_w, out_h),
            window_mode_label(&gs.window_type)
        );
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
                .child(stage_box(
                    aspect_tag(game_w, game_h),
                    t("settings.gamescope.stage_game"),
                    fmt_res(game_w, game_h),
                    false,
                ))
                .child(muted("→", cx).text_xs())
                .child(semantic_pill_tag(upscale_pill, c.primary, cx))
                .child(muted("→", cx).text_xs())
                .child(stage_box(
                    aspect_tag(out_w, out_h),
                    t("settings.gamescope.stage_output"),
                    out_text,
                    true,
                ))
        } else {
            stage_box(
                aspect_tag(out_w, out_h),
                t("settings.gamescope.stage_native"),
                out_text,
                true,
            )
        };

        let feature_pills = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .when(gs.enable_adaptive_sync, |r| {
                r.child(semantic_pill_tag("VRR", c.success, cx))
            })
            .when(gs.enable_hdr, |r| {
                r.child(semantic_pill_tag("HDR", c.warning, cx))
            })
            .when(gs.enable_force_grab_cursor, |r| {
                r.child(neutral_pill_tag(t("settings.gamescope.pill_cursor"), cx))
            })
            .when(!gs.prefer_output.is_empty(), |r| {
                r.child(neutral_pill_tag(gs.prefer_output.clone(), cx))
            })
            .when(!gs.fps_limiter_no_focus.is_empty(), |r| {
                r.child(neutral_pill_tag(
                    t_args(
                        "settings.gamescope.pill_idle_fps",
                        &[("fps", gs.fps_limiter_no_focus.as_str())],
                    ),
                    cx,
                ))
            });

        let raw_args = irori_runtime::wrappers::gamescope_args(gs, false, true);
        let cmd_text = format!(
            "gamescope {}",
            irori_runtime::wrappers::shell_join(&raw_args)
        );
        let cmd_for_copy = cmd_text.clone();
        let mut copy_btn = capsule_btn(
            "gs-copy-cli",
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            Some(IconName::Copy),
            Some(t("settings.common.copy")),
            Box::new(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(cmd_for_copy.clone()));
                window.push_notification(Notification::success(t("settings.common.copied")), cx);
            }),
        );
        copy_btn.tooltip = Some(t("settings.gamescope.copy_cli_tip"));

        surface_inset(cx)
            .flex()
            .flex_col()
            .w_full()
            .border_t_1()
            .border_color(c.hairline)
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
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .pl_3()
                    .pr_1p5()
                    .py_1()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .rounded_full()
                    .bg(c.bg.opacity(0.65))
                    .border_1()
                    .border_color(c.hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(c.muted)
                            .child(cmd_text),
                    )
                    .child(copy_btn),
            )
    }

    pub(super) fn render_res_pair(
        &self,
        width_path: &'static str,
        height_path: &'static str,
        cx: &App,
    ) -> Div {
        let dim_input = |path: &'static str| {
            self.texts.get(path).map(|s| {
                capsule_input_shell(cx)
                    .w(rems(5.25))
                    .child(Input::new(s).appearance(false))
            })
        };
        h_flex()
            .items_center()
            .gap_1p5()
            .children(dim_input(width_path))
            .child(muted("×", cx).text_xs())
            .children(dim_input(height_path))
    }

    pub(super) fn gamescope_chip(
        &self,
        id: String,
        label: SharedString,
        active: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        selectable_chip(
            ChipSpec {
                id: id.into(),
                debug_id: None,
                label,
                tooltip: None,
                active,
                show_check: false,
                accent_border: false,
                wide_padding: false,
            },
            Box::new(cx.listener(move |this, _, window, cx| on_click(this, window, cx))),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{GamescopeStatus, gamescope_status};

    #[test]
    fn gamescope_status_distinguishes_flatpak_missing_and_unknown_version() {
        assert_eq!(gamescope_status(None, false), GamescopeStatus::Pending);
        assert_eq!(gamescope_status(None, true), GamescopeStatus::Pending);
        assert_eq!(
            gamescope_status(Some(&Some("3.17.1".into())), true),
            GamescopeStatus::Version("3.17.1".into())
        );
        assert_eq!(
            gamescope_status(Some(&Some(String::new())), false),
            GamescopeStatus::InstalledUnknownVersion
        );
        assert_eq!(
            gamescope_status(Some(&None), true),
            GamescopeStatus::MissingInFlatpak
        );
        assert_eq!(
            gamescope_status(Some(&None), false),
            GamescopeStatus::NotInstalled
        );
    }
}
