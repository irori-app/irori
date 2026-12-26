//! Native Valve Steam Controller configuration panel inside
//! Settings -> Controller -> In games.
//!
//! Progressive disclosure: stays compact when disabled and no Steam Controller
//! is attached, and expands automatically when native mode is enabled or a
//! Steam Controller is connected. All persistence and HID probes dispatch off
//! the GPUI UI thread via `backend(cx).spawn_blocking_erased`.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, div,
};
use irori_services_media_tuning::MediaTuningServiceExt as _;
use irori_steam_controller::{
    ControllerMode, DesktopSwitchMode, GyroActivation, GyroTarget, PaddleBinding, PresetId,
    SteamControllerConfig, TrackpadMode,
};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::gamepad::{ControllerKind, SteamHidDiagnostic, SteamHidStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::settings_widgets::{label_with_tooltip, neutral_pill_tag, semantic_pill_tag};
use irori_ui::theme::UiColors;
use irori_ui::{backend, gamepad};

use super::{
    ButtonMapPanel, btn_ic, capsule_dropdown, menu_choice, panel_card, row_between, txt_xs,
    wrap_row,
};

fn save_sc_config_async(cfg: SteamControllerConfig, cx: &App) {
    let b = backend(cx);
    let worker = b.clone();
    drop(b.spawn_blocking_erased(Box::new(move || {
        if let Err(err) = worker.set_steam_controller_config(cfg) {
            tracing::warn!("saving Steam Controller config: {err:#}");
        }
    })));
}

fn labeled_control(label: SharedString, control: AnyElement, c: UiColors) -> AnyElement {
    wrap_row()
        .gap_1p5()
        .child(txt_xs(label, c.muted).font_medium())
        .child(control)
        .into_any_element()
}

fn preset_label(preset: PresetId) -> SharedString {
    match preset {
        PresetId::GamepadWithGyroMouse => {
            t("settings.controller_map.steam_controller.preset_gamepad_gyro")
        }
        PresetId::GamepadDualStick => {
            t("settings.controller_map.steam_controller.preset_dual_stick")
        }
        PresetId::ShooterTrackballGyro => {
            t("settings.controller_map.steam_controller.preset_shooter")
        }
        PresetId::DesktopMouse => t("settings.controller_map.steam_controller.preset_desktop"),
    }
}

fn desktop_mode_label(mode: DesktopSwitchMode) -> SharedString {
    match mode {
        DesktopSwitchMode::HardwareLizard => {
            t("settings.controller_map.steam_controller.desktop_lizard")
        }
        DesktopSwitchMode::VirtualTrackballMouse => {
            t("settings.controller_map.steam_controller.desktop_trackball")
        }
    }
}

fn trackpad_mode_label(mode: TrackpadMode) -> SharedString {
    match mode {
        TrackpadMode::Trackball => t("settings.controller_map.steam_controller.pad_trackball"),
        TrackpadMode::Mouse => t("settings.controller_map.steam_controller.pad_mouse"),
        TrackpadMode::JoystickMove => t("settings.controller_map.steam_controller.pad_stick_move"),
        TrackpadMode::JoystickCamera => t("settings.controller_map.steam_controller.pad_stick_cam"),
        TrackpadMode::ScrollWheel => t("settings.controller_map.steam_controller.pad_scroll"),
        TrackpadMode::DPad4 => t("settings.controller_map.steam_controller.pad_dpad4"),
        TrackpadMode::DPad8 => t("settings.controller_map.steam_controller.pad_dpad8"),
        TrackpadMode::Disabled => t("settings.controller_map.steam_controller.pad_off"),
    }
}

fn gyro_target_label(target: GyroTarget) -> SharedString {
    match target {
        GyroTarget::Off => t("settings.controller_map.steam_controller.gyro_off"),
        GyroTarget::RelativeMouse => t("settings.controller_map.steam_controller.gyro_mouse"),
        GyroTarget::RightStick => t("settings.controller_map.steam_controller.gyro_stick"),
        GyroTarget::DsuPassthrough => t("settings.controller_map.steam_controller.gyro_dsu"),
    }
}

fn gyro_activation_label(act: GyroActivation) -> SharedString {
    match act {
        GyroActivation::Off => t("settings.controller_map.steam_controller.gyro_act_off"),
        GyroActivation::RightPadTouch => {
            t("settings.controller_map.steam_controller.gyro_act_rpad")
        }
        GyroActivation::LeftTriggerSoftPull => {
            t("settings.controller_map.steam_controller.gyro_act_lt")
        }
        GyroActivation::RightTriggerSoftPull => {
            t("settings.controller_map.steam_controller.gyro_act_rt")
        }
        GyroActivation::LeftGrip => t("settings.controller_map.steam_controller.gyro_act_lgrip"),
        GyroActivation::RightGrip => t("settings.controller_map.steam_controller.gyro_act_rgrip"),
        GyroActivation::AlwaysOn => t("settings.controller_map.steam_controller.gyro_act_always"),
    }
}

fn paddle_binding_label(binding: PaddleBinding) -> SharedString {
    match binding {
        PaddleBinding::None => t("settings.controller_map.steam_controller.paddle_none"),
        PaddleBinding::South => SharedString::new_static("A"),
        PaddleBinding::East => SharedString::new_static("B"),
        PaddleBinding::West => SharedString::new_static("X"),
        PaddleBinding::North => SharedString::new_static("Y"),
        PaddleBinding::LeftShoulder => SharedString::new_static("LB"),
        PaddleBinding::RightShoulder => SharedString::new_static("RB"),
        PaddleBinding::LeftStickClick => SharedString::new_static("LS"),
        PaddleBinding::RightStickClick => SharedString::new_static("RS"),
        PaddleBinding::MouseLeft => t("settings.controller_map.steam_controller.paddle_mouse_left"),
        PaddleBinding::MouseRight => {
            t("settings.controller_map.steam_controller.paddle_mouse_right")
        }
        PaddleBinding::MouseMiddle => {
            t("settings.controller_map.steam_controller.paddle_mouse_middle")
        }
        PaddleBinding::ModeShift => t("settings.controller_map.steam_controller.paddle_mode_shift"),
    }
}

fn mode_badge_label(mode: ControllerMode) -> SharedString {
    match mode {
        ControllerMode::HardwareLizard => t("settings.controller_map.steam_controller.mode_lizard"),
        ControllerMode::DesktopVirtualMouse => {
            t("settings.controller_map.steam_controller.mode_virtual_mouse")
        }
        ControllerMode::InGame => t("settings.controller_map.steam_controller.mode_game"),
        ControllerMode::OverlayDiverted => {
            t("settings.controller_map.steam_controller.mode_overlay")
        }
    }
}

fn status_badge_text(status: &SteamHidStatus) -> SharedString {
    if status.connected_count > 0 {
        return t_args(
            "settings.controller_map.steam_controller.status_connected",
            &[("count", &status.connected_count.to_string())],
        );
    }
    match status.diagnostic {
        SteamHidDiagnostic::Ready => t("settings.controller_map.steam_controller.status_ready"),
        SteamHidDiagnostic::NoDevice => {
            t("settings.controller_map.steam_controller.status_no_device")
        }
        SteamHidDiagnostic::PermissionDenied { .. } => {
            t("settings.controller_map.steam_controller.status_denied")
        }
        SteamHidDiagnostic::Unsupported => {
            t("settings.controller_map.steam_controller.status_unsupported")
        }
    }
}

fn render_preset_and_desktop_row(
    cfg: &SteamControllerConfig,
    view: &WeakEntity<ButtonMapPanel>,
    c: UiColors,
) -> AnyElement {
    let cur_preset =
        PresetId::from_id(&cfg.active_profile_id).unwrap_or(PresetId::GamepadWithGyroMouse);
    let v_preset = view.clone();
    let preset_dd = capsule_dropdown("sc-preset-select", Size::Small)
        .label(preset_label(cur_preset))
        .dropdown_menu(move |mut menu, _, _| {
            for preset in PresetId::ALL {
                let v = v_preset.clone();
                menu = menu.item(menu_choice(
                    preset_label(preset),
                    preset == cur_preset,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.select_preset(preset), cx);
                        }));
                    },
                ));
            }
            menu
        });

    let cur_desktop = cfg.desktop_switch_mode;
    let v_desk = view.clone();
    let desktop_dd = capsule_dropdown("sc-desktop-switch", Size::Small)
        .label(desktop_mode_label(cur_desktop))
        .dropdown_menu(move |mut menu, _, _| {
            for mode in DesktopSwitchMode::ALL {
                let v = v_desk.clone();
                menu = menu.item(menu_choice(
                    desktop_mode_label(mode),
                    mode == cur_desktop,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.desktop_switch_mode = mode, cx);
                        }));
                    },
                ));
            }
            menu
        });

    wrap_row()
        .gap_3()
        .child(labeled_control(
            t("settings.controller_map.steam_controller.preset"),
            preset_dd.into_any_element(),
            c,
        ))
        .child(labeled_control(
            t("settings.controller_map.steam_controller.desktop_switch"),
            desktop_dd.into_any_element(),
            c,
        ))
        .into_any_element()
}

fn render_touchpads_row(
    cfg: &SteamControllerConfig,
    view: &WeakEntity<ButtonMapPanel>,
    c: UiColors,
) -> AnyElement {
    let cur_lpad = cfg.active_profile.left_pad.mode;
    let v_lpad = view.clone();
    let lpad_dd = capsule_dropdown("sc-left-pad-mode", Size::Small)
        .label(trackpad_mode_label(cur_lpad))
        .dropdown_menu(move |mut menu, _, _| {
            for mode in TrackpadMode::ALL {
                let v = v_lpad.clone();
                menu = menu.item(menu_choice(
                    trackpad_mode_label(mode),
                    mode == cur_lpad,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.left_pad.mode = mode, cx);
                        }));
                    },
                ));
            }
            menu
        });

    let cur_rpad = cfg.active_profile.right_pad.mode;
    let v_rpad = view.clone();
    let rpad_dd = capsule_dropdown("sc-right-pad-mode", Size::Small)
        .label(trackpad_mode_label(cur_rpad))
        .dropdown_menu(move |mut menu, _, _| {
            for mode in TrackpadMode::ALL {
                let v = v_rpad.clone();
                menu = menu.item(menu_choice(
                    trackpad_mode_label(mode),
                    mode == cur_rpad,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.right_pad.mode = mode, cx);
                        }));
                    },
                ));
            }
            menu
        });

    wrap_row()
        .gap_3()
        .child(labeled_control(
            t("settings.controller_map.steam_controller.left_pad"),
            lpad_dd.into_any_element(),
            c,
        ))
        .child(labeled_control(
            t("settings.controller_map.steam_controller.right_pad"),
            rpad_dd.into_any_element(),
            c,
        ))
        .into_any_element()
}

fn render_gyro_and_grips_rows(
    cfg: &SteamControllerConfig,
    view: &WeakEntity<ButtonMapPanel>,
    c: UiColors,
) -> [AnyElement; 2] {
    let cur_gyro = cfg.active_profile.gyro.target;
    let v_gyro = view.clone();
    let gyro_dd = capsule_dropdown("sc-gyro-target", Size::Small)
        .label(gyro_target_label(cur_gyro))
        .dropdown_menu(move |mut menu, _, _| {
            for target in GyroTarget::ALL {
                let v = v_gyro.clone();
                menu = menu.item(menu_choice(
                    gyro_target_label(target),
                    target == cur_gyro,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.gyro.target = target, cx);
                        }));
                    },
                ));
            }
            menu
        });

    let cur_act = cfg.active_profile.gyro.activation;
    let v_act = view.clone();
    let gyro_act_dd = capsule_dropdown("sc-gyro-activation", Size::Small)
        .label(gyro_activation_label(cur_act))
        .dropdown_menu(move |mut menu, _, _| {
            for act in GyroActivation::ALL {
                let v = v_act.clone();
                menu = menu.item(menu_choice(
                    gyro_activation_label(act),
                    act == cur_act,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.gyro.activation = act, cx);
                        }));
                    },
                ));
            }
            menu
        });

    let cur_lgrip = cfg.active_profile.left_grip;
    let v_lgrip = view.clone();
    let lgrip_dd = capsule_dropdown("sc-left-grip", Size::Small)
        .label(paddle_binding_label(cur_lgrip))
        .dropdown_menu(move |mut menu, _, _| {
            for b in PaddleBinding::ALL {
                let v = v_lgrip.clone();
                menu = menu.item(menu_choice(
                    paddle_binding_label(b),
                    b == cur_lgrip,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.left_grip = b, cx);
                        }));
                    },
                ));
            }
            menu
        });

    let cur_rgrip = cfg.active_profile.right_grip;
    let v_rgrip = view.clone();
    let rgrip_dd = capsule_dropdown("sc-right-grip", Size::Small)
        .label(paddle_binding_label(cur_rgrip))
        .dropdown_menu(move |mut menu, _, _| {
            for b in PaddleBinding::ALL {
                let v = v_rgrip.clone();
                menu = menu.item(menu_choice(
                    paddle_binding_label(b),
                    b == cur_rgrip,
                    move |cx| {
                        drop(v.update(cx, |this, cx| {
                            this.mutate_sc_config(|c| c.active_profile.right_grip = b, cx);
                        }));
                    },
                ));
            }
            menu
        });

    [
        wrap_row()
            .gap_3()
            .child(labeled_control(
                t("settings.controller_map.steam_controller.gyro_target"),
                gyro_dd.into_any_element(),
                c,
            ))
            .child(labeled_control(
                t("settings.controller_map.steam_controller.gyro_activation"),
                gyro_act_dd.into_any_element(),
                c,
            ))
            .into_any_element(),
        wrap_row()
            .gap_3()
            .child(labeled_control(
                t("settings.controller_map.steam_controller.left_grip"),
                lgrip_dd.into_any_element(),
                c,
            ))
            .child(labeled_control(
                t("settings.controller_map.steam_controller.right_grip"),
                rgrip_dd.into_any_element(),
                c,
            ))
            .into_any_element(),
    ]
}

impl ButtonMapPanel {
    fn mutate_sc_config(
        &mut self,
        f: impl FnOnce(&mut SteamControllerConfig),
        cx: &mut Context<Self>,
    ) {
        let mut next = backend(cx).steam_controller_config();
        f(&mut next);
        save_sc_config_async(next, cx);
        cx.notify();
    }

    pub(super) fn render_steam_controller_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let cfg = backend(cx).steam_controller_config();
        let status = backend(cx).steam_controller_status();
        let sc_detected_via_gilrs = gamepad::model(cx).is_some_and(|m| {
            m.read(cx)
                .controllers()
                .iter()
                .any(|pad| pad.kind == ControllerKind::SteamController)
        });
        let expanded = cfg.native_enabled
            || status.connected_count > 0
            || sc_detected_via_gilrs
            || matches!(
                status.diagnostic,
                SteamHidDiagnostic::PermissionDenied { .. }
            );

        let status_pill = if status.connected_count > 0 {
            semantic_pill_tag(status_badge_text(&status), c.success, cx)
        } else {
            neutral_pill_tag(status_badge_text(&status), cx)
        };
        let mode_pill = status
            .running
            .then(|| neutral_pill_tag(mode_badge_label(status.mode), cx));

        let diag_banner = match &status.diagnostic {
            SteamHidDiagnostic::PermissionDenied { path } => {
                let msg = if cfg!(target_os = "macos") {
                    t("settings.controller_map.steam_controller.denied_macos")
                } else {
                    t_args(
                        "settings.controller_map.steam_controller.denied_linux",
                        &[("path", path.as_str())],
                    )
                };
                Some(
                    div()
                        .id("controller-steam-controller-diag")
                        .debug_selector(|| "controller-steam-controller-diag".into())
                        .w_full()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().warning.opacity(0.45))
                        .bg(cx.theme().warning.opacity(0.08))
                        .px_2p5()
                        .py_2()
                        .child(txt_xs(msg, c.fg)),
                )
            }
            _ => None,
        };

        let header = row_between()
            .gap_3()
            .flex_wrap()
            .child(
                wrap_row()
                    .gap_2p5()
                    .child(
                        Switch::new("controller-steam-controller-enabled")
                            .checked(cfg.native_enabled)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                let enabled = *on;
                                this.mutate_sc_config(|c| c.native_enabled = enabled, cx);
                            })),
                    )
                    .child(label_with_tooltip(
                        t("settings.controller_map.steam_controller.enable"),
                        Some((
                            SharedString::new_static("ctrl-steam-controller-hint"),
                            t("settings.controller_map.steam_controller.help"),
                        )),
                        c.muted,
                    )),
            )
            .child(wrap_row().gap_1p5().child(status_pill).children(mode_pill));

        let body = expanded.then(|| self.render_steam_controller_controls(&cfg, &status, cx));

        panel_card(cx)
            .id("controller-steam-controller-card")
            .debug_selector(|| "controller-steam-controller-card".into())
            .gap_2p5()
            .p_3()
            .child(header)
            .children(diag_banner)
            .children(body)
            .into_any_element()
    }

    fn render_steam_controller_controls(
        &self,
        cfg: &SteamControllerConfig,
        status: &SteamHidStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let view = cx.entity().downgrade();
        let [gyro_row, grips_row] = render_gyro_and_grips_rows(cfg, &view, c);

        let haptics_on = cfg.active_profile.right_pad.haptics_enabled;
        let haptics_row = wrap_row()
            .gap_2()
            .child(
                Switch::new("sc-trackpad-haptics")
                    .checked(haptics_on)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let enabled = *on;
                        this.mutate_sc_config(
                            |c| {
                                c.active_profile.left_pad.haptics_enabled = enabled;
                                c.active_profile.right_pad.haptics_enabled = enabled;
                            },
                            cx,
                        );
                    })),
            )
            .child(txt_xs(
                t("settings.controller_map.steam_controller.haptics"),
                c.muted,
            ));

        let test_haptics_btn = btn_ic(
            "sc-test-haptics",
            CapsuleBtnVariant::Outline,
            Size::XSmall,
            IconName::Vibrate,
            Some(t("settings.controller_map.steam_controller.test_haptics")),
            |_, _, cx| {
                let b = backend(cx);
                let worker = b.clone();
                drop(b.spawn_blocking_erased(Box::new(move || {
                    worker.trigger_steam_controller_haptic(false);
                })));
            },
        );

        let toggle_mode_btn = status.running.then(|| {
            btn_ic(
                "sc-toggle-mode",
                CapsuleBtnVariant::Outline,
                Size::XSmall,
                IconName::ArrowLeftRight,
                Some(t("settings.controller_map.steam_controller.toggle_mode")),
                cx.listener(|_, _, _, cx| {
                    backend(cx).toggle_steam_controller_desktop_mode();
                    cx.notify();
                }),
            )
        });

        v_flex()
            .w_full()
            .min_w_0()
            .pt_2()
            .border_t_1()
            .border_color(c.hairline)
            .gap_2()
            .child(render_preset_and_desktop_row(cfg, &view, c))
            .child(render_touchpads_row(cfg, &view, c))
            .child(gyro_row)
            .child(grips_row)
            .child(
                row_between().gap_2().flex_wrap().child(haptics_row).child(
                    wrap_row()
                        .gap_1p5()
                        .children(toggle_mode_btn)
                        .when(cfg.native_enabled, |r| r.child(test_haptics_btn)),
                ),
            )
            .into_any_element()
    }
}
