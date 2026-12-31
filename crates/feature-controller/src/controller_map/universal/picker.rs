//! One selector per setting, with explicit local drafts for hardware choices.
use super::*;
use irori_ui_dialogs::controller_ui::controller_modes;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Mode,
    Profile,
    Target,
    Output,
}

impl Field {
    fn selector_id(self) -> &'static str {
        match self {
            Self::Mode => "controller-backend",
            Self::Profile => "controller-universal",
            Self::Target => "controller-target",
            Self::Output => "controller-output",
        }
    }
}

pub(super) fn engine() -> &'static str {
    if cfg!(windows) {
        "PadForge"
    } else if cfg!(target_os = "macos") {
        "OpenJoystickDriver"
    } else {
        "InputPlumber"
    }
}

impl ButtonMapPanel {
    pub(super) fn choose(
        &mut self,
        field: Field,
        value: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(field, Field::Mode | Field::Profile) {
            self.stop_editing(cx);
            self.preview_button = None;
            self.hovered_part = None;
        }
        let state = &mut self.universal;
        state.message = None;
        state.conflict = None;
        state.recent = None;
        match field {
            Field::Mode => {
                let open = matches!(value.as_str(), "auto" | "external");
                state.edit_fallback = false;
                state.show_bindings = false;
                state.setup.reset();
                state.input.update(cx, |s, cx| s.set_value("", w, cx));
                state.preview_id = None;
                self.cancel_profile_name(cx);
                update_universal_prefs(cx, |p| p.mode = value);
                if open {
                    self.discover(cx)
                }
            }
            Field::Profile => {
                state.show_bindings = !value.is_empty();
                state.setup.reset();
                state.input.update(cx, |s, cx| s.set_value("", w, cx));
                // A preview with unknown extensions must never replace the playable selection.
                if !value.is_empty()
                    && backend(cx)
                        .settings
                        .app()
                        .controller
                        .universal
                        .resolve(&value)
                        .is_none()
                {
                    state.preview_id = Some(value);
                    cx.notify();
                    return;
                }
                state.preview_id = None;
                let scan = !value.is_empty() && state.setup.choices.is_none();
                update_universal_prefs(cx, |p| p.active = value);
                if scan {
                    self.discover(cx)
                }
            }
            Field::Target => state.setup.target = Some(value),
            Field::Output => state.setup.output = Some(value),
        }
        cx.notify();
    }
    pub(super) fn picker(
        &self,
        field: Field,
        choices: Vec<(String, SharedString)>,
        current: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = choices
            .iter()
            .find(|(key, _)| key == current)
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| {
                if current.is_empty() {
                    t("game.common.select")
                } else {
                    t("settings.controller_map.universal.missing")
                }
            });
        let view = cx.entity().downgrade();
        let active = current.to_string();
        capsule_dropdown(field.selector_id(), Size::Small)
            .debug_selector(move || field.selector_id().into())
            .disabled(self.universal.busy || choices.is_empty())
            .max_w(rems(17.))
            .min_w_0()
            .tooltip(label.clone())
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (key, label) in &choices {
                    let view = view.clone();
                    let value = key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(active == *key)
                            .on_click(move |_, w, cx| {
                                view.update(cx, |this, cx| {
                                    this.choose(field, value.clone(), w, cx)
                                })
                                .ok();
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn system_row(&self, p: &Preferences, cx: &mut Context<Self>) -> Div {
        setting_line(
            t("settings.controller_map.universal.backend"),
            self.picker(
                Field::Mode,
                controller_modes(),
                if p.mode.is_empty() { "native" } else { &p.mode },
                cx,
            ),
            cx,
        )
    }

    pub(super) fn profile_row(
        &self,
        prefs: &ControllerPrefs,
        layout: Option<&Layout>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = &prefs.universal;
        let mut layouts = vec![(
            String::new(),
            t("settings.field.sc_controller_profile.none"),
        )];
        layouts.extend(irori_ui_dialogs::controller_ui::layout_choices(p, true));
        let current = self.universal.preview_id.as_deref().unwrap_or(&p.active);
        let controls = wrap_row()
            .min_w_0()
            .gap_1()
            .when(!current.is_empty() && layout.is_none(), |r| {
                r.child(neutral_pill_tag(t("game.action.read_only"), cx))
            })
            .child(self.picker(Field::Profile, layouts, current, cx))
            .child(self.profile_actions(prefs, layout, cx));
        let label = if external(p) {
            "settings.controller_map.games.profile_label"
        } else {
            "settings.controller_map.universal.profile"
        };
        setting_line(t(label), controls, cx)
    }

    fn profile_actions(
        &self,
        prefs: &ControllerPrefs,
        layout: Option<&Layout>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = Self::active_game_pad(Self::actual_kind(cx), cx)
            .identity()
            .profile_key();
        let can_copy = prefs.profile_has_remaps(prefs.active_game_profile_id(), &key);
        let view = cx.entity().downgrade();
        let layout = layout.cloned();
        let future = self
            .universal
            .preview_id
            .as_ref()
            .and_then(|id| prefs.universal.profiles.iter().find(|v| v["id"] == *id))
            .cloned();
        let linked = layout
            .as_ref()
            .is_some_and(|l| self.universal.setup.local.matching(l).is_some());
        let label = t("game.hero.more_actions");
        Button::new("controller-actions")
            .debug_selector(|| "controller-actions".into())
            .ghost()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Ellipsis)
            .accessibility_label(label.clone())
            .tooltip(label)
            .disabled(self.universal.busy)
            .dropdown_menu(move |mut menu, _, _| {
                let editor = view.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(t("settings.controller_map.studio.title"))
                            .icon(IconName::Gamepad2)
                            .on_click(move |_, w, cx| {
                                if let Some(panel) = editor.upgrade() {
                                    studio::open_editor(None, Some(panel.downgrade()), w, cx);
                                }
                            }),
                    )
                    .separator();
                let import = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!(
                        "{} / YAML",
                        t("settings.controller_map.universal.import")
                    ))
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, w, cx| {
                        import.update(cx, |this, cx| this.import_layout(w, cx)).ok();
                    }),
                );
                let copy = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("settings.controller_map.universal.duplicate"))
                        .icon(IconName::Copy)
                        .disabled(!can_copy)
                        .on_click(move |_, _, cx| {
                            copy.update(cx, |this, cx| this.copy_native(cx)).ok();
                        }),
                );
                if let Some(raw) = future.clone() {
                    let export = view.clone();
                    menu = menu.item(PopupMenuItem::new(t("settings.compat.export")).on_click(
                        move |_, w, cx| {
                            export
                                .update(cx, |_, cx| Self::export_profile(raw.clone(), false, w, cx))
                                .ok();
                        },
                    ));
                }
                if let Some(l) = layout.clone() {
                    let yaml = serde_json::json!(&l);
                    let view_yaml = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("{} · YAML", t("settings.compat.export")))
                            .on_click(move |_, w, cx| {
                                view_yaml
                                    .update(cx, |_, cx| {
                                        Self::export_profile(yaml.clone(), true, w, cx)
                                    })
                                    .ok();
                            }),
                    );
                    let id = l.id.clone();
                    let export = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("settings.compat.export"))
                            .icon(IconName::Download)
                            .on_click(move |_, w, cx| {
                                export
                                    .update(cx, |_, cx| Self::export_layout(l.clone(), w, cx))
                                    .ok();
                            }),
                    );
                    if linked {
                        let forget = view.clone();
                        menu = menu.separator().item(
                            PopupMenuItem::new(t("settings.controller_map.universal.unlink"))
                                .on_click(move |_, w, cx| {
                                    forget
                                        .update(cx, |this, cx| {
                                            this.universal
                                                .input
                                                .update(cx, |s, cx| s.set_value("", w, cx));
                                            this.local_change(LocalAction::Unlink(id.clone()), cx);
                                        })
                                        .ok();
                                }),
                        );
                    }
                }
                menu
            })
            .into_any_element()
    }
}
