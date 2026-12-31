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
    fn id(self) -> &'static str {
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
        let state = &mut self.universal;
        state.message = None;
        state.recent = None;
        match field {
            Field::Mode => {
                let open = matches!(value.as_str(), "auto" | "external");
                state.expanded = open;
                state.preview_id = None;
                update_prefs(cx, |p| p.mode = value);
                if open {
                    self.discover(cx)
                }
            }
            Field::Profile => {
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
                update_prefs(cx, |p| p.active = value);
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
                    t("ui.controller_hint.select")
                } else {
                    t("settings.controller_map.universal.missing")
                }
            });
        let view = cx.entity().downgrade();
        let active = current.to_string();
        capsule_dropdown(field.id(), Size::Small)
            .debug_selector(move || field.id().into())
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
        let c = UiColors::of(cx);
        let expanded = self.universal.expanded;
        let label = t("settings.controller_map.universal.profile");
        let toggle = Button::new("controller-profile-toggle")
            .debug_selector(|| "controller-profile-toggle".into())
            .ghost()
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(label)
            .icon(if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.universal.expanded = !this.universal.expanded;
                this.universal.preview_id = None;
                if this.universal.expanded {
                    this.discover(cx)
                }
                cx.notify();
            }));
        wrap_row()
            .w_full()
            .justify_between()
            .gap_2()
            .child(
                wrap_row()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(t("settings.controller_map.universal.backend")),
                    )
                    .child(self.picker(
                        Field::Mode,
                        controller_modes(),
                        if p.mode.is_empty() { "native" } else { &p.mode },
                        cx,
                    )),
            )
            .child(toggle)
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
            .gap_2()
            .child(self.picker(Field::Profile, layouts, current, cx))
            .child(self.profile_actions(prefs, layout, cx));
        let c = UiColors::of(cx);
        let mut line = wrap_row()
            .w_full()
            .gap_2()
            .justify_between()
            .child(controls);
        if !current.is_empty() && layout.is_none() {
            line = line.child(neutral_pill_tag(t("game.action.read_only"), cx));
        } else if let Some(layout) = layout
            && !self.universal.setup.loading
            && let Selection {
                changed: false,
                available: true,
            } = self.universal.selection(layout, cx)
            && !matches!(self.universal.message, Some((_, true)))
        {
            let key = if cfg!(target_os = "linux") {
                "settings.controller_map.universal.linked"
            } else {
                "settings.controller_map.universal.manual"
            };
            line = line.child(semantic_pill_tag(t(key), c.success, cx));
        }
        line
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
        let linked = layout
            .as_ref()
            .is_some_and(|l| self.universal.setup.local.matching(l).is_some());
        let label = t("ui.logs.more_actions");
        Button::new("controller-actions")
            .debug_selector(|| "controller-actions".into())
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Ellipsis)
            .accessibility_label(label.clone())
            .tooltip(label)
            .disabled(self.universal.busy)
            .dropdown_menu(move |mut menu, _, _| {
                let import = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("settings.controller_map.universal.import"))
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
                if let Some(l) = layout.clone() {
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
