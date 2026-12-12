//! Right column of the Gamescope Studio: Display features (HDR, VRR, cursor
//! lock), Frame pacing (active FPS cap + Match VRR + unfocused limit), and
//! collapsible Advanced disclosure (Expose Wayland, Steam integration, Extra flags).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, Div, Hsla, ParentElement as _, SharedString, Styled as _, rems};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::displays::{CapabilityTone, hdr_badge, vrr_badge};
use crate::form::SettingsForm;
use crate::widgets::{
    capsule_input_shell, disclosure_row, group_header, group_panel, label_with_tooltip, muted,
    neutral_pill_tag, semantic_pill_tag,
};

impl SettingsForm {
    pub(super) fn render_gamescope_features_column(
        &self,
        gs: &GamescopeSettings,
        active_display: Option<&Display>,
        border: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let hdr_pill = active_display.and_then(hdr_badge).map(|(label, tone)| {
            let color = match tone {
                CapabilityTone::Active => theme.success,
                CapabilityTone::Capable => theme.warning,
                CapabilityTone::Muted => theme.muted_foreground,
            };
            semantic_pill_tag(label, color, cx)
        });
        let vrr_pill = active_display.and_then(vrr_badge).map(|(label, tone)| {
            let color = match tone {
                CapabilityTone::Active => theme.success,
                CapabilityTone::Capable => theme.info,
                CapabilityTone::Muted => theme.muted_foreground,
            };
            semantic_pill_tag(label, color, cx)
        });

        let features_card = group_panel(cx)
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(label_with_tooltip(
                                t("settings.field.gamescope_enable_hdr.label"),
                                Some((
                                    "gamescope.enableHdr".into(),
                                    t("settings.field.gamescope_enable_hdr.help"),
                                )),
                                cx.theme().muted_foreground,
                            ))
                            .when_some(hdr_pill, |col, pill| col.child(h_flex().child(pill))),
                    )
                    .child(
                        Switch::new("gs-hdr-switch")
                            .checked(gs.enable_hdr)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.write(
                                    "gamescope.enableHdr",
                                    Value::Bool(*checked),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(label_with_tooltip(
                                t("settings.field.gamescope_adaptive_sync.label"),
                                Some((
                                    "gamescope.enableAdaptiveSync".into(),
                                    t("settings.field.gamescope_adaptive_sync.tip"),
                                )),
                                cx.theme().muted_foreground,
                            ))
                            .when_some(vrr_pill, |col, pill| col.child(h_flex().child(pill))),
                    )
                    .child(
                        Switch::new("gs-vrr-switch")
                            .checked(gs.enable_adaptive_sync)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.write(
                                    "gamescope.enableAdaptiveSync",
                                    Value::Bool(*checked),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .px_4()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(label_with_tooltip(
                        t("settings.field.gamescope_enable_force_grab_cursor.label"),
                        Some((
                            "gamescope.enableForceGrabCursor".into(),
                            t("settings.field.gamescope_enable_force_grab_cursor.tip"),
                        )),
                        cx.theme().muted_foreground,
                    ))
                    .child(
                        Switch::new("gs-grab-switch")
                            .checked(gs.enable_force_grab_cursor)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.write(
                                    "gamescope.enableForceGrabCursor",
                                    Value::Bool(*checked),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );

        // Frame pacing card: Active FPS limit (+ Match VRR chip) + Unfocused limit.
        let active_cap = self
            .bool_value("enableDXVKFpsLimit")
            .then(|| self.string_value("DXVKFpsCap").parse::<u32>().ok())
            .flatten();
        let active_fps_label = match active_cap {
            Some(fps) => format!("{fps} FPS").into(),
            None => t("settings.gamescope.fps_uncapped"),
        };
        let vrr_target_fps = gs
            .enable_adaptive_sync
            .then(|| {
                active_display
                    .and_then(|d| d.current)
                    .and_then(|m| m.refresh_mhz)
                    .map(|mhz| (mhz + 500) / 1000)
                    .filter(|&hz| hz >= 48)
                    .map(crate::form::frame_rate::vrr_fps_cap)
            })
            .flatten();
        let vrr_chip = vrr_target_fps.map(|target| {
            let active = active_cap == Some(target);
            self.gamescope_chip(
                "gs-match-vrr".into(),
                t_args(
                    "settings.gamescope.match_vrr",
                    &[("fps", &target.to_string())],
                ),
                active,
                move |this, window, cx| {
                    this.apply_fps_cap(Some(target), window, cx);
                },
                cx,
            )
        });

        let unfocused_input = self.texts.get("gamescope.fpsLimiterNoFocus").map(|state| {
            capsule_input_shell(cx)
                .w(rems(5.5))
                .child(Input::new(state).appearance(false))
        });
        let unfocused_chips = h_flex().flex_wrap().gap_1p5().children(
            [
                ("off", t("settings.gamescope.off"), ""),
                ("15", "15".into(), "15"),
                ("30", "30".into(), "30"),
                ("60", "60".into(), "60"),
            ]
            .into_iter()
            .map(|(slug, label, val)| {
                let active = gs.fps_limiter_no_focus == val;
                let v = val.to_string();
                self.gamescope_chip(
                    format!("gs-idle-{slug}"),
                    label,
                    active,
                    move |this, window, cx| {
                        this.write(
                            "gamescope.fpsLimiterNoFocus",
                            Value::String(v.clone()),
                            window,
                            cx,
                        );
                    },
                    cx,
                )
            }),
        );

        let pacing_card = group_panel(cx)
            .child(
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
                            .child(
                                v_flex()
                                    .child(label_with_tooltip(
                                        t("settings.gamescope.active_fps_label"),
                                        Some((
                                            "gamescope.fpsCapHint".into(),
                                            t("settings.gamescope.active_fps_tip"),
                                        )),
                                        cx.theme().muted_foreground,
                                    ))
                                    .child(
                                        muted(t("settings.gamescope.managed_in_frame_rate"), cx)
                                            .text_xs(),
                                    ),
                            )
                            .child(neutral_pill_tag(active_fps_label, cx)),
                    )
                    .when_some(vrr_chip, |col, chip| col.child(h_flex().child(chip))),
            )
            .child(
                v_flex()
                    .w_full()
                    .border_t_1()
                    .border_color(border)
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
                                t("settings.field.gamescope_fps_limiter_no_focus.label"),
                                Some((
                                    "gamescope.fpsLimiterNoFocus".into(),
                                    t("settings.field.gamescope_fps_limiter_no_focus.tip"),
                                )),
                                cx.theme().muted_foreground,
                            ))
                            .children(unfocused_input),
                    )
                    .child(unfocused_chips),
            );

        // Collapsible Advanced disclosure (Expose Wayland, Steam integration, Extra flags).
        let adv_active = usize::from(gs.expose_wayland)
            + usize::from(gs.steam_integration)
            + usize::from(!gs.additional_options.is_empty());
        let adv_badge = (adv_active > 0).then(|| SharedString::from(adv_active.to_string()));
        let expanded = self.gamescope_advanced_expanded;
        let extra_input = self.texts.get("gamescope.additionalOptions").map(|state| {
            capsule_input_shell(cx)
                .w_full()
                .child(Input::new(state).appearance(false))
        });

        let mut adv_card = group_panel(cx).child(disclosure_row(
            "gs-advanced-disclosure",
            Some(IconName::SlidersHorizontal),
            t("settings.page.advanced"),
            adv_badge,
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.gamescope_advanced_expanded = !expanded;
                cx.notify();
            }),
        ));
        if expanded {
            adv_card = adv_card
                .child(
                    h_flex()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .px_4()
                        .py_3()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .child(label_with_tooltip(
                            t("settings.field.gamescope_expose_wayland.label"),
                            Some((
                                "gamescope.exposeWayland".into(),
                                t("settings.field.gamescope_expose_wayland.tip"),
                            )),
                            cx.theme().muted_foreground,
                        ))
                        .child(
                            Switch::new("gs-wayland-switch")
                                .checked(gs.expose_wayland)
                                .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                    this.write(
                                        "gamescope.exposeWayland",
                                        Value::Bool(*checked),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .px_4()
                        .py_3()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .child(label_with_tooltip(
                            t("settings.field.gamescope_steam_integration.label"),
                            Some((
                                "gamescope.steamIntegration".into(),
                                t("settings.field.gamescope_steam_integration.tip"),
                            )),
                            cx.theme().muted_foreground,
                        ))
                        .child(
                            Switch::new("gs-steam-switch")
                                .checked(gs.steam_integration)
                                .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                    this.write(
                                        "gamescope.steamIntegration",
                                        Value::Bool(*checked),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .px_4()
                        .py_3()
                        .gap_2()
                        .child(label_with_tooltip(
                            t("settings.field.gamescope_additional_options.label"),
                            Some((
                                "gamescope.additionalOptions".into(),
                                t("settings.field.gamescope_additional_options.tip"),
                            )),
                            cx.theme().muted_foreground,
                        ))
                        .children(extra_input),
                );
        }

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(group_header(
                        t("settings.gamescope.group_features"),
                        None,
                        true,
                        cx,
                    ))
                    .child(features_card),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(group_header(
                        t("settings.gamescope.group_pacing"),
                        None,
                        true,
                        cx,
                    ))
                    .child(pacing_card),
            )
            .child(adv_card)
    }
}
