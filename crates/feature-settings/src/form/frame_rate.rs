//! Unified tactile "Frame rate & VSync" card rendered inside `SettingsForm`
//! for both Global defaults (`Settings -> Game defaults -> Performance`) and
//! Per-Game settings (`Game Settings -> Performance`).
//!
//! Consolidates FPS cap presets + custom value, Linux limiter backend
//! (`Auto | Gamescope | MangoHud | DXVK`), contextual `Unfocused FPS`
//! (gamescope `-o`) and `Frame pacing` (MangoHud `Late | Early`), plus
//! `VSync` into one coherent surface while keeping every underlying registry
//! field searchable and individually inspectable in `Changed`.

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

use crate::widgets::{CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel, muted};

use super::{FormTarget, SettingsForm};

const FPS_CHIPS: [u32; 6] = [30, 40, 60, 90, 120, 144];
const UNFOCUSED_CHIPS: [u32; 2] = [15, 30];

const GROUP_PATHS: [&str; 6] = [
    "enableDXVKFpsLimit",
    "DXVKFpsCap",
    "iroriFpsLimiter",
    "gamescope.fpsLimiterNoFocus",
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

fn info_tip(id: &'static str, help: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(IconName::Info)
        .accessibility_label(help.clone())
        .tooltip(help)
}

fn pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &Context<SettingsForm>,
) -> Button {
    let theme = cx.theme();
    let base = Button::new(id)
        .small()
        .rounded(CAPSULE_RADIUS)
        .label(label.into());
    if active {
        base.outline()
            .bg(theme.primary.opacity(0.16))
            .border_color(theme.primary.opacity(0.45))
            .text_color(irori_ui::style::legible(
                theme.primary,
                &[theme.secondary],
                irori_ui::style::TEXT_CONTRAST,
                cx,
            ))
    } else {
        base.ghost()
    }
}

impl SettingsForm {
    /// Persist a frame-rate cap change (`None` = Off, `Some(fps)` = On + cap)
    /// and mirror it to a running MangoHud-limited session when applicable.
    fn apply_fps_cap(&mut self, cap: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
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
        if cfg!(target_os = "linux")
            && let FormTarget::Game(id) = self.target.clone()
        {
            let b = backend(cx);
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
        let border = theme.border;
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
        let any_changed_default = self.highlight_changed
            && matches!(self.target, FormTarget::App | FormTarget::Defaults)
            && GROUP_PATHS
                .iter()
                .any(|p| self.changed_app_fields.contains(p));
        let warning = theme.warning;

        // Row 1: Frame rate cap presets + custom input + display refresh hint.
        let mut cap_pills = h_flex().flex_wrap().items_center().gap_1p5().child(
            pill_button(
                "fr-cap-off",
                t("settings.hud.fps_limit.off"),
                active_cap.is_none(),
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.apply_fps_cap(None, window, cx);
            })),
        );
        for cap in FPS_CHIPS {
            let label: SharedString = cap.to_string().into();
            cap_pills = cap_pills.child(
                pill_button(
                    ElementId::Name(format!("fr-cap-{cap}").into()),
                    label,
                    active_cap == Some(cap),
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_fps_cap(Some(cap), window, cx);
                })),
            );
        }
        if let Some(cap_input) = self.texts.get("DXVKFpsCap") {
            cap_pills = cap_pills.child(
                Input::new(cap_input)
                    .id("fr-cap-custom")
                    .small()
                    .w_20()
                    .aria_label(t("settings.field.dxvk_fps_cap.label")),
            );
        }

        let display_hint = self
            .displays
            .as_deref()
            .and_then(|d| crate::displays::hint_text("DXVKFpsCap", d));

        let active_badge = (is_linux && active_cap.is_some()).then(|| {
            let text: SharedString = if limiter_str == "auto" {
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
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t("settings.field.enable_dxvk_fps_limit.label")),
                            )
                            .child(info_tip(
                                "fr-limit-tip",
                                t("settings.field.enable_dxvk_fps_limit.tip"),
                            ))
                            .children(active_badge),
                    )
                    .children(reset_btn),
            )
            .child(cap_pills)
            .when_some(display_hint, |col, hint| col.child(muted(hint, cx)));

        let mut card = group_panel(cx)
            .debug_selector(|| "frame-rate-unified-card".into())
            .when(any_changed_default, |d| {
                d.bg(warning.opacity(0.08))
                    .border_color(warning.opacity(0.55))
            })
            .child(cap_row);

        if !is_linux {
            return card;
        }

        // Row 2: Linux limiter selector (when FPS cap is active) + contextual Frame pacing.
        if active_cap.is_some() {
            let limiter_choice = capsule_choice(
                [
                    ("auto", t("settings.option.fps_limiter.auto")),
                    ("gamescope", SharedString::new_static("gamescope")),
                    ("mangohud", SharedString::new_static("MangoHud")),
                    ("dxvk", SharedString::new_static("DXVK")),
                ]
                .into_iter()
                .map(|(val, label)| SegmentedOption {
                    id: ElementId::Name(format!("fr-limiter-{val}").into()),
                    debug_id: format!("fr-limiter-{val}"),
                    label,
                    tooltip: None,
                    selected: limiter_str == val,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.write("iroriFpsLimiter", Value::String(val.into()), window, cx);
                    })),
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
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(muted_fg)
                                    .child(t("settings.hud.fps_limit_method.pacing")),
                            )
                            .child(info_tip(
                                "fr-pacing-tip",
                                t("settings.hud.fps_limit_method.help"),
                            )),
                    )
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
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(muted_fg)
                                        .child(t("settings.field.fps_limiter.label")),
                                )
                                .child(info_tip(
                                    "fr-limiter-tip",
                                    t("settings.field.fps_limiter.help"),
                                )),
                        )
                        .child(limiter_choice),
                )
                .children(pacing_col);

            card = card.child(div().border_t_1().border_color(border).child(limiter_row));
        }

        // Row 3: Contextual Unfocused FPS (-o) when Gamescope is enabled.
        if gamescope_on {
            let nf_str = self
                .value("gamescope.fpsLimiterNoFocus")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string();
            let active_nf = irori_runtime::frame_limit::parse_fps(&nf_str);
            let mut nf_pills = h_flex().flex_wrap().items_center().gap_1p5().child(
                pill_button(
                    "fr-nofocus-off",
                    t("settings.hud.fps_limit.off"),
                    active_nf.is_none(),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.write(
                        "gamescope.fpsLimiterNoFocus",
                        Value::String(String::new()),
                        window,
                        cx,
                    );
                })),
            );
            for cap in UNFOCUSED_CHIPS {
                let label: SharedString = cap.to_string().into();
                nf_pills = nf_pills.child(
                    pill_button(
                        ElementId::Name(format!("fr-nofocus-{cap}").into()),
                        label,
                        active_nf == Some(cap),
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.write(
                            "gamescope.fpsLimiterNoFocus",
                            Value::String(cap.to_string()),
                            window,
                            cx,
                        );
                    })),
                );
            }
            if let Some(nf_input) = self.texts.get("gamescope.fpsLimiterNoFocus") {
                nf_pills = nf_pills.child(
                    Input::new(nf_input)
                        .id("fr-nofocus-custom")
                        .small()
                        .w_20()
                        .aria_label(t("settings.field.gamescope_fps_limiter_no_focus.label")),
                );
            }

            let nf_row = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("settings.field.gamescope_fps_limiter_no_focus.label")),
                        )
                        .child(info_tip(
                            "fr-nofocus-tip",
                            t("settings.field.gamescope_fps_limiter_no_focus.tip"),
                        )),
                )
                .child(nf_pills);

            card = card.child(div().border_t_1().border_color(border).child(nf_row));
        }

        // Row 4: VSync (Linux, via MangoHud vsync/gl_vsync).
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
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t("settings.hud.vsync.label")),
                    )
                    .child(info_tip("fr-vsync-tip", t("settings.hud.vsync.help"))),
            )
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
}
