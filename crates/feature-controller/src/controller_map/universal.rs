//! System selection and portable game layouts. Rare actions are in the profile menu.
//! Browsing profiles never grants a link or changes the native button mapping.
mod bindings;
mod files;
mod picker;
mod setup;

use super::*;
use gpui_kit::PathPromptOptions;
use gpui_kit::component::{
    Disableable as _, button::ButtonVariants as _, input::Input, switch::Switch,
};
use irori_services::universal::{self as service, Local};
use irori_settings_schema::controller_prefs::universal::{Layout, Preferences};
use irori_ui::i18n::t_args;
use irori_ui::settings_widgets::{capsule_input_shell, neutral_pill_tag, semantic_pill_tag};
use picker::{Field, engine};
use setup::{LocalAction, Setup};

pub(super) struct Controls {
    input: Entity<InputState>,
    setup: Setup,
    expanded: bool,
    busy: bool,
    message: Option<(SharedString, bool)>,
    recent: Option<String>,
    preview_id: Option<String>,
}

fn update_prefs(cx: &mut App, edit: impl FnOnce(&mut Preferences)) {
    // No SDL files change when selecting or importing a universal profile.
    backend(cx)
        .settings
        .update_app(|app| edit(&mut app.controller.universal));
}

struct Selection {
    changed: bool,
    available: bool,
}

impl Controls {
    fn selection(&self, layout: &Layout, cx: &App) -> Selection {
        let target = self.entered_target(layout, cx);
        let changed = self.setup.dirty(layout) || self.setup.target(layout) != target;
        let output = self.setup.output(layout);
        let available = if cfg!(windows) {
            !target.is_empty()
        } else {
            self.setup.choices.as_ref().is_some_and(|list| {
                list.targets.iter().any(|(id, _)| id == &target)
                    && (output.is_empty() || list.outputs.iter().any(|id| id == output))
            })
        };
        Selection { changed, available }
    }
    pub(super) fn new(games: bool, window: &mut Window, cx: &mut Context<ButtonMapPanel>) -> Self {
        let expanded = games
            && matches!(
                ButtonMapPanel::prefs(cx).universal.mode.as_str(),
                "auto" | "external"
            );
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.controller_map.universal.name"))
        });
        if cfg!(windows) && games {
            cx.subscribe_in(&input, window, |_, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        if expanded {
            let view = cx.entity().downgrade();
            cx.defer(move |cx| {
                view.update(cx, |this, cx| this.discover(cx)).ok();
            });
        }
        Self {
            input,
            setup: Setup::default(),
            expanded,
            busy: false,
            message: None,
            recent: None,
            preview_id: None,
        }
    }
    fn entered_target(&self, layout: &Layout, cx: &App) -> String {
        if cfg!(windows) {
            let text = self.input.read(cx).value();
            if !text.trim().is_empty() {
                return text.trim().to_owned();
            }
        }
        self.setup.target(layout).to_owned()
    }
    fn error(&mut self, key: &'static str) {
        self.message = Some((t(key), true))
    }
}

fn action(id: &'static str, key: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .small()
        .rounded(CAPSULE_RADIUS)
        .outline()
        .label(t(key))
}

impl ButtonMapPanel {
    pub(super) fn render_universal(
        &self,
        prefs: &ControllerPrefs,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &prefs.universal;
        let state = &self.universal;
        let c = UiColors::of(cx);
        let panel = panel_card(cx)
            .px_3()
            .py_2()
            .gap_2()
            .child(self.system_row(p, cx));
        if !state.expanded {
            return panel.into_any_element();
        }
        let current = state.preview_id.as_deref().unwrap_or(&p.active);
        let layout = p.resolve(current);
        let mut detail = col()
            .gap_3()
            .border_t_1()
            .border_color(c.hairline)
            .pt_3()
            .pb_1()
            .child(self.profile_row(prefs, layout.as_ref(), cx));
        if let Some(layout) = layout {
            let kind = ButtonMap::from_prefs(prefs).display_kind(Self::actual_kind(cx));
            detail = detail.child(bindings::preview(&layout, kind, cx));
            if cfg!(target_os = "macos") {
                detail = detail.child(
                    row()
                        .gap_2()
                        .child(
                            Switch::new("controller-ojd")
                                .checked(state.setup.local.beta)
                                .disabled(state.busy || state.setup.loading)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.local_change(LocalAction::Beta(*on), cx)
                                })),
                        )
                        .child(txt_xs_bold("OpenJoystickDriver (beta)", c.fg)),
                );
            }
            if !cfg!(target_os = "macos") || state.setup.local.beta {
                detail = detail.child(self.render_link(layout, cx));
            }
        } else if let Some(profile) = p
            .profiles
            .iter()
            .find(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(current))
            && let Some(layout) = Layout::preview(profile)
        {
            detail = detail.child(bindings::preview(
                &layout,
                ButtonMap::from_prefs(prefs).display_kind(Self::actual_kind(cx)),
                cx,
            ));
        } else if matches!(p.mode.as_str(), "external" | "auto") {
            detail = detail.child(txt_xs(
                t("settings.controller_map.universal.empty"),
                c.muted,
            ));
        }
        if let Some((message, error)) = &state.message {
            let mut feedback = wrap_row().gap_2().child(txt_xs(
                message.clone(),
                if *error { c.warn_fg } else { c.success_fg },
            ));
            if let Some(id) = &state.recent
                && id != &p.active
                && let Some(layout) = p.resolve(id)
            {
                feedback = feedback.child(action("controller-use", "settings.umu.use").on_click(
                    cx.listener(move |this, _, w, cx| {
                        this.choose(Field::Profile, layout.id.clone(), w, cx);
                    }),
                ));
            }
            detail = detail.child(feedback);
        }
        panel.child(detail).into_any_element()
    }

    fn render_link(&self, layout: Layout, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let state = &self.universal;
        let setup = &state.setup;
        let mut line = wrap_row()
            .gap_2()
            .w_full()
            .border_t_1()
            .border_color(c.hairline)
            .pt_2()
            .child(txt_xs_bold(engine(), c.fg));
        if setup.loading {
            return line.child(txt_xs(t("settings.common.loading"), c.muted));
        }
        let linked = setup.local.matching(&layout);
        if cfg!(windows) {
            if let Some(l) = linked {
                line = line.child(
                    txt_xs(l.target.clone(), c.muted)
                        .max_w(rems(14.))
                        .truncate(),
                );
            }
            line = line.child(
                capsule_input_shell(cx)
                    .min_w(rems(10.))
                    .max_w(rems(22.))
                    .flex_1()
                    .child(
                        Input::new(&state.input)
                            .appearance(false)
                            .small()
                            .disabled(state.busy),
                    ),
            );
        } else {
            let targets = setup.target_names();
            if targets.is_empty() {
                if setup.choices.is_some() {
                    let key = if cfg!(target_os = "linux") {
                        "settings.controller_map.overview.no_controller_title"
                    } else {
                        "settings.controller_map.universal.no_profiles"
                    };
                    line = line.child(txt_xs(t(key), c.muted));
                }
                return line.child(
                    action("controller-retry", "settings.common.retry")
                        .icon(IconName::RefreshCw)
                        .on_click(cx.listener(|this, _, _, cx| this.discover(cx))),
                );
            }
            let id = setup.target(&layout);
            line = line.child(self.picker(Field::Target, targets, id, cx));
            if let Some(choices) = &setup.choices
                && !choices.outputs.is_empty()
            {
                let mut models = vec![(String::new(), t("settings.controller_map.automatic"))];
                for (key, label) in [
                    ("xb360", "Xbox 360"),
                    ("xbox-series", "Xbox Series"),
                    ("ds5", "DualSense"),
                    ("deck", "Steam Deck"),
                ] {
                    if choices.outputs.iter().any(|v| v == key) {
                        models.push((key.to_owned(), label.into()))
                    }
                }
                if models.len() > 1 || !setup.output(&layout).is_empty() {
                    line = line.child(
                        wrap_row()
                            .gap_1p5()
                            .child(txt_xs(
                                t("settings.controller_map.universal.output"),
                                c.muted,
                            ))
                            .child(self.picker(Field::Output, models, setup.output(&layout), cx)),
                    );
                }
            }
            let refresh = t("settings.common.refresh");
            line = line.child(
                Button::new("controller-rescan")
                    .ghost()
                    .small()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .tooltip(refresh.clone())
                    .accessibility_label(refresh)
                    .disabled(state.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.discover(cx))),
            );
        }
        let Selection { changed, available } = state.selection(&layout, cx);
        let label = if state.busy {
            t("settings.common.loading")
        } else if !changed {
            t("settings.saves.ludusavi_check_again")
        } else if linked.is_some() {
            t("settings.common.save")
        } else if cfg!(target_os = "linux") {
            t("settings.controller_map.universal.link")
        } else {
            t("settings.controller_map.overview.confirm_short")
        };
        let button = Button::new("controller-link")
            .debug_selector(|| "controller-link".into())
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(label)
            .disabled(!available || state.busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                let action = if changed {
                    LocalAction::Link(layout.clone())
                } else {
                    LocalAction::Check(layout.clone())
                };
                this.local_change(action, cx)
            }));
        let group = line.child(if changed {
            button.primary()
        } else {
            button.outline()
        });
        if !cfg!(target_os = "linux") && changed {
            return col().gap_2().child(group).child(txt_xs(
                t("settings.controller_map.universal.needs"),
                c.muted,
            ));
        }
        group
    }
}
