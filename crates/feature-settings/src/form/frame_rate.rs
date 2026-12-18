//! Unified tactile "Frame rate & VSync" card rendered inside `SettingsForm`
//! for both Global defaults (`Settings -> Game defaults -> Performance`) and
//! Per-Game settings (`Game Settings -> Display & Performance`).
//!
//! Consolidates FPS cap presets + custom value, Linux limiter backend
//! (`Auto | Gamescope | MangoHud | DXVK`), contextual `Frame pacing`
//! (MangoHud `Late | Early`), plus `VSync` into one coherent surface while
//! keeping every underlying registry field searchable and individually
//! inspectable in `Changed`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div,
};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_choice_gated, group_panel,
    label_with_tooltip, muted,
};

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
        _ => {
            if gamescope_on {
                ResolvedBackend::Gamescope
            } else if hud_on {
                ResolvedBackend::MangoHud
            } else if wine {
                ResolvedBackend::Dxvk
            } else {
                ResolvedBackend::MangoHud
            }
        }
    }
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
                let text = fps.to_string();
                self.write("enableDXVKFpsLimit", Value::Bool(true), window, cx);
                self.write("DXVKFpsCap", Value::String(text), window, cx);
            }
            None => {
                self.write("enableDXVKFpsLimit", Value::Bool(false), window, cx);
            }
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

    /// Reset all overridden or non-default fields inside the unified Frame rate & VSync card.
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
    ) -> gpui_kit::Div {
        let is_linux = cfg!(target_os = "linux");
        let theme = cx.theme();
        let border = irori_ui::surface::hairline_color(cx);
        let muted_fg = theme.muted_foreground;
        let mono_font = theme.mono_font_family.clone();
        let accent = irori_ui::style::legible(
            theme.primary,
            &[theme.secondary],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let accent_bg = theme.primary.opacity(0.14);
        let accent_border = theme.primary.opacity(0.32);

        let limit_on = self.bool_value("enableDXVKFpsLimit");
        let cap_str = self
            .value("DXVKFpsCap")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let active_cap = if limit_on {
            irori_runtime::frame_limit::parse_fps(&cap_str)
        } else {
            None
        };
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
            && matches!(self.target, FormTarget::App | FormTarget::Defaults)
            && GROUP_PATHS
                .iter()
                .any(|p| self.changed_app_fields.contains(p));
        let warning = theme.warning;
        let primary = theme.primary;

        // Dynamic VRR target chip (display Hz - 4) when a >= 48 Hz display is known.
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

        // Row 1: Frame rate cap presets + dynamic VRR chip + custom input.
        let cap_options = std::iter::once(SegmentedOption {
            id: "fr-cap-off".into(),
            debug_id: "fr-cap-off".into(),
            label: t("settings.hud.fps_limit.off"),
            tooltip: None,
            selected: active_cap.is_none(),
            on_click: Box::new(cx.listener(|this, _, window, cx| {
                this.apply_fps_cap(None, window, cx);
            })),
        })
        .chain(FPS_CHIPS.into_iter().map(|cap| {
            let id = format!("fr-cap-{cap}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: cap.to_string().into(),
                tooltip: None,
                selected: active_cap == Some(cap),
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.apply_fps_cap(Some(cap), window, cx);
                })),
            }
        }))
        .chain(vrr_fps.into_iter().map(|cap| {
            let id = format!("fr-cap-vrr-{cap}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: format!("{cap} VRR").into(),
                tooltip: Some(t_args(
                    "settings.gamescope.match_vrr",
                    &[("fps", &cap.to_string())],
                )),
                selected: active_cap == Some(cap),
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.apply_fps_cap(Some(cap), window, cx);
                })),
            }
        }));
        let mut cap_pills = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(capsule_choice(cap_options, false, cx));
        if let Some(cap_input) = self.texts.get("DXVKFpsCap") {
            cap_pills = cap_pills.child(
                crate::widgets::capsule_input_shell(cx).w_20().child(
                    Input::new(cap_input)
                        .id("fr-cap-custom")
                        .appearance(false)
                        .small()
                        .aria_label(t("settings.field.dxvk_fps_cap.label")),
                ),
            );
        }

        let display_hint = self
            .displays
            .as_deref()
            .and_then(|d| crate::displays::hint_text("DXVKFpsCap", d));

        let active_badge = ((is_linux || cfg!(target_os = "windows")) && active_cap.is_some())
            .then(|| {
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
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(accent_bg)
                    .border_1()
                    .border_color(accent_border)
                    .font_family(mono_font.clone())
                    .text_xs()
                    .font_medium()
                    .text_color(accent)
                    .child(text)
            });

        let reset_btn = (any_overridden || any_changed_default).then(|| {
            Button::new("fr-reset-all")
                .debug_selector(|| "reset-frame-rate-group".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_frame_rate_group(window, cx);
                }))
        });

        let cap_row = v_flex()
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
                            .items_center()
                            .gap_2()
                            .child(label_with_tooltip(
                                t("settings.field.enable_dxvk_fps_limit.label"),
                                Some((
                                    SharedString::new_static("fr-limit"),
                                    t("settings.field.enable_dxvk_fps_limit.tip"),
                                )),
                                muted_fg,
                            ))
                            .children(active_badge),
                    )
                    .children(reset_btn),
            )
            .child(cap_pills)
            .when_some(display_hint, |col, hint| col.child(muted(hint, cx)));

        let mut card = group_panel(cx)
            .debug_selector(|| "frame-rate-unified-card".into())
            .when(any_highlighted, |d| {
                d.bg(primary.opacity(0.14))
                    .border_color(primary.opacity(0.45))
            })
            .when(!any_highlighted && any_changed_default, |d| {
                d.bg(warning.opacity(0.08))
                    .border_color(warning.opacity(0.55))
            })
            .child(cap_row);

        if !is_linux {
            return card;
        }

        // Row 2: Linux limiter selector (when FPS cap is active) + contextual Frame pacing.
        if active_cap.is_some() {
            let effective_limiter = match limiter_str {
                "gamescope" if !gamescope_on => "auto",
                "dxvk" if self.native => "auto",
                other => other,
            };
            let limiter_choice = capsule_choice_gated(
                [
                    ("auto", t("settings.option.fps_limiter.auto"), false, None),
                    (
                        "gamescope",
                        SharedString::new_static("gamescope"),
                        !gamescope_on,
                        (!gamescope_on).then(|| t("settings.frame_rate.needs_gamescope")),
                    ),
                    (
                        "mangohud",
                        SharedString::new_static("MangoHud"),
                        false,
                        None,
                    ),
                    (
                        "dxvk",
                        SharedString::new_static("DXVK"),
                        self.native,
                        self.native
                            .then(|| t("settings.frame_rate.dxvk_windows_only")),
                    ),
                ]
                .into_iter()
                .map(|(val, label, opt_disabled, tip)| {
                    (
                        SegmentedOption {
                            id: ElementId::Name(format!("fr-limiter-{val}").into()),
                            debug_id: format!("fr-limiter-{val}"),
                            label,
                            tooltip: tip,
                            selected: effective_limiter == val,
                            on_click: Box::new(cx.listener(move |this, _, window, cx| {
                                this.write(
                                    "iroriFpsLimiter",
                                    Value::String(val.into()),
                                    window,
                                    cx,
                                );
                            })),
                        },
                        opt_disabled,
                    )
                }),
                false,
                cx,
            );

            let show_pacing = resolved == ResolvedBackend::MangoHud;
            let pacing_str = self
                .value("iroriFpsLimitMethod")
                .and_then(Value::as_str)
                .unwrap_or("late");
            let pacing_col = show_pacing.then(|| {
                let pacing_choice = capsule_choice(
                    [
                        (
                            "late",
                            t("settings.hud.fps_limit_method.late_short"),
                            t("settings.hud.fps_limit_method.late"),
                        ),
                        (
                            "early",
                            t("settings.hud.fps_limit_method.early_short"),
                            t("settings.hud.fps_limit_method.early"),
                        ),
                    ]
                    .into_iter()
                    .map(|(val, label, tip)| SegmentedOption {
                        id: ElementId::Name(format!("fr-pacing-{val}").into()),
                        debug_id: format!("fr-pacing-{val}"),
                        label,
                        tooltip: Some(tip),
                        selected: pacing_str == val,
                        on_click: Box::new(cx.listener(move |this, _, window, cx| {
                            this.write(
                                "iroriFpsLimitMethod",
                                Value::String(val.into()),
                                window,
                                cx,
                            );
                        })),
                    }),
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
                        muted_fg,
                    ))
                    .child(pacing_choice)
            });

            let limiter_row = h_flex()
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
                            muted_fg,
                        ))
                        .child(limiter_choice),
                )
                .children(pacing_col);

            card = card.child(div().border_t_1().border_color(border).child(limiter_row));
        }

        // Row 3: VSync (Linux, via MangoHud vsync/gl_vsync).
        let vsync_str = self
            .value("iroriVsync")
            .and_then(Value::as_str)
            .unwrap_or("default");
        let vsync_choice = capsule_choice(
            [
                ("default", t("settings.hud.vsync.default")),
                ("off", t("settings.hud.vsync.off")),
                ("mailbox", t("settings.hud.vsync.mailbox")),
                ("adaptive", t("settings.hud.vsync.adaptive")),
                ("on", t("settings.hud.vsync.on")),
            ]
            .into_iter()
            .map(|(val, label)| SegmentedOption {
                id: ElementId::Name(format!("fr-vsync-{val}").into()),
                debug_id: format!("fr-vsync-{val}"),
                label,
                tooltip: None,
                selected: vsync_str == val,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.write("iroriVsync", Value::String(val.into()), window, cx);
                })),
            }),
            false,
            cx,
        );

        let vsync_row = h_flex()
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
                muted_fg,
            ))
            .child(vsync_choice);

        card.child(div().border_t_1().border_color(border).child(vsync_row))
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
