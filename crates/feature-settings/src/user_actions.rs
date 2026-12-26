//! "Actions" panel of a game's Launch section (`iroriActions`, per game):
//! programs and links offered beside the game's Play button, in the game's
//! menu, the library's context menu and the command palette.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, HostPlatform, UserAction};
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::launch_programs::{CapsuleBtnExt as _, add_btn, item_summary, list_panel, row_btn};
use crate::widgets::{capsule_input_shell, label_with_tooltip, muted};

pub(crate) const KEY: &str = "iroriActions";

pub(crate) fn moved_up(mut actions: Vec<UserAction>, ix: usize) -> Vec<UserAction> {
    if ix > 0 && ix < actions.len() {
        actions.swap(ix - 1, ix);
    }
    actions
}

pub(crate) fn make_input<T: 'static>(
    val: String,
    ph: SharedString,
    w: &mut Window,
    cx: &mut Context<T>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(w, cx).placeholder(ph).default_value(val))
}

pub(crate) fn subscribe_editor_inputs<T: 'static>(
    inputs: &[&Entity<InputState>],
    w: &mut Window,
    cx: &mut Context<T>,
    on_enter: fn(&mut T, &mut Window, &mut Context<T>),
    clear_err: fn(&mut T) -> bool,
) -> Vec<Subscription> {
    inputs
        .iter()
        .map(|s| {
            cx.subscribe_in(s, w, move |this, _, ev: &InputEvent, w, cx| match ev {
                InputEvent::PressEnter { .. } => on_enter(this, w, cx),
                InputEvent::Change if clear_err(this) => cx.notify(),
                _ => {}
            })
        })
        .collect()
}

pub(crate) fn pick_single_file<T: 'static>(
    w: &mut Window,
    cx: &mut Context<T>,
    on_pick: impl FnOnce(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("settings.picker.select_file")),
    });
    cx.spawn_in(w, async move |this, cx| match rx.await {
        Ok(Ok(Some(paths))) => {
            if let Some(p) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, w, cx| on_pick(this, p, w, cx));
            }
        }
        Ok(Err(e)) => {
            let _ = this.update_in(cx, |_, w, cx| {
                w.push_notification(
                    Notification::error(format!("{e:#}")).title(t("settings.error.file_picker")),
                    cx,
                );
            });
        }
        _ => {}
    })
    .detach();
}

pub(crate) fn labeled_input(
    label: SharedString,
    state: &Entity<InputState>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .gap_1()
        .min_w_0()
        .child(div().text_xs().font_medium().child(label))
        .child(
            capsule_input_shell(cx)
                .w_full()
                .child(Input::new(state).appearance(false)),
        )
        .into_any_element()
}

pub(crate) fn path_picker<T: 'static>(
    label: SharedString,
    state: &Entity<InputState>,
    pick_id: &'static str,
    on_pick: fn(&mut T, &mut Window, &mut Context<T>),
    cx: &mut Context<T>,
) -> AnyElement {
    v_flex()
        .gap_1()
        .min_w_0()
        .child(div().text_xs().font_medium().child(label))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    capsule_input_shell(cx)
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(state).appearance(false)),
                )
                .child(
                    CapsuleBtn::outline(pick_id, t("settings.programs.choose"))
                        .btn_icon(IconName::FolderOpen)
                        .on_press(cx.listener(move |this, _, w, cx| on_pick(this, w, cx))),
                ),
        )
        .into_any_element()
}

pub(crate) fn switch_field<T: 'static>(
    id: &'static str,
    label: AnyElement,
    checked: bool,
    set: fn(&mut T, bool),
    cx: &mut Context<T>,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(label)
        .child(Switch::new(id).checked(checked).on_change(cx.listener(
            move |this, on: &bool, _, cx| {
                set(this, *on);
                cx.notify();
            },
        )))
        .into_any_element()
}

pub(crate) fn in_prefix_switch<T: 'static>(
    ids: (&'static str, &'static str),
    steam: bool,
    umu_note: bool,
    checked: bool,
    set: fn(&mut T, bool),
    cx: &mut Context<T>,
) -> AnyElement {
    let tip: SharedString = if steam {
        t("settings.programs.in_prefix_steam_help")
    } else if umu_note && cfg!(target_os = "linux") {
        format!(
            "{} {}",
            t("settings.programs.in_prefix_help"),
            t("settings.programs.in_prefix_umu_help")
        )
        .into()
    } else {
        t("settings.programs.in_prefix_help")
    };
    let muted = UiColors::of(cx).muted;
    switch_field(
        ids.0,
        label_with_tooltip(
            t("settings.programs.in_prefix"),
            Some((ids.1.into(), tip)),
            muted,
        ),
        checked,
        set,
        cx,
    )
}

pub(crate) fn editor_box<T: 'static>(
    ids: (&'static str, &'static str, &'static str),
    editing: bool,
    error: Option<SharedString>,
    fields: Vec<AnyElement>,
    on_save: fn(&mut T, &mut Window, &mut Context<T>),
    on_cancel: fn(&mut T),
    cx: &mut Context<T>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let save_lbl = if editing {
        t("settings.common.save")
    } else {
        t("settings.common.add")
    };
    v_flex()
        .id(ids.0)
        .w_full()
        .gap_3()
        .px_4()
        .py_3()
        .bg(c.muted_bg.opacity(0.45))
        .border_t_1()
        .border_color(c.hairline)
        .children(fields)
        .when_some(error, |col, e| {
            col.child(div().text_xs().text_color(c.danger).child(e))
        })
        .child(
            h_flex()
                .gap_2()
                .child(
                    CapsuleBtn::primary(ids.1, save_lbl)
                        .btn_icon(IconName::Check)
                        .on_press(cx.listener(move |this, _, w, cx| on_save(this, w, cx))),
                )
                .child(
                    CapsuleBtn::ghost(ids.2, t("settings.common.cancel")).on_press(cx.listener(
                        move |this, _, _, cx| {
                            on_cancel(this);
                            cx.notify();
                        },
                    )),
                ),
        )
        .into_any_element()
}

struct Editor {
    index: Option<usize>,
    target: Entity<InputState>,
    args: Entity<InputState>,
    name: Entity<InputState>,
    in_prefix: bool,
    prefix_chosen: bool,
    counts_as_playing: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct UserActionsPanel {
    id: GameId,
    actions: Vec<UserAction>,
    prefix_possible: bool,
    editor: Option<Editor>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl UserActionsPanel {
    pub(crate) fn new(id: GameId, _w: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let mut this = Self {
            id,
            actions: Vec::new(),
            prefix_possible: false,
            editor: None,
            language: LanguageStamp::new(),
            _subscriptions: vec![cx.observe(&settings, |this, _, cx| {
                this.read(cx);
                cx.notify();
            })],
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &App) {
        let b = backend(cx);
        self.actions = b.settings.game(&self.id).actions;
        let platform = b.game(&self.id).and_then(|g| g.installed_platform());
        self.prefix_possible =
            prefix_possible_for(self.id.runner.clone(), platform, HostPlatform::current());
    }

    fn save(&mut self, actions: Vec<UserAction>, cx: &mut Context<Self>) {
        let value = (!actions.is_empty())
            .then(|| serde_json::to_value(&actions).ok())
            .flatten();
        backend(cx).settings.set_game_value(&self.id, KEY, value);
        self.read(cx);
        cx.notify();
    }

    fn open_editor(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let a = index
            .and_then(|i| self.actions.get(i).cloned())
            .unwrap_or_default();
        let target = make_input(a.target, t("settings.actions.target_placeholder"), w, cx);
        let args = make_input(a.args, t("settings.programs.args_placeholder"), w, cx);
        let name = make_input(a.name, t("settings.actions.name_placeholder"), w, cx);
        let mut subs = subscribe_editor_inputs(&[&args, &name], w, cx, Self::commit, |this| {
            this.editor.as_mut().and_then(|e| e.error.take()).is_some()
        });
        subs.push(
            cx.subscribe_in(&target, w, |this, state, ev: &InputEvent, w, cx| match ev {
                InputEvent::PressEnter { .. } => this.commit(w, cx),
                InputEvent::Change => {
                    let (prefix_possible, value) =
                        (this.prefix_possible, state.read(cx).value().to_string());
                    let mut changed = false;
                    if let Some(ed) = &mut this.editor {
                        changed |= ed.error.take().is_some();
                        if !ed.prefix_chosen && prefix_possible {
                            let next = UserAction {
                                target: value,
                                ..Default::default()
                            }
                            .looks_like_windows();
                            if ed.in_prefix != next {
                                ed.in_prefix = next;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }
                _ => {}
            }),
        );
        target.focus_handle(cx).focus(w, cx);
        self.editor = Some(Editor {
            index,
            target,
            args,
            name,
            in_prefix: a.in_prefix && self.prefix_possible,
            prefix_chosen: index.is_some(),
            counts_as_playing: a.counts_as_playing,
            error: None,
            _subscriptions: subs,
        });
        cx.notify();
    }

    fn commit(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        let action = UserAction {
            name: ed.name.read(cx).value().trim().to_string(),
            target: ed.target.read(cx).value().trim().to_string(),
            args: ed.args.read(cx).value().trim().to_string(),
            in_prefix: ed.in_prefix && self.prefix_possible,
            counts_as_playing: ed.counts_as_playing,
        };
        if !action.is_set() {
            ed.error = Some(t("settings.actions.error.target"));
            cx.notify();
            return;
        }
        let mut actions = self.actions.clone();
        match ed.index.filter(|i| *i < actions.len()) {
            Some(i) => actions[i] = action,
            None => actions.push(action),
        }
        self.editor = None;
        self.save(actions, cx);
    }

    fn pick_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(w, cx, |this, picked, w, cx| {
            let prefix_possible = this.prefix_possible;
            let Some(ed) = &mut this.editor else { return };
            let text = picked.to_string_lossy().into_owned();
            if !ed.prefix_chosen && prefix_possible {
                ed.in_prefix = UserAction {
                    target: text.clone(),
                    ..Default::default()
                }
                .looks_like_windows();
            }
            ed.target.update(cx, |s, cx| s.set_value(text, w, cx));
            cx.notify();
        });
    }

    fn render_row(&self, ix: usize, a: &UserAction, cx: &mut Context<Self>) -> AnyElement {
        let label = a.label();
        let mut tags = Vec::new();
        if a.is_link() {
            tags.push(t("settings.actions.link_tag"));
        } else {
            if a.in_prefix && self.prefix_possible {
                tags.push(t("settings.programs.in_prefix_tag"));
            }
            if a.counts_as_playing {
                tags.push(t("settings.actions.counts_tag"));
            }
        }
        let id = self.id.clone();

        h_flex()
            .id(ElementId::Name(format!("action-row-{ix}").into()))
            .w_full()
            .gap_3()
            .px_3()
            .py_2()
            .child(item_summary(
                label.clone(),
                false,
                tags,
                &a.target,
                &a.args,
                cx,
            ))
            .child(row_btn(
                ElementId::Name(format!("action-run-{ix}").into()),
                irori_ui::user_actions::icon(a),
                t("settings.actions.run"),
                Some(t_args("settings.actions.run_named", &[("name", &label)])),
                false,
                move |_, w, cx| irori_ui::user_actions::run(id.clone(), ix, w, cx),
            ))
            .child(row_btn(
                ElementId::Name(format!("action-up-{ix}").into()),
                IconName::ArrowUp,
                t("settings.actions.move_up"),
                None,
                ix == 0,
                cx.listener(move |this, _, _, cx| {
                    let actions = moved_up(this.actions.clone(), ix);
                    this.editor = None;
                    this.save(actions, cx);
                }),
            ))
            .child(row_btn(
                ElementId::Name(format!("action-edit-{ix}").into()),
                IconName::Pencil,
                t("settings.common.edit"),
                None,
                false,
                cx.listener(move |this, _, w, cx| this.open_editor(Some(ix), w, cx)),
            ))
            .child(row_btn(
                ElementId::Name(format!("action-remove-{ix}").into()),
                IconName::Trash,
                t("settings.common.remove"),
                Some(t_args("settings.actions.remove", &[("name", &label)])),
                false,
                cx.listener(move |this, _, _, cx| {
                    let mut actions = this.actions.clone();
                    if ix < actions.len() {
                        actions.remove(ix);
                        this.editor = None;
                        this.save(actions, cx);
                    }
                }),
            ))
            .into_any_element()
    }

    fn render_editor(&self, ed: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let is_link = UserAction {
            target: ed.target.read(cx).value().to_string(),
            ..Default::default()
        }
        .is_link();
        let mut fields = vec![path_picker(
            t("settings.actions.target"),
            &ed.target,
            "action-pick",
            Self::pick_file,
            cx,
        )];
        if !is_link {
            fields.push(labeled_input(t("settings.programs.args"), &ed.args, cx));
        }
        fields.push(
            div()
                .max_w(rems(28.))
                .child(labeled_input(t("settings.programs.name"), &ed.name, cx))
                .into_any_element(),
        );
        if !is_link && self.prefix_possible {
            fields.push(in_prefix_switch(
                ("action-in-prefix", "action-in-prefix-tip"),
                self.id.runner == irori_core::Runner::Steam,
                false,
                ed.in_prefix,
                |this, on| {
                    if let Some(e) = &mut this.editor {
                        (e.in_prefix, e.prefix_chosen) = (on, true);
                    }
                },
                cx,
            ));
        }
        if !is_link {
            fields.push(
                Switch::new("action-counts")
                    .checked(ed.counts_as_playing)
                    .label(t("settings.actions.counts_as_playing"))
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(e) = &mut this.editor {
                            e.counts_as_playing = *on;
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
            fields.push(
                muted(t("settings.actions.counts_as_playing_help"), cx)
                    .text_xs()
                    .into_any_element(),
            );
        }
        editor_box(
            ("action-editor", "action-save", "action-cancel"),
            ed.index.is_some(),
            ed.error.clone(),
            fields,
            Self::commit,
            |this| this.editor = None,
            cx,
        )
    }
}

impl Render for UserActionsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() && self.editor.is_some() {
            let index = self.editor.as_ref().and_then(|e| e.index);
            cx.defer_in(window, move |this, w, cx| this.open_editor(index, w, cx));
        }
        let actions = self.actions.clone();
        let trailing = self.editor.is_none().then(|| {
            add_btn(
                "action-add",
                t("settings.actions.add"),
                |this, w, cx| this.open_editor(None, w, cx),
                cx,
            )
            .into_any_element()
        });
        let rows = actions
            .iter()
            .enumerate()
            .map(|(ix, a)| self.render_row(ix, a, cx))
            .collect();
        let editor = self.editor.as_ref().map(|e| self.render_editor(e, cx));
        list_panel(
            "user-actions",
            (
                t("settings.group.actions"),
                "user-actions-tip",
                t("settings.field.panel_actions.help"),
            ),
            trailing,
            None,
            rows,
            editor,
            cx,
        )
    }
}

fn prefix_possible_for(
    runner: irori_core::Runner,
    platform: Option<irori_core::InstallPlatform>,
    host: HostPlatform,
) -> bool {
    if host == HostPlatform::Windows {
        return false;
    }
    let supports_prefix = runner.manages_installs()
        || (runner == irori_core::Runner::Steam && host == HostPlatform::Linux);
    supports_prefix && platform.is_none_or(|p| host.needs_wine(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_up_swaps_with_the_one_before() {
        let named = |n: &str| UserAction {
            name: n.into(),
            target: "x".into(),
            ..Default::default()
        };
        let list = vec![named("a"), named("b"), named("c")];
        let names = |l: Vec<UserAction>| l.into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names(moved_up(list.clone(), 2)), ["a", "c", "b"]);
        assert_eq!(names(moved_up(list.clone(), 0)), ["a", "b", "c"]);
        assert_eq!(names(moved_up(list, 9)), ["a", "b", "c"]);
    }

    #[test]
    fn steam_proton_games_allow_prefix_in_actions_on_linux_only() {
        use irori_core::{InstallPlatform, Runner};
        assert!(prefix_possible_for(
            Runner::Steam,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
        assert!(!prefix_possible_for(
            Runner::Steam,
            Some(InstallPlatform::Linux),
            HostPlatform::Linux,
        ));
        assert!(!prefix_possible_for(
            Runner::Steam,
            Some(InstallPlatform::Windows),
            HostPlatform::Mac,
        ));
        assert!(!prefix_possible_for(
            Runner::Steam,
            Some(InstallPlatform::Windows),
            HostPlatform::Windows,
        ));
        assert!(!prefix_possible_for(
            Runner::Launchers,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
        assert!(prefix_possible_for(
            Runner::Gog,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
        assert!(!prefix_possible_for(
            Runner::Gog,
            Some(InstallPlatform::Linux),
            HostPlatform::Linux,
        ));
        assert!(!prefix_possible_for(
            Runner::Gog,
            Some(InstallPlatform::Windows),
            HostPlatform::Windows,
        ));
    }
}
