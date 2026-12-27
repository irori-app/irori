//! Choices for the performance overlay.
use super::*;
impl SettingsForm {
    pub(super) fn vsync_menu(&self, cx: &Context<Self>) -> AnyElement {
        use gpui_kit::component::{
            button::Button,
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let choices = [
            ("default", t("settings.hud.vsync.default")),
            ("off", t("settings.hud.vsync.off")),
            ("mailbox", t("settings.hud.vsync.mailbox")),
            ("adaptive", t("settings.hud.vsync.adaptive")),
            ("on", t("settings.hud.vsync.on")),
        ];
        let current = self
            .value("iroriVsync")
            .and_then(Value::as_str)
            .unwrap_or("default");
        let index = choices
            .iter()
            .position(|(key, _)| key.eq_ignore_ascii_case(current))
            .unwrap_or(0);
        let view = cx.entity().downgrade();
        Button::new("fr-vsync")
            .small()
            .outline()
            .rounded_full()
            .label(choices[index].1.clone())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (i, (key, label)) in choices.iter().enumerate() {
                    let key = *key;
                    let v = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(i == index)
                            .on_click(move |_, w, cx| {
                                v.update(cx, |this, cx| {
                                    this.write("iroriVsync", Value::String(key.into()), w, cx)
                                })
                                .ok();
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn hud_next_active(&self, cx: &Context<Self>) -> bool {
        let app = backend(cx).settings.app();
        match &self.target {
            FormTarget::Game(id) => backend(cx)
                .settings
                .game(id)
                .game_hud
                .use_next
                .unwrap_or(app.hud.use_next),
            _ => app.hud.use_next,
        }
    }
    pub(super) fn classic_pacing(&self, cx: &Context<Self>) -> AnyElement {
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
                    t("settings.hud.fps_limit_method.late"),
                    None,
                    false,
                ),
                (
                    "early".into(),
                    t("settings.hud.fps_limit_method.early"),
                    None,
                    false,
                ),
            ],
            false,
            cx,
        );
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .child(label_with_tooltip(
                t("settings.hud.fps_limit_method.pacing"),
                Some((
                    SharedString::new_static("fr-pacing"),
                    t("settings.hud.fps_limit_method.help"),
                )),
                cx,
            ))
            .child(pacing_choice)
            .into_any_element()
    }

    pub(super) fn cap_hint(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.cap_error.is_some() {
            return Some(
                div()
                    .debug_selector(|| "cap-error".into())
                    .text_xs()
                    .text_color(UiColors::of(cx).danger_fg)
                    .child(t("settings.frame_rate.invalid"))
                    .into_any_element(),
            );
        }
        let report = self.displays.as_deref()?;
        let hint = crate::displays::hint_text("DXVKFpsCap", report)?;
        if cfg!(target_os = "linux")
            && let Some(hz) = self.vrr_hz()
        {
            let label = t_args(
                "settings.frame_rate.vrr_hint",
                &[
                    ("hz", &hz.to_string()),
                    ("fps", &vrr_fps_cap(hz).to_string()),
                ],
            );
            let label = if report.main()?.vrr_on == Some(false) {
                format!("{label} · {}", t("settings.display.vrr_off")).into()
            } else {
                label
            };
            return Some(
                muted(label, cx)
                    .id("cap-monitor-info")
                    .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
                    .into_any_element(),
            );
        }
        if cfg!(target_os = "linux") {
            return None;
        }
        Some(muted(hint, cx).into_any_element())
    }
    pub(super) fn cap_controls(
        &self,
        active_cap: Option<u32>,
        cx: &Context<Self>,
    ) -> (Div, Option<Div>) {
        let is_linux = cfg!(target_os = "linux");
        let vrr_fps = self.vrr_hz().map(vrr_fps_cap);
        let cap_opt =
            |id: String, label: SharedString, tip: Option<SharedString>, cap: Option<u32>| {
                SegmentedOption {
                    id: ElementId::Name(id.clone().into()),
                    debug_id: id,
                    label,
                    tooltip: tip,
                    selected: active_cap == cap,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.cap_error = None;
                        this.cap_draft = None;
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
        .chain(
            if is_linux {
                visible_caps(
                    active_cap,
                    vrr_fps,
                    self.cap_width + if self.cap_draft.is_none() { 2.75 } else { 0. },
                )
            } else {
                FPS_CHIPS
                    .into_iter()
                    .filter(|v| Some(*v) != vrr_fps)
                    .collect()
            }
            .into_iter()
            .map(|cap| {
                cap_opt(
                    format!("fr-cap-{cap}"),
                    cap.to_string().into(),
                    None,
                    Some(cap),
                )
            }),
        )
        .chain(vrr_fps.into_iter().map(|cap| {
            cap_opt(
                format!("fr-cap-vrr-{cap}"),
                format!("{cap} ★").into(),
                Some(t_args(
                    "settings.gamescope.match_vrr",
                    &[("fps", &cap.to_string())],
                )),
                Some(cap),
            )
        }));
        let view = cx.entity();
        let measure = gpui_kit::canvas(
            move |bounds, w, cx| {
                let width = bounds.size.width / w.rem_size();
                view.update(cx, |this, cx| {
                    if (this.cap_width - width).abs() > 0.05 {
                        this.cap_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let cap_pills = if is_linux {
            h_flex().w_full().relative().child(measure).child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .when(self.cap_draft.is_some(), |rail| {
                        rail.on_mouse_down_out(
                            cx.listener(|this, _, w, cx| this.finish_cap(true, w, cx)),
                        )
                    })
                    .child(crate::widgets::cap_choice(cap_options, cx))
                    .child(self.cap_editor(cx)),
            )
        } else {
            h_flex()
                .max_w_full()
                .child(capsule_choice(cap_options, false, cx))
        };
        let input = (!is_linux)
            .then(|| self.texts.get("DXVKFpsCap"))
            .flatten()
            .map(|cap_input| {
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .child(t("settings.field.dxvk_fps_cap.label")),
                    )
                    .child(
                        capsule_input_shell(cx).w_20().child(
                            Input::new(cap_input)
                                .id("fr-cap-custom")
                                .appearance(false)
                                .small()
                                .aria_label(t("settings.field.dxvk_fps_cap.label")),
                        ),
                    )
            });
        (cap_pills, input)
    }

    pub(super) fn limiter_menu(
        &self,
        choice: &str,
        gs: bool,
        resolved: Option<Limiter>,
        cx: &Context<Self>,
    ) -> AnyElement {
        use gpui_kit::component::{
            button::Button,
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let choices = [
            ("auto", t("settings.option.fps_limiter.auto"), false),
            ("gamescope", "Gamescope".into(), !gs),
            ("mangohud", "MangoHud".into(), gs),
            ("dxvk", "DXVK".into(), self.native),
        ];
        let index = choices
            .iter()
            .position(|(k, _, disabled)| *k == choice && !disabled)
            .unwrap_or(0);
        let current = if index == 0
            && matches!(self.target, FormTarget::Game(_))
            && let Some(method) = resolved
        {
            t_args(
                "settings.frame_rate.using_auto",
                &[(
                    "limiter",
                    match method {
                        Limiter::MangoHud => "MangoHud",
                        Limiter::Gamescope => "Gamescope",
                        Limiter::Dxvk => "DXVK",
                    },
                )],
            )
        } else {
            choices[index].1.clone()
        };
        let view = cx.weak_entity();
        let native = self.native;
        Button::new("fr-limiter")
            .small()
            .outline()
            .rounded_full()
            .dropdown_caret(true)
            .label(format!(
                "{} · {current}",
                t("settings.frame_rate.limiter_short")
            ))
            .tooltip(t("settings.field.fps_limiter.help"))
            .dropdown_menu(move |mut menu, _, _| {
                for (i, (key, name, disabled)) in choices.iter().enumerate() {
                    let v = view.clone();
                    let key = *key;
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(i == index)
                            .disabled(*disabled)
                            .on_click(move |_, w, cx| {
                                v.update(cx, |this, cx| {
                                    this.write("iroriFpsLimiter", Value::String(key.into()), w, cx)
                                })
                                .ok();
                            }),
                    );
                }
                let target = view.clone();
                let hint = t(if gs {
                    "settings.frame_rate.gamescope_limiter"
                } else {
                    "settings.frame_rate.needs_gamescope"
                });
                menu = menu
                    .separator()
                    .item(
                        PopupMenuItem::new(format!("{hint}  →")).on_click(move |_, _, cx| {
                            if let Some(spec) = crate::registry::find("gamescope.iroriEnabled") {
                                target
                                    .update(cx, |_, cx| cx.emit(crate::form::JumpToField(spec)))
                                    .ok();
                            }
                        }),
                    );
                if native {
                    menu = menu.label(t("settings.frame_rate.dxvk_windows_only"))
                }
                menu
            })
            .into_any_element()
    }
}
