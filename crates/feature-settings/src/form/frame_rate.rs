//! Unified tactile "Frame rate & VSync" card rendered inside `SettingsForm`
//! for both Global defaults (`Settings -> Game defaults -> Performance`) and
//! Per-Game settings (`Game Settings -> Display & Performance`).
//!
//! Consolidates FPS cap presets + custom value, Linux limiter backend
//! (`Auto | Gamescope | MangoHud | DXVK`), contextual `Frame pacing`
//! (MangoHud `Late | Early`), plus `VSync` into one coherent surface while
//! keeping every underlying registry field searchable and individually
//! inspectable in `Changed`.

use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window,
};
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone, divided_stack, label_with_tooltip};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::widgets::{SegmentedOption, capsule_choice, capsule_input_shell, group_panel, muted};

use super::render::reset_icon_btn;
use super::{FormTarget, SettingsForm};

/// Adaptive VRR frame-rate cap (`hz - max(3, round(hz² / 3600))`), matching
/// NVIDIA Reflex / Special K headroom across 60 Hz..480 Hz displays.
pub(super) fn vrr_fps_cap(hz: u32) -> u32 {
    let hz_u64 = u64::from(hz);
    let margin = ((hz_u64 * hz_u64 + 1800) / 3600).max(3) as u32;
    hz.saturating_sub(margin).max(1)
}

const FPS_CHIPS: [u32; 6] = [30, 40, 60, 90, 120, 144];
const GROUP_PATHS: [&str; 5] = [
    "enableDXVKFpsLimit",
    "DXVKFpsCap",
    "iroriFpsLimiter",
    "iroriFpsLimitMethod",
    "iroriVsync",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedBackend {
    Gamescope,
    MangoHud,
    Dxvk,
}

impl ResolvedBackend {
    fn label(self) -> &'static str {
        match self {
            Self::Gamescope => "gamescope",
            Self::MangoHud => "MangoHud",
            Self::Dxvk => "DXVK",
        }
    }
}

fn resolve_backend(
    chosen: &str,
    gamescope_on: bool,
    hud_on: bool,
    native_game: bool,
) -> ResolvedBackend {
    let wine = !native_game;
    match chosen {
        "gamescope" if gamescope_on => ResolvedBackend::Gamescope,
        "mangohud" => ResolvedBackend::MangoHud,
        "dxvk" if wine => ResolvedBackend::Dxvk,
        _ if gamescope_on => ResolvedBackend::Gamescope,
        _ if hud_on => ResolvedBackend::MangoHud,
        _ if wine => ResolvedBackend::Dxvk,
        _ => ResolvedBackend::MangoHud,
    }
}

fn active_cap_badge(
    is_linux: bool,
    limiter_str: &str,
    resolved: ResolvedBackend,
    active_cap: Option<u32>,
) -> Option<Pill> {
    ((is_linux || cfg!(target_os = "windows")) && active_cap.is_some()).then(|| {
        let text: SharedString = if cfg!(target_os = "windows") {
            SharedString::new_static("RTSS")
        } else if limiter_str == "auto" {
            t_args(
                "settings.frame_rate.using_auto",
                &[("limiter", resolved.label())],
            )
        } else {
            SharedString::new_static(resolved.label())
        };
        Pill::tonal(text, PillTone::Primary).mono()
    })
}

impl SettingsForm {
    /// Persist a frame-rate cap change (`None` = Off, `Some(fps)` = On + cap)
    /// and mirror it to a running MangoHud-limited session when applicable.
    pub(super) fn apply_fps_cap(
        &mut self,
        cap: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cap {
            Some(fps) => {
                self.write("enableDXVKFpsLimit", Value::Bool(true), window, cx);
                self.write("DXVKFpsCap", Value::String(fps.to_string()), window, cx);
            }
            None => self.write("enableDXVKFpsLimit", Value::Bool(false), window, cx),
        }
        if cfg!(any(target_os = "linux", target_os = "windows")) {
            let b = backend(cx);
            match self.target.clone() {
                FormTarget::Game(id) => {
                    irori_ui::state::run_infallible(cx, async move {
                        if let Some(mut state) = b.mangohud(&id).await
                            && state.limits
                        {
                            state.fps_limit = cap;
                            let _ = b.set_mangohud(&id, state).await;
                        }
                    })
                    .detach();
                }
                FormTarget::Defaults => {
                    b.schedule_global_mangohud_live(Some(cap), None);
                }
                FormTarget::App => {}
            }
        }
    }

    fn reset_frame_rate_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.target {
            FormTarget::Game(_) => {
                for path in GROUP_PATHS {
                    if let Some(spec) = crate::registry::find(path)
                        && self.is_overridden(spec)
                    {
                        self.reset_field(path, window, cx);
                    }
                }
            }
            FormTarget::App | FormTarget::Defaults => {
                backend(cx).settings.update_app(|s| {
                    for path in GROUP_PATHS {
                        crate::changed_defaults::reset_app_field(s, path);
                    }
                });
                for path in GROUP_PATHS {
                    self.errors.remove(path);
                }
                if cfg!(any(target_os = "linux", target_os = "windows"))
                    && matches!(self.target, FormTarget::Defaults)
                {
                    backend(cx).schedule_global_mangohud_live(Some(None), None);
                }
                self.reload(window, cx);
            }
        }
    }

    /// Unified obsidian-glass card for `settings.group.frame_rate`.
    pub(super) fn render_frame_rate_card(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_linux = cfg!(target_os = "linux");
        let c = UiColors::of(cx);
        let limit_on = self.bool_value("enableDXVKFpsLimit");
        let cap_str = self.string_value("DXVKFpsCap");
        let active_cap = limit_on
            .then(|| irori_runtime::frame_limit::parse_fps(&cap_str))
            .flatten();
        let limiter_str = self
            .value("iroriFpsLimiter")
            .and_then(Value::as_str)
            .unwrap_or("auto");
        let gamescope_on = is_linux && self.bool_value("gamescope.iroriEnabled");
        let hud_on = is_linux && {
            let b = backend(cx);
            let app = b.settings.app();
            match &self.target {
                FormTarget::Game(id) => {
                    let g = b.settings.game(id);
                    matches!(
                        irori_core::hud::resolve_effective_hud(
                            &app.hud,
                            &g.game_hud,
                            g.show_mangohud,
                            g.show_fps,
                            irori_core::HudBackend::MangoHud,
                        ),
                        irori_core::ResolvedHud::MangoHudProfile(_)
                            | irori_core::ResolvedHud::MangoHudUserConfig
                    )
                }
                _ => matches!(
                    app.hud.mode,
                    irori_core::GlobalHudMode::IroriProfile
                        | irori_core::GlobalHudMode::MangoHudUserConfig
                ),
            }
        };
        let resolved = resolve_backend(limiter_str, gamescope_on, hud_on, self.native);

        let any_overridden = matches!(self.target, FormTarget::Game(_))
            && GROUP_PATHS
                .iter()
                .filter_map(|p| crate::registry::find(p))
                .any(|spec| self.is_overridden(spec));
        let any_highlighted = self
            .highlighted_field
            .is_some_and(|p| GROUP_PATHS.contains(&p));
        let any_changed_default = self.highlight_changed
            && (any_overridden
                || (matches!(self.target, FormTarget::App | FormTarget::Defaults)
                    && GROUP_PATHS
                        .iter()
                        .any(|p| self.changed_app_fields.contains(p))));

        let vrr_fps = self
            .displays
            .as_deref()
            .and_then(|r| r.main())
            .and_then(|d| d.current)
            .and_then(|m| m.refresh_mhz)
            .map(|mhz| (mhz + 500) / 1000)
            .filter(|&hz| hz >= 48)
            .map(vrr_fps_cap)
            .filter(|cap| !FPS_CHIPS.contains(cap));

        let cap_opt =
            |id: String, label: SharedString, tip: Option<SharedString>, cap: Option<u32>| {
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label,
                    tooltip: tip,
                    selected: active_cap == cap,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.apply_fps_cap(cap, window, cx);
                    })),
                }
            };
        let cap_options = std::iter::once(cap_opt(
            "fr-cap-off".into(),
            t("settings.hud.fps_limit.off"),
            None,
            None,
        ))
        .chain(FPS_CHIPS.into_iter().map(|cap| {
            cap_opt(
                format!("fr-cap-{cap}"),
                cap.to_string().into(),
                None,
                Some(cap),
            )
        }))
        .chain(vrr_fps.into_iter().map(|cap| {
            cap_opt(
                format!("fr-cap-vrr-{cap}"),
                format!("{cap} VRR").into(),
                Some(t_args(
                    "settings.gamescope.match_vrr",
                    &[("fps", &cap.to_string())],
                )),
                Some(cap),
            )
        }));
        let cap_pills = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(capsule_choice(cap_options, false, cx))
            .children(self.texts.get("DXVKFpsCap").map(|cap_input| {
                capsule_input_shell(cx).w_20().child(
                    Input::new(cap_input)
                        .id("fr-cap-custom")
                        .appearance(false)
                        .small()
                        .aria_label(t("settings.field.dxvk_fps_cap.label")),
                )
            }));

        let display_hint = self
            .displays
            .as_deref()
            .and_then(|d| crate::displays::hint_text("DXVKFpsCap", d));
        let active_badge = active_cap_badge(is_linux, limiter_str, resolved, active_cap);
        let reset_btn = (any_overridden || any_changed_default).then(|| {
            reset_icon_btn(
                "fr-reset-all",
                Some(SharedString::new_static("reset-frame-rate-group")),
                Box::new(
                    cx.listener(|this, _, window, cx| this.reset_frame_rate_group(window, cx)),
                ),
            )
        });

        let overridden_pill = (any_overridden && !self.highlight_changed)
            .then(|| Pill::tonal(t("settings.field.overridden"), PillTone::Info));
        let mut rows: Vec<AnyElement> = vec![
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(label_with_tooltip(
                                    t("settings.field.enable_dxvk_fps_limit.label"),
                                    Some((
                                        SharedString::new_static("fr-limit"),
                                        t("settings.field.enable_dxvk_fps_limit.tip"),
                                    )),
                                    cx,
                                ))
                                .children(overridden_pill)
                                .children(active_badge),
                        )
                        .children(reset_btn),
                )
                .child(cap_pills)
                .when_some(display_hint, |col, hint| col.child(muted(hint, cx)))
                .into_any_element(),
        ];

        if is_linux {
            if active_cap.is_some() {
                let effective_limiter = match limiter_str {
                    "gamescope" if !gamescope_on => "auto",
                    "dxvk" if self.native => "auto",
                    other => other,
                };
                let limiter_choice = self.write_str_rail(
                    "fr-limiter",
                    "iroriFpsLimiter",
                    effective_limiter,
                    [
                        (
                            "auto".into(),
                            t("settings.option.fps_limiter.auto"),
                            None,
                            false,
                        ),
                        (
                            "gamescope".into(),
                            SharedString::new_static("gamescope"),
                            (!gamescope_on).then(|| t("settings.frame_rate.needs_gamescope")),
                            !gamescope_on,
                        ),
                        (
                            "mangohud".into(),
                            SharedString::new_static("MangoHud"),
                            None,
                            false,
                        ),
                        (
                            "dxvk".into(),
                            SharedString::new_static("DXVK"),
                            self.native
                                .then(|| t("settings.frame_rate.dxvk_windows_only")),
                            self.native,
                        ),
                    ],
                    false,
                    cx,
                );
                let pacing_col = (resolved == ResolvedBackend::MangoHud).then(|| {
                    let pacing_str = self
                        .value("iroriFpsLimitMethod")
                        .and_then(Value::as_str)
                        .unwrap_or("late");
                    let pacing_choice = self.write_str_rail(
                        "fr-pacing",
                        "iroriFpsLimitMethod",
                        pacing_str,
                        [
                            (
                                "late".into(),
                                t("settings.hud.fps_limit_method.late_short"),
                                Some(t("settings.hud.fps_limit_method.late")),
                                false,
                            ),
                            (
                                "early".into(),
                                t("settings.hud.fps_limit_method.early_short"),
                                Some(t("settings.hud.fps_limit_method.early")),
                                false,
                            ),
                        ],
                        false,
                        cx,
                    );
                    v_flex()
                        .items_start()
                        .gap_1p5()
                        .child(label_with_tooltip(
                            t("settings.hud.fps_limit_method.pacing"),
                            Some((
                                SharedString::new_static("fr-pacing"),
                                t("settings.hud.fps_limit_method.help"),
                            )),
                            cx,
                        ))
                        .child(pacing_choice)
                });
                rows.push(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_start()
                        .justify_between()
                        .gap_x_6()
                        .gap_y_2()
                        .px_4()
                        .py_3()
                        .child(
                            v_flex()
                                .items_start()
                                .gap_1p5()
                                .child(label_with_tooltip(
                                    t("settings.field.fps_limiter.label"),
                                    Some((
                                        SharedString::new_static("fr-limiter"),
                                        t("settings.field.fps_limiter.help"),
                                    )),
                                    cx,
                                ))
                                .child(limiter_choice),
                        )
                        .children(pacing_col)
                        .into_any_element(),
                );
            }

            let vsync_str = self
                .value("iroriVsync")
                .and_then(Value::as_str)
                .unwrap_or("default");
            let vsync_choice = self.write_str_rail(
                "fr-vsync",
                "iroriVsync",
                vsync_str,
                [
                    (
                        "default".into(),
                        t("settings.hud.vsync.default"),
                        None,
                        false,
                    ),
                    ("off".into(), t("settings.hud.vsync.off"), None, false),
                    (
                        "mailbox".into(),
                        t("settings.hud.vsync.mailbox"),
                        None,
                        false,
                    ),
                    (
                        "adaptive".into(),
                        t("settings.hud.vsync.adaptive"),
                        None,
                        false,
                    ),
                    ("on".into(), t("settings.hud.vsync.on"), None, false),
                ],
                false,
                cx,
            );
            rows.push(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(label_with_tooltip(
                        t("settings.hud.vsync.label"),
                        Some((
                            SharedString::new_static("fr-vsync"),
                            t("settings.hud.vsync.help"),
                        )),
                        cx,
                    ))
                    .child(vsync_choice)
                    .into_any_element(),
            );
        }

        group_panel(cx)
            .debug_selector(|| "frame-rate-unified-card".into())
            .when(any_highlighted, |d| {
                d.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.45))
            })
            .when(!any_highlighted && any_changed_default, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_color(c.warning.opacity(0.55))
            })
            .child(divided_stack(rows, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_backend_matches_runtime_priority() {
        assert_eq!(
            resolve_backend("auto", true, true, false),
            ResolvedBackend::Gamescope
        );
        assert_eq!(
            resolve_backend("auto", false, true, false),
            ResolvedBackend::MangoHud
        );
        assert_eq!(
            resolve_backend("auto", false, false, false),
            ResolvedBackend::Dxvk
        );
        assert_eq!(
            resolve_backend("auto", false, false, true),
            ResolvedBackend::MangoHud
        );
        assert_eq!(
            resolve_backend("mangohud", true, false, false),
            ResolvedBackend::MangoHud
        );
        // DXVK chosen on native Linux falls back to MangoHud.
        assert_eq!(
            resolve_backend("dxvk", false, false, true),
            ResolvedBackend::MangoHud
        );
    }

    #[test]
    fn vrr_fps_cap_scales_headroom_with_refresh_rate() {
        assert_eq!(vrr_fps_cap(60), 57);
        assert_eq!(vrr_fps_cap(120), 116);
        assert_eq!(vrr_fps_cap(144), 138);
        assert_eq!(vrr_fps_cap(165), 157);
        assert_eq!(vrr_fps_cap(180), 171);
        assert_eq!(vrr_fps_cap(240), 224);
        assert_eq!(vrr_fps_cap(360), 324);
    }
}
