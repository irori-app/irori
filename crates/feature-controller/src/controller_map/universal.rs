//! System selection and portable game layouts. Rare actions are in the profile menu.
//! Browsing profiles never grants a link or changes the native button mapping.
pub(super) mod bindings;
mod files;
mod panel;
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
use irori_ui::settings_widgets::{capsule_input_shell, neutral_pill_tag};
use picker::{Field, engine};
use setup::{LocalAction, Setup};

/// Show the stable ID only when the controller name is missing or ambiguous.
pub(super) fn device_name(targets: &[(String, String)], id: &str, label: &str) -> SharedString {
    if label.is_empty() {
        id.to_owned().into()
    } else if targets
        .iter()
        .any(|(other, name)| other != id && name == label)
    {
        format!("{label} · {id}").into()
    } else {
        label.to_owned().into()
    }
}

pub(super) struct Controls {
    input: Entity<InputState>,
    setup: Setup,
    edit_fallback: bool,
    pub(super) show_bindings: bool,
    busy: bool,
    message: Option<(SharedString, bool)>,
    conflict: Option<serde_json::Value>,
    recent: Option<String>,
    preview_id: Option<String>,
}

fn update_universal_prefs(cx: &mut App, edit: impl FnOnce(&mut Preferences)) {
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
    fn layout(&self, p: &Preferences) -> Option<Layout> {
        if self.preview_id.is_some() {
            None
        } else {
            p.resolve("")
        }
    }
    fn preview_layout(&self, p: &Preferences) -> Option<Layout> {
        let id = self.preview_id.as_ref().unwrap_or(&p.active);
        let raw = p
            .profiles
            .iter()
            .find(|v| v.get("id").and_then(serde_json::Value::as_str) == Some(id))?;
        Layout::preview(raw)
    }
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
        if games {
            let view = cx.entity().downgrade();
            cx.defer(move |cx| {
                view.update(cx, |this, cx| {
                    if this.studio.is_none() {
                        this.discover(cx)
                    }
                })
                .ok();
            });
        }
        Self {
            input,
            setup: Setup::default(),
            edit_fallback: false,
            show_bindings: false,
            busy: false,
            message: None,
            conflict: None,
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

pub(super) fn external(p: &Preferences) -> bool {
    matches!(p.mode.as_str(), "auto" | "external")
}

pub(super) fn setting_line(label: SharedString, content: impl IntoElement, cx: &App) -> Div {
    row_between()
        .flex_wrap()
        .gap_2()
        .child(div().text_sm().text_color(UiColors::of(cx).fg).child(label))
        .child(content)
}

impl ButtonMapPanel {
    fn feedback(&self, p: &Preferences, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = &self.universal;
        let c = UiColors::of(cx);
        if let Some((message, error)) = &state.message {
            let mut feedback = wrap_row().gap_2().child(txt_xs(
                message.clone(),
                if *error { c.warn_fg } else { c.success_fg },
            ));
            if let Some(raw) = &state.conflict
                && let Some(imported) = Layout::preview(raw)
            {
                let current = p.resolve(&imported.id).or_else(|| {
                    p.profiles
                        .iter()
                        .find(|v| v["id"] == imported.id)
                        .and_then(Layout::preview)
                });
                if let Some(local) = current {
                    let shown =
                        ButtonMap::from_prefs(&Self::prefs(cx)).display_kind(Self::actual_kind(cx));
                    feedback = feedback
                        .child(
                            col()
                                .gap_2()
                                .child(txt_xs_bold(
                                    format!("{} · r{}", local.name, local.revision),
                                    c.fg,
                                ))
                                .child(bindings::preview(&local, shown, cx))
                                .child(txt_xs_bold(
                                    format!(
                                        "{} · {} · r{}",
                                        t("game.import.submit"),
                                        imported.name,
                                        imported.revision
                                    ),
                                    c.fg,
                                ))
                                .child(bindings::preview(&imported, shown, cx)),
                        )
                        .child(
                            action(
                                "controller-duplicate-import",
                                "settings.controller_map.games.profile_duplicate",
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.duplicate_import(cx))),
                        );
                }
            }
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
            return Some(feedback.into_any_element());
        }
        None
    }

    fn render_link(&self, layout: Layout, compact: bool, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let state = &self.universal;
        let setup = &state.setup;
        let mut line = wrap_row().min_w_0().gap_2();
        if setup.loading {
            return line.child(txt_xs(t("settings.common.loading"), c.muted));
        }
        let linked = setup.local.matching(&layout);
        let Selection { changed, available } = state.selection(&layout, cx);
        if compact && linked.is_some() && !changed && available && !state.setup.failed {
            let key = if cfg!(target_os = "linux") {
                "settings.controller_map.universal.linked"
            } else {
                "settings.controller_map.universal.manual"
            };
            return line.debug_selector(|| "controller-linked".into()).child(
                row()
                    .gap_1p5()
                    .text_color(c.success_fg)
                    .child(gpui_kit::component::Icon::new(IconName::Check).small())
                    .child(div().text_sm().child(t(key))),
            );
        }
        if compact {
            let key = if state.setup.failed || (linked.is_some() && !available) {
                "settings.controller_map.universal.missing"
            } else if linked.is_some() {
                "settings.steam_bar.unsaved_short"
            } else {
                "game.steam_link.not_linked"
            };
            return line.child(txt_xs(t(key), c.muted));
        }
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
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.discover(cx))),
                );
            }
            let id = setup.target(&layout);
            line = line.child(self.picker(Field::Target, targets, id, cx));
            if let Some(choices) = &setup.choices {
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
        }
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
