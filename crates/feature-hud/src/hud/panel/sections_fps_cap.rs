//! Integrated Windows RTSS frame-rate cap card rendered directly inside
//! [`HudPanel`] (both Global and Per-Game, whether HUD is visible or hidden).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::{HudBackend, RtssFramePacing, RtssLimiterOptions};
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use serde_json::Value;

use irori_ui::settings_widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, capsule_input_shell, group_panel,
    label_with_tooltip,
};

use super::{HudPanel, HudPanelScope};

const FPS_CHIPS: [u32; 6] = [30, 40, 60, 90, 120, 144];

fn vrr_fps_cap(hz: u32) -> u32 {
    let hz_u64 = u64::from(hz);
    let margin = ((hz_u64 * hz_u64 + 1800) / 3600).max(3) as u32;
    hz.saturating_sub(margin).max(1)
}

impl HudPanel {
    /// Current effective FPS cap and whether the scope overrides/differs from default.
    pub(super) fn read_rtss_fps_cap(&self, cx: &App) -> (Option<u32>, bool) {
        let b = backend(cx);
        match &self.scope {
            HudPanelScope::Global => {
                let g = &b.settings.app().game;
                let cap = if g.enable_dxvk_fps_limit {
                    irori_runtime::frame_limit::parse_fps(&g.dxvk_fps_cap)
                } else {
                    None
                };
                let changed = g.enable_dxvk_fps_limit
                    || !g.dxvk_fps_cap.trim().is_empty()
                    || g.rtss_frame_pacing != RtssFramePacing::default()
                    || g.rtss_max_precision;
                (cap, changed)
            }
            HudPanelScope::PerGame { id, .. } => {
                let g = b.settings.game(id);
                let ov = b.settings.overrides(id);
                let cap = if g.enable_dxvk_fps_limit {
                    irori_runtime::frame_limit::parse_fps(&g.dxvk_fps_cap)
                } else {
                    None
                };
                let overridden = ov.is_overridden("enableDXVKFpsLimit")
                    || ov.is_overridden("DXVKFpsCap")
                    || ov.is_overridden("iroriRtssFramePacing")
                    || ov.is_overridden("iroriRtssMaxPrecision");
                (cap, overridden)
            }
        }
    }

    fn read_rtss_limiter(&self, cx: &App) -> RtssLimiterOptions {
        let b = backend(cx);
        let g = match &self.scope {
            HudPanelScope::Global => b.settings.app().game.clone(),
            HudPanelScope::PerGame { id, .. } => b.settings.game(id),
        };
        RtssLimiterOptions {
            pacing: g.rtss_frame_pacing,
            max_precision: g.rtss_max_precision,
        }
    }

    fn apply_rtss_limiter(&mut self, next: RtssLimiterOptions, cx: &mut Context<Self>) {
        let b = backend(cx);
        match &self.scope {
            HudPanelScope::Global => {
                b.settings.update_app(|app| {
                    app.game.rtss_frame_pacing = next.pacing;
                    app.game.rtss_max_precision = next.max_precision;
                });
                b.set_rtss_limiter_live(None, next);
            }
            HudPanelScope::PerGame { id, .. } => {
                if let Ok(val) = serde_json::to_value(next.pacing) {
                    b.settings
                        .set_game_value(id, "iroriRtssFramePacing", Some(val));
                }
                b.settings.set_game_value(
                    id,
                    "iroriRtssMaxPrecision",
                    Some(Value::Bool(next.max_precision)),
                );
                b.set_rtss_limiter_live(Some(id.clone()), next);
            }
        }
        cx.notify();
    }

    /// Persist an FPS cap change (`None` = Off, `Some(fps)` = On + cap) and
    /// apply it live to any running RTSS session immediately.
    pub(super) fn apply_rtss_fps_cap(
        &mut self,
        cap: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let text = cap.map(|v| v.to_string()).unwrap_or_default();
        match &self.scope {
            HudPanelScope::Global => {
                b.settings.update_app(|app| match cap {
                    Some(_) => {
                        app.game.enable_dxvk_fps_limit = true;
                        app.game.dxvk_fps_cap = text.clone();
                    }
                    None => {
                        app.game.enable_dxvk_fps_limit = false;
                    }
                });
                b.schedule_global_mangohud_live(Some(cap), None);
            }
            HudPanelScope::PerGame { id, .. } => {
                match cap {
                    Some(_) => {
                        b.settings.set_game_value(
                            id,
                            "enableDXVKFpsLimit",
                            Some(Value::Bool(true)),
                        );
                        b.settings.set_game_value(
                            id,
                            "DXVKFpsCap",
                            Some(Value::String(text.clone())),
                        );
                    }
                    None => {
                        b.settings.set_game_value(
                            id,
                            "enableDXVKFpsLimit",
                            Some(Value::Bool(false)),
                        );
                    }
                }
                let game_id = id.clone();
                let profile = self.active_mangohud().clone();
                b.schedule_game_mangohud_live(game_id.clone(), profile, Some(cap), None);
                irori_ui::state::run_infallible(cx, async move {
                    if let Some(mut state) = b.mangohud(&game_id).await
                        && state.limits
                    {
                        state.fps_limit = cap;
                        if let Err(err) = b.set_mangohud(&game_id, state).await {
                            tracing::warn!(%err, "failed to sync mangohud fps limit");
                        }
                    }
                })
                .detach();
            }
        }

        self.syncing_controls = true;
        self.fps_cap_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.syncing_controls = false;
        cx.notify();
    }

    fn reset_rtss_fps_cap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let effective_after = match &self.scope {
            HudPanelScope::Global => {
                b.settings.update_app(|app| {
                    app.game.enable_dxvk_fps_limit = false;
                    app.game.dxvk_fps_cap.clear();
                    app.game.rtss_frame_pacing = RtssFramePacing::default();
                    app.game.rtss_max_precision = false;
                });
                b.schedule_global_mangohud_live(Some(None), None);
                b.set_rtss_limiter_live(None, RtssLimiterOptions::default());
                None
            }
            HudPanelScope::PerGame { id, .. } => {
                b.settings.set_game_value(id, "enableDXVKFpsLimit", None);
                b.settings.set_game_value(id, "DXVKFpsCap", None);
                b.settings.set_game_value(id, "iroriRtssFramePacing", None);
                b.settings.set_game_value(id, "iroriRtssMaxPrecision", None);
                let inherited = self.read_rtss_fps_cap(cx).0;
                let inherited_limiter = self.read_rtss_limiter(cx);
                let game_id = id.clone();
                let profile = self.active_mangohud().clone();
                b.schedule_game_mangohud_live(game_id.clone(), profile, Some(inherited), None);
                b.set_rtss_limiter_live(Some(game_id.clone()), inherited_limiter);
                irori_ui::state::run_infallible(cx, async move {
                    if let Some(mut state) = b.mangohud(&game_id).await
                        && state.limits
                    {
                        state.fps_limit = inherited;
                        if let Err(err) = b.set_mangohud(&game_id, state).await {
                            tracing::warn!(%err, "failed to sync reset mangohud fps limit");
                        }
                    }
                })
                .detach();
                inherited
            }
        };
        let text = effective_after.map(|v| v.to_string()).unwrap_or_default();
        self.syncing_controls = true;
        self.fps_cap_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.syncing_controls = false;
        cx.notify();
    }

    /// Compact tactile Frame Rate Cap card inside `FPS overlay` on Windows.
    pub(super) fn render_rtss_fps_cap_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.backend != HudBackend::Rtss {
            return None;
        }
        let (active_cap, can_reset) = self.read_rtss_fps_cap(cx);
        let theme = cx.theme();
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

        let vrr_fps = self
            .rtss
            .refresh_rate_hz
            .filter(|&hz| hz >= 48)
            .map(vrr_fps_cap)
            .filter(|cap| !FPS_CHIPS.contains(cap));

        let cap_options = std::iter::once(SegmentedOption {
            id: "hud-rtss-cap-off".into(),
            debug_id: "hud-rtss-cap-off".into(),
            label: t("settings.hud.fps_limit.off"),
            tooltip: None,
            selected: active_cap.is_none(),
            on_click: Box::new(cx.listener(|this, _, window, cx| {
                this.apply_rtss_fps_cap(None, window, cx);
            })),
        })
        .chain(FPS_CHIPS.into_iter().map(|cap| {
            let id = format!("hud-rtss-cap-{cap}");
            SegmentedOption {
                id: ElementId::Name(id.clone().into()),
                debug_id: id,
                label: cap.to_string().into(),
                tooltip: None,
                selected: active_cap == Some(cap),
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.apply_rtss_fps_cap(Some(cap), window, cx);
                })),
            }
        }))
        .chain(vrr_fps.into_iter().map(|cap| {
            let id = format!("hud-rtss-cap-vrr-{cap}");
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
                    this.apply_rtss_fps_cap(Some(cap), window, cx);
                })),
            }
        }));

        let active_badge = active_cap.is_some().then(|| {
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(accent_bg)
                .border_1()
                .border_color(accent_border)
                .font_family(mono_font)
                .text_xs()
                .font_medium()
                .text_color(accent)
                .child("RTSS")
        });

        let reset_btn = can_reset.then(|| {
            Button::new("hud-rtss-cap-reset")
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.reset_rtss_fps_cap(window, cx);
                }))
        });

        let cap_pills = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(capsule_choice(cap_options, false, cx))
            .child(
                capsule_input_shell(cx).w_20().child(
                    Input::new(&self.fps_cap_input)
                        .id("hud-rtss-cap-custom")
                        .appearance(false)
                        .small()
                        .aria_label(t("settings.field.dxvk_fps_cap.label")),
                ),
            );

        let pacing_section = active_cap
            .is_some()
            .then(|| self.render_rtss_pacing_section(muted_fg, cx));

        Some(
            group_panel(cx)
                .debug_selector(|| "hud-rtss-fps-cap-card".into())
                .child(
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
                                        .items_center()
                                        .gap_2()
                                        .child(label_with_tooltip(
                                            t("settings.field.enable_dxvk_fps_limit.label"),
                                            Some((
                                                SharedString::new_static("hud-rtss-fps-cap-tip"),
                                                t("settings.field.enable_dxvk_fps_limit.tip"),
                                            )),
                                            muted_fg,
                                        ))
                                        .children(active_badge),
                                )
                                .children(reset_btn),
                        )
                        .child(cap_pills),
                )
                .when_some(pacing_section, |card, sec| card.child(sec))
                .into_any_element(),
        )
    }

    fn render_rtss_pacing_section(
        &self,
        muted_fg: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let limiter = self.read_rtss_limiter(cx);
        let border = hairline_color(cx);
        let mut modes = vec![
            (
                "async",
                RtssFramePacing::Async,
                "settings.hud.rtss.pacing.default",
                "settings.hud.rtss.pacing.default_tip",
            ),
            (
                "front",
                RtssFramePacing::FrontEdge,
                "settings.hud.rtss.pacing.smoother",
                "settings.hud.rtss.pacing.smoother_tip",
            ),
            (
                "back",
                RtssFramePacing::BackEdge,
                "settings.hud.rtss.pacing.lower_latency",
                "settings.hud.rtss.pacing.lower_latency_tip",
            ),
        ];
        if self.rtss.has_nvidia_gpu || limiter.pacing == RtssFramePacing::Reflex {
            modes.push((
                "reflex",
                RtssFramePacing::Reflex,
                "settings.hud.rtss.pacing.reflex",
                "settings.hud.rtss.pacing.reflex_tip",
            ));
        }
        let pacing_choice = capsule_choice(
            modes.into_iter().map(|(slug, mode, label_k, tip_k)| {
                let id = format!("hud-rtss-pacing-{slug}");
                let max_p = limiter.max_precision;
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label: t(label_k),
                    tooltip: Some(t(tip_k)),
                    selected: limiter.pacing == mode,
                    on_click: Box::new(cx.listener(move |this, _, _, cx| {
                        this.apply_rtss_limiter(
                            RtssLimiterOptions {
                                pacing: mode,
                                max_precision: max_p,
                            },
                            cx,
                        );
                    })),
                }
            }),
            false,
            cx,
        );
        let pacing_cur = limiter.pacing;
        div()
            .border_t_1()
            .border_color(border)
            .px_4()
            .py_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        v_flex()
                            .w_full()
                            .items_start()
                            .gap_1p5()
                            .child(label_with_tooltip(
                                t("settings.hud.rtss.pacing.label"),
                                None,
                                muted_fg,
                            ))
                            .child(pacing_choice),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(label_with_tooltip(
                                t("settings.hud.rtss.max_precision.label"),
                                Some((
                                    SharedString::new_static("hud-rtss-max-precision-tip"),
                                    t("settings.hud.rtss.max_precision.tip"),
                                )),
                                muted_fg,
                            ))
                            .child(
                                Switch::new("hud-rtss-max-precision")
                                    .checked(limiter.max_precision)
                                    .accessibility_label(t("settings.hud.rtss.max_precision.label"))
                                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                        this.apply_rtss_limiter(
                                            RtssLimiterOptions {
                                                pacing: pacing_cur,
                                                max_precision: *on,
                                            },
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
