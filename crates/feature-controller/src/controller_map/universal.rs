//! Portable layouts live in preferences. Only an explicit local check can associate one.
use super::*;
use gpui_kit::PathPromptOptions;
use gpui_kit::component::{Disableable as _, input::Input, switch::Switch};
use irori_services::universal::{self as service, Local};
use irori_settings_schema::controller_prefs::universal::Layout;
use irori_ui::settings_widgets::capsule_input_shell;

pub(super) struct Controls {
    input: Entity<InputState>,
    local: Local,
    output: Option<String>,
    status: Option<SharedString>,
    busy: bool,
}

enum LocalAction {
    Beta(bool),
    Link(Layout),
    Unlink(String),
}

impl Controls {
    pub(super) fn new(
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg!(target_os = "linux") {
                "InputPlumber · PersistentId".into()
            } else {
                t("settings.controller_map.games.profile_name_placeholder")
            })
        });
        if enabled {
            let task = irori_ui::run(cx, async { service::local() });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    this.universal.busy = false;
                    if let Ok(local) = result {
                        this.universal.local = local
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        Self {
            input,
            local: Local::default(),
            output: None,
            status: None,
            busy: enabled,
        }
    }
}

fn action(id: &'static str, key: &'static str) -> Button {
    Button::new(id)
        .small()
        .outline()
        .rounded(CAPSULE_RADIUS)
        .label(t(key))
}
fn describe(layout: &Layout, kind: ControllerKind) -> String {
    let label = |s: &str| {
        s.strip_prefix("button.")
            .and_then(PadButton::from_any_id)
            .map_or_else(|| s.to_string(), |b| kind.button_label(b).to_owned())
    };
    layout
        .bindings
        .iter()
        .map(|b| {
            let mut target = if let Some(keys) = &b.keys {
                format!(
                    "{} {}",
                    t("settings.controller_map.universal.keys"),
                    keys.join(" ")
                )
            } else if let Some(speed) = b.speed_px_s {
                format!("{} {speed} px/s", b.action)
            } else {
                label(b.key.as_deref().unwrap_or(&b.action))
            };
            if let Some(n) = b.threshold.as_ref().or(b.deadzone.as_ref()) {
                target.push_str(&format!(" ({n})"))
            }
            format!("{} → {target}", label(&b.input))
        })
        .collect::<Vec<_>>()
        .join("   ·   ")
}

impl ButtonMapPanel {
    fn local_change(&mut self, action: LocalAction, cx: &mut Context<Self>) {
        let state = &mut self.universal;
        if state.busy {
            return;
        }
        let target = state.input.read(cx).value().trim().to_owned();
        let disable_beta = matches!(action, LocalAction::Beta(false));
        let check = matches!(action, LocalAction::Link(_));
        let link = if let LocalAction::Link(layout) = &action {
            state.local.matching(layout)
        } else {
            None
        };
        let output = state
            .output
            .clone()
            .or_else(|| link.map(|l| l.output.clone()))
            .unwrap_or_default();
        let target = if target.is_empty() {
            link.map(|l| l.target.clone()).unwrap_or_default()
        } else {
            target
        };
        state.busy = true;
        state.status = None;
        let task = irori_ui::run(cx, async move {
            match action {
                LocalAction::Beta(enabled) => service::opt_in(enabled),
                LocalAction::Unlink(id) => service::unlink(&id),
                LocalAction::Link(layout) => service::link(layout, target, output).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let state = &mut this.universal;
                state.busy = false;
                match result {
                    Ok(local) => {
                        state.local = local;
                        if disable_beta {
                            let mut p = Self::prefs(cx);
                            p.universal.mode = "native".into();
                            Self::save(p, cx);
                        }
                        state.output = None;
                        state.status =
                            check.then(|| t("settings.controller_map.games.virtual_pad_ready"));
                    }
                    Err(err) => {
                        tracing::warn!("Controller link check failed: {err:#}");
                        state.status = Some(t("settings.controller_map.universal.unavailable"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn import_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.picker.select_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(task) =
                cx.update(|_, cx| irori_ui::run(cx, async move { service::import_file(&path) }))
            else {
                return;
            };
            let result = task.await;
            this.update_in(cx, |this, _, cx| this.add_layout(result.ok(), cx))
                .ok();
        })
        .detach();
    }
    fn export_layout(layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_new_path(std::path::Path::new("."), Some("irori-controller.json"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::run(cx, async move { service::export_file(&path, &layout) })
            }) else {
                return;
            };
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                this.universal.status = Some(t(if result.is_ok() {
                    "settings.controller_map.games.virtual_pad_ready"
                } else {
                    "settings.controller_map.universal.invalid"
                }));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn add_layout(&mut self, value: Option<serde_json::Value>, cx: &mut Context<Self>) {
        let mut p = Self::prefs(cx);
        self.universal.status = Some(
            if let Some(value) = value
                && let Some(layout) = Layout::preview(&value)
                && (p.universal.resolve(&layout.id).is_some_and(|existing| {
                    value.get("extensions").is_none()
                        && existing.revision == layout.revision
                        && existing.bindings == layout.bindings
                }) || p.universal.insert(value))
            {
                Self::save(p, cx);
                format!(
                    "{} · {}",
                    t("settings.controller_map.games.virtual_pad_ready"),
                    layout.name
                )
                .into()
            } else {
                t("settings.controller_map.universal.invalid")
            },
        );
        cx.notify();
    }
    fn copy_native(&mut self, cx: &mut Context<Self>) {
        let prefs = Self::prefs(cx);
        let device = Self::active_game_pad(Self::actual_kind(cx), cx)
            .identity()
            .profile_key();
        let name = prefs
            .game_profile(prefs.active_game_profile_id())
            .map(|p| p.name.clone())
            .unwrap_or_else(|| t("settings.controller_map.games.profile_default").to_string());
        let next = (1..=65)
            .map(|i| format!("irori.native-{i}"))
            .find(|id| prefs.universal.resolve(id).is_none());
        let raw = next
            .and_then(|id| Layout::from_native(&prefs, &device, &id, &name))
            .and_then(|l| serde_json::to_value(l).ok());
        self.add_layout(raw, cx)
    }

    fn universal_choice(
        &self,
        id: &'static str,
        choices: Vec<(String, SharedString)>,
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = choices
            .iter()
            .find(|(key, _)| key == current)
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| current.to_owned().into());
        let active = current.to_owned();
        let view = cx.entity().downgrade();
        capsule_dropdown(id, Size::Small)
            .label(label)
            .disabled(self.universal.busy)
            .dropdown_menu(move |mut menu, _, _| {
                for (key, label) in &choices {
                    let view = view.clone();
                    let value = key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(key == &active)
                            .on_click(move |_, w, cx| {
                                view.update(cx, |this, cx| {
                                    let mut prefs = Self::prefs(cx);
                                    this.universal.status = None;
                                    match id {
                                        "controller-backend" => {
                                            prefs.universal.mode = value.clone()
                                        }
                                        "controller-output" => {
                                            this.universal.output = Some(value.clone());
                                            cx.notify();
                                            return;
                                        }
                                        _ => {
                                            prefs.universal.active = value.clone();
                                            this.universal.output = None;
                                            this.universal
                                                .input
                                                .update(cx, |s, cx| s.set_value("", w, cx));
                                        }
                                    }
                                    Self::save(prefs, cx);
                                    cx.notify();
                                })
                                .ok();
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn render_universal(
        &self,
        prefs: &ControllerPrefs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &prefs.universal;
        let state = &self.universal;
        let colors = UiColors::of(cx);
        let mut layouts = vec![(
            String::new(),
            t("settings.field.sc_controller_profile.none"),
        )];
        layouts.extend(p.choices().into_iter().map(|(id, name)| (id, name.into())));
        let mut card = panel_card(cx).p_3().gap_2().child(
            wrap_row()
                .gap_2()
                .child(txt_xs_bold(
                    t("settings.controller_map.universal.backend"),
                    colors.fg,
                ))
                .child(self.universal_choice(
                    "controller-backend",
                    irori_ui_dialogs::controller_ui::controller_modes(),
                    if p.mode.is_empty() { "native" } else { &p.mode },
                    cx,
                ))
                .child(txt_xs_bold(
                    t("settings.controller_map.universal.profile"),
                    colors.fg,
                ))
                .child(self.universal_choice("controller-universal", layouts, &p.active, cx))
                .child(
                    action(
                        "controller-import",
                        "settings.controller_map.universal.import",
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.import_layout(w, cx))),
                )
                .child(
                    action(
                        "controller-copy",
                        "settings.controller_map.universal.duplicate",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.copy_native(cx))),
                ),
        );
        if cfg!(target_os = "macos") {
            card = card.child(
                row()
                    .gap_2()
                    .child(
                        Switch::new("controller-ojd")
                            .checked(state.local.beta)
                            .disabled(state.busy)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.local_change(LocalAction::Beta(*on), cx)
                            })),
                    )
                    .child(txt_xs("OpenJoystickDriver (beta)", colors.fg)),
            );
        }
        if let Some(layout) = p.resolve("") {
            let export = layout.clone();
            card = card.child(
                wrap_row()
                    .gap_2()
                    .child(txt_xs(
                        describe(&layout, Self::actual_kind(cx)),
                        colors.muted,
                    ))
                    .child(
                        action("controller-export", "settings.compat.export").on_click(
                            cx.listener(move |_, _, w, cx| {
                                Self::export_layout(export.clone(), w, cx)
                            }),
                        ),
                    ),
            );
            let linked = state.local.matching(&layout);
            let status = linked.map_or_else(
                || t("settings.controller_map.universal.needs"),
                |link| {
                    format!(
                        "{} · {} {}",
                        t(if cfg!(target_os = "linux") {
                            "settings.controller_map.universal.linked"
                        } else {
                            "settings.controller_map.universal.manual"
                        }),
                        link.target,
                        link.output
                    )
                    .into()
                },
            );
            let mut link_row = wrap_row()
                .gap_2()
                .child(txt_xs(status, colors.muted))
                .child(
                    capsule_input_shell(cx)
                        .min_w(rems(11.))
                        .flex_1()
                        .child(Input::new(&state.input).appearance(false).small()),
                );
            if !state.local.available.is_empty() {
                let mut models = vec![
                    (String::new(), t("settings.controller_map.automatic")),
                    ("xb360".into(), "Xbox 360".into()),
                    ("xbox-series".into(), "Xbox Series".into()),
                    ("ds5".into(), "DualSense".into()),
                    ("deck".into(), "Steam Deck".into()),
                ];
                models.retain(|(id, _)| id.is_empty() || state.local.available.contains(id));
                let current = state
                    .output
                    .as_deref()
                    .or_else(|| linked.map(|l| l.output.as_str()))
                    .unwrap_or_default();
                link_row =
                    link_row.child(self.universal_choice("controller-output", models, current, cx));
            }
            if linked.is_some() {
                let id = layout.id.clone();
                link_row = link_row.child(
                    action("controller-unlink", "settings.igdb.forget")
                        .disabled(state.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.local_change(LocalAction::Unlink(id.clone()), cx)
                        })),
                );
            }
            card = card.child(
                link_row.child(
                    action(
                        "controller-link",
                        if linked.is_some() {
                            "settings.saves.ludusavi_check_again"
                        } else {
                            "settings.controller_map.universal.link"
                        },
                    )
                    .disabled(state.busy || (cfg!(target_os = "macos") && !state.local.beta))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.local_change(LocalAction::Link(layout.clone()), cx)
                    })),
                ),
            );
        }
        if p.resolve("").is_none()
            && let Some(raw) = p
                .profiles
                .iter()
                .find(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(&p.active))
            && let Some(layout) = Layout::preview(raw)
        {
            card = card.child(txt_xs(
                format!(
                    "{} · {}",
                    t("game.action.read_only"),
                    describe(&layout, Self::actual_kind(cx))
                ),
                colors.muted,
            ));
        }
        if let Some(status) = &state.status {
            card = card.child(txt_xs(status.clone(), colors.fg))
        }
        card.into_any_element()
    }
}
