//! Left column of the Gamescope Studio: target display, window mode,
//! paired output/game resolutions with dynamic scale chips, upscaling
//! filter, and explicit sharpness scale (`0 = Sharpest .. 20 = Softest`).

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Size, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, IntoElement as _, ParentElement as _, SharedString,
    Styled as _,
};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::form::SettingsForm;
use crate::form::render::{capsule_btn, titled_section};
use crate::widgets::{SegmentedOption, capsule_choice, neutral_pill_tag};

use super::{gs_label, parse_dim};

fn sharpness_descriptor(value: u8) -> SharedString {
    match value {
        0..=2 => t("settings.gamescope.sharp_sharpest"),
        3..=7 => t("settings.gamescope.sharp_sharp"),
        8..=13 => t("settings.gamescope.sharp_balanced"),
        14..=18 => t("settings.gamescope.sharp_soft"),
        _ => t("settings.gamescope.sharp_softest"),
    }
}

fn stacked_row(label: AnyElement, body: AnyElement) -> AnyElement {
    v_flex()
        .w_full()
        .px_4()
        .py_3()
        .gap_2()
        .child(label)
        .child(body)
        .into_any_element()
}

fn split_header(label: AnyElement, right: AnyElement) -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(label)
        .child(right)
        .into_any_element()
}

impl SettingsForm {
    pub(super) fn render_gamescope_scaling_column(
        &self,
        gs: &GamescopeSettings,
        active_display: Option<&Display>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut rows: Vec<AnyElement> = Vec::new();

        // Target display (--prefer-output): shown only on multi-monitor setups (or when set).
        let enabled_displays: Vec<&Display> = self
            .displays
            .as_deref()
            .map(|r| {
                r.displays
                    .iter()
                    .filter(|d| d.enabled && !d.connector.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if enabled_displays.len() > 1 || !gs.prefer_output.is_empty() {
            let mut opts: Vec<SegmentedOption> = vec![SegmentedOption {
                id: ElementId::Name("gs-out-auto".into()),
                debug_id: "gs-out-auto".into(),
                label: t("settings.gamescope.auto_short"),
                tooltip: None,
                selected: gs.prefer_output.is_empty(),
                on_click: Box::new(cx.listener(|this, _, window, cx| {
                    this.write(
                        "gamescope.preferOutput",
                        Value::String(String::new()),
                        window,
                        cx,
                    );
                })),
            }];
            for (ix, disp) in enabled_displays.iter().enumerate() {
                let conn = disp.connector.clone();
                let label: SharedString = match disp.name.as_deref() {
                    Some(name) if !name.is_empty() => format!("{name} ({conn})").into(),
                    _ => conn.clone().into(),
                };
                let id_str = format!("gs-out-{ix}");
                opts.push(SegmentedOption {
                    id: ElementId::Name(id_str.clone().into()),
                    debug_id: id_str,
                    label,
                    tooltip: None,
                    selected: gs.prefer_output.eq_ignore_ascii_case(&conn),
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.write(
                            "gamescope.preferOutput",
                            Value::String(conn.clone()),
                            window,
                            cx,
                        );
                    })),
                });
            }
            rows.push(stacked_row(
                gs_label(
                    "gamescope.preferOutput",
                    "settings.field.gamescope_prefer_output.label",
                    "settings.field.gamescope_prefer_output.tip",
                    cx,
                ),
                h_flex()
                    .w_full()
                    .child(capsule_choice(opts, false, cx))
                    .into_any_element(),
            ));
        }

        // Window mode segmented rail.
        let win_rail = self.write_str_rail(
            "gs-win",
            "gamescope.windowType",
            &gs.window_type,
            [
                (
                    "fullscreen".into(),
                    t("settings.option.window_type.fullscreen"),
                    None,
                    false,
                ),
                (
                    "borderless".into(),
                    t("settings.option.window_type.borderless"),
                    None,
                    false,
                ),
                (
                    "windowed".into(),
                    t("settings.option.window_type.windowed"),
                    None,
                    false,
                ),
            ],
            false,
            cx,
        );
        rows.push(stacked_row(
            gs_label(
                "gamescope.windowType",
                "settings.field.gamescope_window_type.label",
                "settings.field.gamescope_window_type.tip",
                cx,
            ),
            h_flex().w_full().child(win_rail).into_any_element(),
        ));

        // Output resolution paired inputs + Match display / common presets.
        let mut out_presets: Vec<(&'static str, SharedString, String, String)> = Vec::new();
        if let Some(d) = active_display
            && let Some(m) = d.current
            && m.width >= 640
            && m.height >= 480
        {
            let lbl = d.label();
            let chip_lbl = if lbl.is_empty() {
                format!("{}×{}", m.width, m.height).into()
            } else {
                t_args("settings.gamescope.match_display", &[("display", &lbl)])
            };
            out_presets.push((
                "native",
                chip_lbl,
                m.width.to_string(),
                m.height.to_string(),
            ));
        }
        for (slug, lbl, w, h) in [
            ("1440p", "1440p", "2560", "1440"),
            ("1080p", "1080p", "1920", "1080"),
            ("4k", "4K", "3840", "2160"),
        ] {
            if !out_presets.iter().any(|(_, _, pw, ph)| pw == w && ph == h) {
                out_presets.push((slug, lbl.into(), w.into(), h.into()));
            }
        }
        let out_chips = h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(out_presets.into_iter().map(|(slug, label, w, h)| {
                let active = gs.upscale_width == w && gs.upscale_height == h;
                self.gamescope_chip(
                    format!("gs-outres-{slug}"),
                    label,
                    active,
                    move |this, window, cx| {
                        this.write(
                            "gamescope.upscaleWidth",
                            Value::String(w.clone()),
                            window,
                            cx,
                        );
                        this.write(
                            "gamescope.upscaleHeight",
                            Value::String(h.clone()),
                            window,
                            cx,
                        );
                    },
                    cx,
                )
            }));
        rows.push(stacked_row(
            split_header(
                gs_label(
                    "gamescope.upscaleWidth",
                    "settings.pair.output_resolution",
                    "settings.pair.output_resolution.tip",
                    cx,
                ),
                self.render_res_pair("gamescope.upscaleWidth", "gamescope.upscaleHeight", cx)
                    .into_any_element(),
            ),
            out_chips.into_any_element(),
        ));

        // Upscaling toggle.
        rows.push(
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .items_center()
                .justify_between()
                .child(gs_label(
                    "gamescope.enableUpscaling",
                    "settings.field.gamescope_enable_upscaling.label",
                    "settings.field.gamescope_enable_upscaling.tip",
                    cx,
                ))
                .child(
                    Switch::new("gs-upscale-switch")
                        .checked(gs.enable_upscaling)
                        .on_click(cx.listener(|this, checked: &bool, window, cx| {
                            this.write(
                                "gamescope.enableUpscaling",
                                Value::Bool(*checked),
                                window,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
        );

        if gs.enable_upscaling {
            let method_rail = self.write_str_rail(
                "gs-method",
                "gamescope.upscaleMethod",
                &gs.upscale_method,
                [
                    ("fsr".into(), "FSR".into(), None, false),
                    ("nis".into(), "NIS".into(), None, false),
                    ("integer".into(), "Integer".into(), None, false),
                    ("stretch".into(), "Stretch".into(), None, false),
                ],
                false,
                cx,
            );
            rows.push(stacked_row(
                gs_label(
                    "gamescope.upscaleMethod",
                    "settings.field.gamescope_upscale_method.label",
                    "settings.field.gamescope_upscale_method.tip",
                    cx,
                ),
                h_flex().w_full().child(method_rail).into_any_element(),
            ));

            // Game render resolution + dynamic scale-factor chips computed from Output.
            let base_w = parse_dim(&gs.upscale_width)
                .or_else(|| active_display.and_then(|d| d.current).map(|m| m.width))
                .unwrap_or(1920);
            let base_h = parse_dim(&gs.upscale_height)
                .or_else(|| active_display.and_then(|d| d.current).map(|m| m.height))
                .unwrap_or(1080);
            let scale_res = |f: f32| {
                let w = ((base_w as f32 * f / 2.0).round() as u32 * 2).max(640);
                let h = ((base_h as f32 * f / 2.0).round() as u32 * 2).max(360);
                (w.to_string(), h.to_string())
            };
            let ((q_w, q_h), (b_w, b_h), (p_w, p_h)) =
                (scale_res(0.77), scale_res(0.67), scale_res(0.59));
            let game_chips = h_flex().flex_wrap().gap_1p5().children(
                [
                    ("q", t("settings.gamescope.scale_quality"), q_w, q_h),
                    ("b", t("settings.gamescope.scale_balanced"), b_w, b_h),
                    ("p", t("settings.gamescope.scale_perf"), p_w, p_h),
                    ("720p", "720p".into(), "1280".into(), "720".into()),
                ]
                .into_iter()
                .map(|(slug, label, w, h)| {
                    let active = gs.game_width == w && gs.game_height == h;
                    self.gamescope_chip(
                        format!("gs-gameres-{slug}"),
                        label,
                        active,
                        move |this, window, cx| {
                            this.write("gamescope.gameWidth", Value::String(w.clone()), window, cx);
                            this.write(
                                "gamescope.gameHeight",
                                Value::String(h.clone()),
                                window,
                                cx,
                            );
                        },
                        cx,
                    )
                }),
            );
            rows.push(stacked_row(
                split_header(
                    gs_label(
                        "gamescope.gameWidth",
                        "settings.pair.game_resolution",
                        "settings.pair.game_resolution.tip",
                        cx,
                    ),
                    self.render_res_pair("gamescope.gameWidth", "gamescope.gameHeight", cx)
                        .into_any_element(),
                ),
                game_chips.into_any_element(),
            ));

            if matches!(gs.upscale_method.as_str(), "fsr" | "nis") {
                rows.push(self.render_sharpness_row(gs, cx));
            }
        }

        titled_section(t("settings.gamescope.group_scaling"), true, rows)
    }

    fn render_sharpness_row(&self, gs: &GamescopeSettings, cx: &mut Context<Self>) -> AnyElement {
        let parsed = gs.sharpness.trim().parse::<u8>().ok().map(|v| v.min(20));
        let val_label: SharedString = match parsed {
            Some(v) => format!("{v} · {}", sharpness_descriptor(v)).into(),
            None => t("settings.gamescope.sharp_default"),
        };
        let step_btn = |id: &'static str,
                        icon: IconName,
                        tip: &'static str,
                        target: u8,
                        cx: &Context<Self>| {
            let mut btn = capsule_btn(
                id,
                CapsuleBtnVariant::Outline,
                Size::XSmall,
                Some(icon),
                None,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.write(
                        "gamescope.sharpness",
                        Value::String(target.to_string()),
                        window,
                        cx,
                    );
                })),
            );
            btn.tooltip = Some(t(tip));
            btn
        };
        let chips = h_flex().flex_wrap().gap_1p5().children(
            [
                ("auto", t("settings.gamescope.sharp_default"), ""),
                ("0", t("settings.gamescope.chip_sharpest"), "0"),
                ("5", t("settings.gamescope.chip_sharp"), "5"),
                ("10", t("settings.gamescope.chip_balanced"), "10"),
                ("15", t("settings.gamescope.chip_soft"), "15"),
                ("20", t("settings.gamescope.chip_softest"), "20"),
            ]
            .into_iter()
            .map(|(slug, label, val)| {
                let active = gs.sharpness.trim() == val;
                let v = val.to_string();
                self.gamescope_chip(
                    format!("gs-sharp-{slug}"),
                    label,
                    active,
                    move |this, window, cx| {
                        this.write("gamescope.sharpness", Value::String(v.clone()), window, cx);
                    },
                    cx,
                )
            }),
        );

        let stepper = h_flex()
            .items_center()
            .gap_1p5()
            .child(step_btn(
                "gs-sharp-dec",
                IconName::Minus,
                "settings.gamescope.sharp_sharpest",
                parsed.map(|v| v.saturating_sub(1)).unwrap_or(5),
                cx,
            ))
            .child(neutral_pill_tag(val_label, cx))
            .child(step_btn(
                "gs-sharp-inc",
                IconName::Plus,
                "settings.gamescope.sharp_softest",
                parsed.map(|v| (v + 1).min(20)).unwrap_or(5),
                cx,
            ));

        stacked_row(
            split_header(
                gs_label(
                    "gamescope.sharpness",
                    "settings.field.gamescope_sharpness.label",
                    "settings.field.gamescope_sharpness.tip",
                    cx,
                ),
                stepper.into_any_element(),
            ),
            chips.into_any_element(),
        )
    }
}
