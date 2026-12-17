//! Right column of the Gamescope Studio: Display features (HDR, VRR, cursor
//! lock), Frame pacing (active FPS cap + Match VRR + unfocused limit), and
//! collapsible Advanced disclosure (Expose Wayland, Steam integration, Extra flags).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, rems,
};
use irori_core::settings::GamescopeSettings;
use irori_services::displays::Display;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use serde_json::Value;

use crate::displays::{CapabilityTone, hdr_badge, vrr_badge};
use crate::form::SettingsForm;
use crate::form::render::{divided_card, titled_section};
use crate::widgets::{
    capsule_input_shell, disclosure_row, muted, neutral_pill_tag, semantic_pill_tag,
};

use super::gs_label;

impl SettingsForm {
    fn gamescope_switch_row(
        &self,
        keys: (&'static str, &'static str, &'static str, &'static str),
        checked: bool,
        badge: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (path, switch_id, label_key, tip_key) = keys;
        let label = gs_label(path, label_key, tip_key, cx);
        let leading = match badge {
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
                Switch::new(switch_id)
                    .checked(checked)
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
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let cap_pill = |badge: Option<(SharedString, CapabilityTone)>,
                        capable_color: Hsla,
                        cx: &gpui_kit::App| {
            badge.map(|(label, tone)| {
                let color = match tone {
                    CapabilityTone::Active => c.success,
                    CapabilityTone::Capable => capable_color,
                    CapabilityTone::Muted => c.muted,
                };
                semantic_pill_tag(label, color, cx).into_any_element()
            })
        };
        let hdr_pill = cap_pill(active_display.and_then(hdr_badge), c.warning, cx);
        let vrr_pill = cap_pill(active_display.and_then(vrr_badge), c.info, cx);

        let features_section = titled_section(
            t("settings.gamescope.group_features"),
            true,
            vec![
                self.gamescope_switch_row(
                    (
                        "gamescope.enableHdr",
                        "gs-hdr-switch",
                        "settings.field.gamescope_enable_hdr.label",
                        "settings.field.gamescope_enable_hdr.help",
                    ),
                    gs.enable_hdr,
                    hdr_pill,
                    cx,
                ),
                self.gamescope_switch_row(
                    (
                        "gamescope.enableAdaptiveSync",
                        "gs-vrr-switch",
                        "settings.field.gamescope_adaptive_sync.label",
                        "settings.field.gamescope_adaptive_sync.tip",
                    ),
                    gs.enable_adaptive_sync,
                    vrr_pill,
                    cx,
                ),
                self.gamescope_switch_row(
                    (
                        "gamescope.enableForceGrabCursor",
                        "gs-grab-switch",
                        "settings.field.gamescope_enable_force_grab_cursor.label",
                        "settings.field.gamescope_enable_force_grab_cursor.tip",
                    ),
                    gs.enable_force_grab_cursor,
                    None,
                    cx,
                ),
            ],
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
        let vrr_chip = gs
            .enable_adaptive_sync
            .then(|| {
                active_display
                    .and_then(|d| d.current)
                    .and_then(|m| m.refresh_mhz)
                    .map(|mhz| (mhz + 500) / 1000)
                    .filter(|&hz| hz >= 48)
                    .map(crate::form::frame_rate::vrr_fps_cap)
            })
            .flatten()
            .map(|target| {
                self.gamescope_chip(
                    "gs-match-vrr".into(),
                    t_args(
                        "settings.gamescope.match_vrr",
                        &[("fps", &target.to_string())],
                    ),
                    active_cap == Some(target),
                    move |this, window, cx| this.apply_fps_cap(Some(target), window, cx),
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
                let v = val.to_string();
                self.gamescope_chip(
                    format!("gs-idle-{slug}"),
                    label,
                    gs.fps_limiter_no_focus == val,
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

        let pacing_section = titled_section(
            t("settings.gamescope.group_pacing"),
            true,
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
                                    .child(gs_label(
                                        "gamescope.fpsCapHint",
                                        "settings.gamescope.active_fps_label",
                                        "settings.gamescope.active_fps_tip",
                                        cx,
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
                            .child(gs_label(
                                "gamescope.fpsLimiterNoFocus",
                                "settings.field.gamescope_fps_limiter_no_focus.label",
                                "settings.field.gamescope_fps_limiter_no_focus.tip",
                                cx,
                            ))
                            .children(unfocused_input),
                    )
                    .child(unfocused_chips)
                    .into_any_element(),
            ],
        );

        // Collapsible Advanced disclosure (Expose Wayland, Steam integration, Extra flags).
        let adv_active = usize::from(gs.expose_wayland)
            + usize::from(gs.steam_integration)
            + usize::from(!gs.additional_options.is_empty());
        let expanded = self.gamescope_advanced_expanded;
        let mut adv_rows = vec![disclosure_row(
            "gs-advanced-disclosure",
            Some(IconName::SlidersHorizontal),
            t("settings.page.advanced"),
            (adv_active > 0).then(|| SharedString::from(adv_active.to_string())),
            expanded,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.gamescope_advanced_expanded = !expanded;
                cx.notify();
            }),
        )];
        if expanded {
            adv_rows.push(self.gamescope_switch_row(
                (
                    "gamescope.exposeWayland",
                    "gs-wayland-switch",
                    "settings.field.gamescope_expose_wayland.label",
                    "settings.field.gamescope_expose_wayland.tip",
                ),
                gs.expose_wayland,
                None,
                cx,
            ));
            adv_rows.push(self.gamescope_switch_row(
                (
                    "gamescope.steamIntegration",
                    "gs-steam-switch",
                    "settings.field.gamescope_steam_integration.label",
                    "settings.field.gamescope_steam_integration.tip",
                ),
                gs.steam_integration,
                None,
                cx,
            ));
            let extra_input = self.texts.get("gamescope.additionalOptions").map(|state| {
                capsule_input_shell(cx)
                    .w_full()
                    .child(Input::new(state).appearance(false))
            });
            adv_rows.push(
                v_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .child(gs_label(
                        "gamescope.additionalOptions",
                        "settings.field.gamescope_additional_options.label",
                        "settings.field.gamescope_additional_options.tip",
                        cx,
                    ))
                    .children(extra_input)
                    .into_any_element(),
            );
        }

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(features_section)
            .child(pacing_section)
            .child(divided_card(adv_rows, cx))
    }
}
