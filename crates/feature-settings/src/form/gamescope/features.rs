//! Right column of the Gamescope Studio: Display features (HDR, VRR, cursor
//! lock), Frame pacing (active FPS cap + Match VRR + unfocused limit), and
//! collapsible Advanced disclosure (Expose Wayland, Steam integration, Extra flags).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, rems,
};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::components::divided_stack;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::displays::{CapabilityTone, hdr_badge, vrr_badge};
use crate::form::SettingsForm;
use crate::widgets::{
    capsule_input_shell, disclosure_row, group_header, group_panel, label_with_tooltip, muted,
    neutral_pill_tag, semantic_pill_tag,
};

struct GamescopeSwitch {
    path: &'static str,
    switch_id: &'static str,
    label_key: &'static str,
    tip_key: &'static str,
    checked: bool,
    badge: Option<AnyElement>,
}

impl SettingsForm {
    fn gamescope_switch_row(&self, spec: GamescopeSwitch, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let path = spec.path;
        let label = label_with_tooltip(
            t(spec.label_key),
            Some((path.into(), t(spec.tip_key))),
            muted_fg,
        );
        let leading = match spec.badge {
            Some(pill) => v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(label)
                .child(h_flex().child(pill))
                .into_any_element(),
            None => label,
        };
        h_flex()
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .items_center()
            .justify_between()
            .child(leading)
            .child(
                Switch::new(spec.switch_id)
                    .checked(spec.checked)
                    .on_click(cx.listener(move |this, on: &bool, window, cx| {
                        this.write(path, Value::Bool(*on), window, cx);
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_gamescope_features_column(
        &self,
        gs: &GamescopeSettings,
        active_display: Option<&Display>,
        _border: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let hdr_pill = active_display.and_then(hdr_badge).map(|(label, tone)| {
            let color = match tone {
                CapabilityTone::Active => theme.success,
                CapabilityTone::Capable => theme.warning,
                CapabilityTone::Muted => theme.muted_foreground,
            };
            semantic_pill_tag(label, color, cx).into_any_element()
        });
        let vrr_pill = active_display.and_then(vrr_badge).map(|(label, tone)| {
            let color = match tone {
                CapabilityTone::Active => theme.success,
                CapabilityTone::Capable => theme.info,
                CapabilityTone::Muted => theme.muted_foreground,
            };
            semantic_pill_tag(label, color, cx).into_any_element()
        });

        let features_card = group_panel(cx).child(divided_stack(
            vec![
                self.gamescope_switch_row(
                    GamescopeSwitch {
                        path: "gamescope.enableHdr",
                        switch_id: "gs-hdr-switch",
                        label_key: "settings.field.gamescope_enable_hdr.label",
                        tip_key: "settings.field.gamescope_enable_hdr.help",
                        checked: gs.enable_hdr,
                        badge: hdr_pill,
                    },
                    cx,
                ),
                self.gamescope_switch_row(
                    GamescopeSwitch {
                        path: "gamescope.enableAdaptiveSync",
                        switch_id: "gs-vrr-switch",
                        label_key: "settings.field.gamescope_adaptive_sync.label",
                        tip_key: "settings.field.gamescope_adaptive_sync.tip",
                        checked: gs.enable_adaptive_sync,
                        badge: vrr_pill,
                    },
                    cx,
                ),
                self.gamescope_switch_row(
                    GamescopeSwitch {
                        path: "gamescope.enableForceGrabCursor",
                        switch_id: "gs-grab-switch",
                        label_key: "settings.field.gamescope_enable_force_grab_cursor.label",
                        tip_key: "settings.field.gamescope_enable_force_grab_cursor.tip",
                        checked: gs.enable_force_grab_cursor,
                        badge: None,
                    },
                    cx,
                ),
            ],
            cx,
        ));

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

        let pacing_card = group_panel(cx).child(divided_stack(
            vec![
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
                    .when_some(vrr_chip, |col, chip| col.child(h_flex().child(chip)))
                    .into_any_element(),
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
                                t("settings.field.gamescope_fps_limiter_no_focus.label"),
                                Some((
                                    "gamescope.fpsLimiterNoFocus".into(),
                                    t("settings.field.gamescope_fps_limiter_no_focus.tip"),
                                )),
                                cx.theme().muted_foreground,
                            ))
                            .children(unfocused_input),
                    )
                    .child(unfocused_chips)
                    .into_any_element(),
            ],
            cx,
        ));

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

        let mut adv_rows = vec![disclosure_row(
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
        )];
        if expanded {
            adv_rows.push(self.gamescope_switch_row(
                GamescopeSwitch {
                    path: "gamescope.exposeWayland",
                    switch_id: "gs-wayland-switch",
                    label_key: "settings.field.gamescope_expose_wayland.label",
                    tip_key: "settings.field.gamescope_expose_wayland.tip",
                    checked: gs.expose_wayland,
                    badge: None,
                },
                cx,
            ));
            adv_rows.push(self.gamescope_switch_row(
                GamescopeSwitch {
                    path: "gamescope.steamIntegration",
                    switch_id: "gs-steam-switch",
                    label_key: "settings.field.gamescope_steam_integration.label",
                    tip_key: "settings.field.gamescope_steam_integration.tip",
                    checked: gs.steam_integration,
                    badge: None,
                },
                cx,
            ));
            adv_rows.push(
                v_flex()
                    .w_full()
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
                    .children(extra_input)
                    .into_any_element(),
            );
        }
        let adv_card = group_panel(cx).child(divided_stack(adv_rows, cx));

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
