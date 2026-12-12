//! Left column of the Gamescope Studio: target display, window mode,
//! paired output/game resolutions with dynamic scale chips, upscaling
//! filter, and explicit sharpness scale (`0 = Sharpest .. 20 = Softest`).

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, Div, ElementId, Hsla, ParentElement as _, SharedString, Styled as _, div};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_header, group_panel, label_with_tooltip,
    neutral_pill_tag,
};

use super::parse_dim;
use crate::form::SettingsForm;

fn sharpness_descriptor(value: u8) -> SharedString {
    match value {
        0..=2 => t("settings.gamescope.sharp_sharpest"),
        3..=7 => t("settings.gamescope.sharp_sharp"),
        8..=13 => t("settings.gamescope.sharp_balanced"),
        14..=18 => t("settings.gamescope.sharp_soft"),
        _ => t("settings.gamescope.sharp_softest"),
    }
}

impl SettingsForm {
    pub(super) fn render_gamescope_scaling_column(
        &self,
        gs: &GamescopeSettings,
        active_display: Option<&Display>,
        border: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut card = group_panel(cx);
        let mut row_ix = 0usize;
        let mut add_row = |card: Div, content: Div| {
            let ix = row_ix;
            row_ix += 1;
            card.child(
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(border))
                    .child(content),
            )
        };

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
                let selected = gs.prefer_output.eq_ignore_ascii_case(&conn);
                let id_str = format!("gs-out-{ix}");
                opts.push(SegmentedOption {
                    id: ElementId::Name(id_str.clone().into()),
                    debug_id: id_str,
                    label,
                    tooltip: None,
                    selected,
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
            card = add_row(
                card,
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.field.gamescope_prefer_output.label"),
                        Some((
                            "gamescope.preferOutput".into(),
                            t("settings.field.gamescope_prefer_output.tip"),
                        )),
                        cx.theme().muted_foreground,
                    ))
                    .child(h_flex().w_full().child(capsule_choice(opts, false, cx))),
            );
        }

        // Window mode segmented rail.
        let win_opts = [
            ("fullscreen", t("settings.option.window_type.fullscreen")),
            ("borderless", t("settings.option.window_type.borderless")),
            ("windowed", t("settings.option.window_type.windowed")),
        ]
        .into_iter()
        .map(|(val, label)| {
            let id_str = format!("gs-win-{val}");
            SegmentedOption {
                id: ElementId::Name(id_str.clone().into()),
                debug_id: id_str,
                label,
                tooltip: None,
                selected: gs.window_type == val,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.write(
                        "gamescope.windowType",
                        Value::String(val.into()),
                        window,
                        cx,
                    );
                })),
            }
        });
        card = add_row(
            card,
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .child(label_with_tooltip(
                    t("settings.field.gamescope_window_type.label"),
                    Some((
                        "gamescope.windowType".into(),
                        t("settings.field.gamescope_window_type.tip"),
                    )),
                    cx.theme().muted_foreground,
                ))
                .child(h_flex().w_full().child(capsule_choice(win_opts, false, cx))),
        );

        // Output resolution paired inputs + Match display / common presets.
        let out_inputs =
            self.render_res_pair("gamescope.upscaleWidth", "gamescope.upscaleHeight", cx);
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
        card = add_row(
            card,
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(label_with_tooltip(
                            t("settings.pair.output_resolution"),
                            Some((
                                "gamescope.upscaleWidth".into(),
                                t("settings.pair.output_resolution.tip"),
                            )),
                            cx.theme().muted_foreground,
                        ))
                        .child(out_inputs),
                )
                .child(out_chips),
        );

        // Upscaling toggle.
        card = add_row(
            card,
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .items_center()
                .justify_between()
                .child(label_with_tooltip(
                    t("settings.field.gamescope_enable_upscaling.label"),
                    Some((
                        "gamescope.enableUpscaling".into(),
                        t("settings.field.gamescope_enable_upscaling.tip"),
                    )),
                    cx.theme().muted_foreground,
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
                ),
        );

        if gs.enable_upscaling {
            let method_opts = [
                ("fsr", "FSR"),
                ("nis", "NIS"),
                ("integer", "Integer"),
                ("stretch", "Stretch"),
            ]
            .into_iter()
            .map(|(val, label)| {
                let id_str = format!("gs-method-{val}");
                SegmentedOption {
                    id: ElementId::Name(id_str.clone().into()),
                    debug_id: id_str,
                    label: label.into(),
                    tooltip: None,
                    selected: gs.upscale_method == val,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.write(
                            "gamescope.upscaleMethod",
                            Value::String(val.into()),
                            window,
                            cx,
                        );
                    })),
                }
            });
            card = add_row(
                card,
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.field.gamescope_upscale_method.label"),
                        Some((
                            "gamescope.upscaleMethod".into(),
                            t("settings.field.gamescope_upscale_method.tip"),
                        )),
                        cx.theme().muted_foreground,
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .child(capsule_choice(method_opts, false, cx)),
                    ),
            );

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
            let (q_w, q_h) = scale_res(0.77);
            let (b_w, b_h) = scale_res(0.67);
            let (p_w, p_h) = scale_res(0.59);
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
            let game_inputs =
                self.render_res_pair("gamescope.gameWidth", "gamescope.gameHeight", cx);
            card = add_row(
                card,
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(label_with_tooltip(
                                t("settings.pair.game_resolution"),
                                Some((
                                    "gamescope.gameWidth".into(),
                                    t("settings.pair.game_resolution.tip"),
                                )),
                                cx.theme().muted_foreground,
                            ))
                            .child(game_inputs),
                    )
                    .child(game_chips),
            );

            if matches!(gs.upscale_method.as_str(), "fsr" | "nis") {
                card = add_row(card, self.render_sharpness_row(gs, cx));
            }
        }

        v_flex()
            .w_full()
            .min_w_0()
            .child(group_header(
                t("settings.gamescope.group_scaling"),
                None,
                true,
                cx,
            ))
            .child(card)
    }

    fn render_sharpness_row(&self, gs: &GamescopeSettings, cx: &mut Context<Self>) -> Div {
        let parsed = gs.sharpness.trim().parse::<u8>().ok().map(|v| v.min(20));
        let val_label: SharedString = match parsed {
            Some(v) => format!("{v} · {}", sharpness_descriptor(v)).into(),
            None => t("settings.gamescope.sharp_default"),
        };
        let dec_target = parsed.map(|v| v.saturating_sub(1)).unwrap_or(5);
        let inc_target = parsed.map(|v| (v + 1).min(20)).unwrap_or(5);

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

        v_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.field.gamescope_sharpness.label"),
                        Some((
                            "gamescope.sharpness".into(),
                            t("settings.field.gamescope_sharpness.tip"),
                        )),
                        cx.theme().muted_foreground,
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("gs-sharp-dec")
                                    .outline()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Minus)
                                    .tooltip(t("settings.gamescope.sharp_sharpest"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.write(
                                            "gamescope.sharpness",
                                            Value::String(dec_target.to_string()),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(neutral_pill_tag(val_label, cx))
                            .child(
                                Button::new("gs-sharp-inc")
                                    .outline()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Plus)
                                    .tooltip(t("settings.gamescope.sharp_softest"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.write(
                                            "gamescope.sharpness",
                                            Value::String(inc_target.to_string()),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .child(chips)
    }
}
