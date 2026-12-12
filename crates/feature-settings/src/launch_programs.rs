//! "Programs alongside" panel of the Launch section: programs started with
//! a game (trainers, overlays, voice chat, scripts), for the game defaults
//! or one game.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::settings::GameSettingsOverrides;
use irori_core::{HostPlatform, LaunchProgram, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, models};

use crate::form::FormTarget;
use crate::i18n::LanguageStamp;
use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, label_with_tooltip, muted, neutral_pill_tag,
};

/// Settings key of the list.
pub(crate) const KEY: &str = "iroriLaunchPrograms";

/// Why an edited program can't be saved, as a translation key.
pub(crate) fn validate(path: &str, delay: &str) -> Result<u32, &'static str> {
    if path.trim().is_empty() {
        return Err("settings.programs.error.path");
    }
    let delay = delay.trim();
    if delay.is_empty() {
        return Ok(0);
    }
    match delay.parse::<u32>() {
        Ok(s) if s <= LaunchProgram::MAX_DELAY => Ok(s),
        _ => Err("settings.programs.error.delay"),
    }
}

/// The open editor: a new program (`index == None`) or one being changed.
struct Editor {
    index: Option<usize>,
    path: Entity<InputState>,
    args: Entity<InputState>,
    name: Entity<InputState>,
    delay: Entity<InputState>,
    in_prefix: bool,
    stop_with_game: bool,
    start_before_game: bool,
    /// The switch was set by hand, so picking a file leaves it alone.
    prefix_chosen: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct LaunchProgramsPanel {
    target: FormTarget,
    programs: Vec<LaunchProgram>,
    /// Game target: the list is the defaults' (not overridden).
    inherited: bool,
    /// Programs can run in a Wine prefix here (not Windows, not a native
    /// game).
    prefix_possible: bool,
    steam: bool,
    editor: Option<Editor>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl LaunchProgramsPanel {
    pub(crate) fn new(target: FormTarget, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let mut this = Self {
            target,
            programs: Vec::new(),
            inherited: false,
            prefix_possible: false,
            steam: false,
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
        let host = HostPlatform::current();
        match &self.target {
            FormTarget::Game(id) => {
                self.programs = b.settings.game(id).launch_programs;
                self.inherited = !b.settings.overrides(id).is_overridden(KEY);
                self.steam = id.runner == Runner::Steam;
                let wine = b
                    .game(id)
                    .and_then(|g| g.installed_platform())
                    .is_none_or(|p| host.needs_wine(p));
                self.prefix_possible = host != HostPlatform::Windows && (wine || self.steam);
            }
            _ => {
                self.programs = b.settings.app().game.launch_programs.clone();
                self.inherited = false;
                self.prefix_possible = host != HostPlatform::Windows;
            }
        }
    }

    fn save(&mut self, programs: Vec<LaunchProgram>, cx: &mut Context<Self>) {
        let b = backend(cx);
        match &self.target {
            FormTarget::Game(id) => {
                // Only the game's own programs are stored, over the defaults'.
                let own = serde_json::to_value(&programs).ok().and_then(|list| {
                    GameSettingsOverrides::override_value(&b.settings.app().game, KEY, list)
                });
                b.settings.set_game_value(id, KEY, own);
            }
            _ => b.settings.update_app(|a| a.game.launch_programs = programs),
        }
        self.read(cx);
        cx.notify();
    }

    fn use_defaults(&mut self, cx: &mut Context<Self>) {
        if let FormTarget::Game(id) = &self.target {
            backend(cx).settings.set_game_value(id, KEY, None);
        }
        self.editor = None;
        self.read(cx);
        cx.notify();
    }

    fn open_editor(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let program = index
            .and_then(|i| self.programs.get(i).cloned())
            .unwrap_or_default();
        let mut input = |text: String, placeholder: SharedString, cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(text)
            })
        };
        let path = input(
            program.path.clone(),
            t("settings.programs.path_placeholder"),
            cx,
        );
        let args = input(
            program.args.clone(),
            t("settings.programs.args_placeholder"),
            cx,
        );
        let name = input(
            program.name.clone(),
            t("settings.programs.name_placeholder"),
            cx,
        );
        let delay = input(
            if program.delay_seconds == 0 {
                String::new()
            } else {
                program.delay_seconds.to_string()
            },
            SharedString::new_static("0"),
            cx,
        );
        let mut subscriptions = Vec::new();
        for state in [&path, &args, &name, &delay] {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.commit(window, cx),
                    InputEvent::Change => {
                        if let Some(editor) = &mut this.editor
                            && editor.error.take().is_some()
                        {
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            ));
        }
        path.focus_handle(cx).focus(window, cx);
        self.editor = Some(Editor {
            index,
            path,
            args,
            name,
            delay,
            in_prefix: program.in_prefix && self.prefix_possible,
            stop_with_game: program.stop_with_game,
            start_before_game: program.start_before_game,
            prefix_chosen: index.is_some(),
            error: None,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn commit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let path = editor.path.read(cx).value().to_string();
        let delay = editor.delay.read(cx).value().to_string();
        let delay_seconds = match validate(&path, &delay) {
            Ok(d) => d,
            Err(key) => {
                editor.error = Some(t(key));
                cx.notify();
                return;
            }
        };
        let mut programs = self.programs.clone();
        let enabled = editor
            .index
            .and_then(|i| programs.get(i))
            .is_none_or(|p| p.enabled);
        let program = LaunchProgram {
            name: editor.name.read(cx).value().trim().to_string(),
            path: path.trim().to_string(),
            args: editor.args.read(cx).value().trim().to_string(),
            delay_seconds,
            start_before_game: editor.start_before_game,
            in_prefix: editor.in_prefix && self.prefix_possible,
            stop_with_game: editor.stop_with_game,
            enabled,
        };
        match editor.index.filter(|i| *i < programs.len()) {
            Some(i) => programs[i] = program,
            None => programs.push(program),
        }
        self.editor = None;
        self.save(programs, cx);
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.picker.select_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.error.file_picker")),
                            cx,
                        );
                    })
                    .ok();
                    None
                }
                _ => None,
            };
            let Some(picked) = picked else { return };
            this.update_in(cx, |this, window, cx| {
                let prefix_possible = this.prefix_possible;
                let Some(editor) = &mut this.editor else {
                    return;
                };
                let text = picked.to_string_lossy().into_owned();
                if !editor.prefix_chosen && prefix_possible {
                    editor.in_prefix = LaunchProgram {
                        path: text.clone(),
                        ..Default::default()
                    }
                    .looks_like_windows();
                }
                editor
                    .path
                    .update(cx, |s, cx| s.set_value(text, window, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_row(&self, ix: usize, program: &LaunchProgram, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted_fg = theme.muted_foreground;
        let border = hairline_color(cx);
        let mono = theme.mono_font_family.clone();
        let label = program.label();
        let seconds = program.delay_seconds.to_string();
        let mut tags: Vec<SharedString> =
            vec![match (program.start_before_game, program.delay_seconds) {
                (true, 0) => t("settings.programs.before"),
                (true, _) => t_args("settings.programs.before_seconds", &[("seconds", &seconds)]),
                (false, 0) => t("settings.programs.with_game"),
                (false, _) => t_args("settings.programs.after", &[("seconds", &seconds)]),
            }];
        if program.in_prefix && self.prefix_possible {
            tags.push(t("settings.programs.in_prefix_tag"));
        }
        if !program.stop_with_game {
            tags.push(t("settings.programs.keeps_running"));
        }
        let command = if program.args.is_empty() {
            program.path.clone()
        } else {
            format!("{} {}", program.path, program.args)
        };
        let editing = self.editor.as_ref().is_some_and(|e| e.index == Some(ix));
        h_flex()
            .id(ElementId::Name(format!("program-row-{ix}").into()))
            .w_full()
            .gap_3()
            .px_3()
            .py_2()
            .when(ix > 0, |r| r.border_t_1().border_color(border))
            .child(
                Switch::new(ElementId::Name(format!("program-enabled-{ix}").into()))
                    .small()
                    .checked(program.enabled)
                    .accessibility_label(t_args(
                        "settings.programs.start_with_game",
                        &[("name", &label)],
                    ))
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        let mut programs = this.programs.clone();
                        if let Some(p) = programs.get_mut(ix) {
                            p.enabled = *on;
                            this.save(programs, cx);
                        }
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .flex_wrap()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_medium()
                                    .when(!program.enabled || editing, |d| d.text_color(muted_fg))
                                    .child(label.clone()),
                            )
                            .children(tags.into_iter().map(|tag| neutral_pill_tag(tag, cx))),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted_fg)
                            .font_family(mono)
                            .child(command),
                    ),
            )
            .child(
                Button::new(ElementId::Name(format!("program-edit-{ix}").into()))
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Pencil)
                    .tooltip(t("settings.common.edit"))
                    .accessibility_label(t_args("settings.programs.edit", &[("name", &label)]))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_editor(Some(ix), window, cx)
                    })),
            )
            .child(
                Button::new(ElementId::Name(format!("program-remove-{ix}").into()))
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Trash)
                    .tooltip(t("settings.common.remove"))
                    .accessibility_label(t_args("settings.programs.remove", &[("name", &label)]))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut programs = this.programs.clone();
                        if ix < programs.len() {
                            programs.remove(ix);
                            this.editor = None;
                            this.save(programs, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    fn render_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let danger = theme.danger;
        let muted_fg = theme.muted_foreground;
        let field = |label: SharedString, control: AnyElement| {
            v_flex()
                .gap_1()
                .min_w_0()
                .child(div().text_xs().font_medium().child(label))
                .child(control)
        };
        let border = hairline_color(cx);
        v_flex()
            .id("program-editor")
            .w_full()
            .gap_3()
            .px_4()
            .py_3()
            .bg(theme.muted.opacity(0.45))
            .border_t_1()
            .border_color(border)
            .child(field(
                t("settings.programs.path"),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        capsule_input_shell(cx)
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&editor.path).appearance(false)),
                    )
                    .child(
                        Button::new("program-pick")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.programs.choose"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_file(window, cx)),
                            ),
                    )
                    .into_any_element(),
            ))
            .child(field(
                t("settings.programs.args"),
                capsule_input_shell(cx)
                    .w_full()
                    .child(Input::new(&editor.args).appearance(false))
                    .into_any_element(),
            ))
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_start()
                    .child(
                        div().flex_1().min_w(rems(12.)).child(field(
                            t("settings.programs.name"),
                            capsule_input_shell(cx)
                                .w_full()
                                .child(Input::new(&editor.name).appearance(false))
                                .into_any_element(),
                        )),
                    )
                    .child(
                        div().w_48().child(field(
                            if editor.start_before_game {
                                t("settings.programs.delay_before")
                            } else {
                                t("settings.programs.delay")
                            },
                            capsule_input_shell(cx)
                                .w_full()
                                .child(Input::new(&editor.delay).appearance(false))
                                .into_any_element(),
                        )),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(label_with_tooltip(
                        t("settings.programs.start_before"),
                        Some((
                            "program-before-tip".into(),
                            t("settings.programs.start_before_help"),
                        )),
                        muted_fg,
                    ))
                    .child(
                        Switch::new("program-before")
                            .checked(editor.start_before_game)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                if let Some(editor) = &mut this.editor {
                                    editor.start_before_game = *on;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            // umu runs only on Linux, and never for Steam's games.
            .when(
                cfg!(target_os = "linux")
                    && self.prefix_possible
                    && !self.steam
                    && editor.in_prefix
                    && editor.start_before_game,
                |col| col.child(muted(t("settings.programs.start_before_umu_help"), cx).text_xs()),
            )
            .when(self.prefix_possible, |col| {
                let in_prefix_tip: SharedString = if self.steam {
                    t("settings.programs.in_prefix_steam_help")
                } else if cfg!(target_os = "linux") {
                    format!(
                        "{} {}",
                        t("settings.programs.in_prefix_help"),
                        t("settings.programs.in_prefix_umu_help")
                    )
                    .into()
                } else {
                    t("settings.programs.in_prefix_help")
                };
                col.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(label_with_tooltip(
                            t("settings.programs.in_prefix"),
                            Some(("program-in-prefix-tip".into(), in_prefix_tip)),
                            muted_fg,
                        ))
                        .child(
                            Switch::new("program-in-prefix")
                                .checked(editor.in_prefix)
                                .on_change(cx.listener(|this, on: &bool, _, cx| {
                                    if let Some(editor) = &mut this.editor {
                                        editor.in_prefix = *on;
                                        editor.prefix_chosen = true;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().child(t("settings.programs.stop_with_game")))
                    .child(
                        Switch::new("program-stop")
                            .checked(editor.stop_with_game)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                if let Some(editor) = &mut this.editor {
                                    editor.stop_with_game = *on;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .when_some(editor.error.clone(), |col, e| {
                col.child(div().text_xs().text_color(danger).child(e))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("program-save")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(if editor.index.is_some() {
                                t("settings.common.save")
                            } else {
                                t("settings.common.add")
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
                    )
                    .child(
                        Button::new("program-cancel")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for LaunchProgramsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() && self.editor.is_some() {
            // The editor's placeholders were built in the old language.
            let index = self.editor.as_ref().and_then(|e| e.index);
            cx.defer_in(window, move |this, window, cx| {
                this.open_editor(index, window, cx)
            });
        }
        let muted_fg = cx.theme().muted_foreground;
        let programs = self.programs.clone();
        let overridden = matches!(self.target, FormTarget::Game(_)) && !self.inherited;
        let count_pill =
            (!programs.is_empty()).then(|| neutral_pill_tag(programs.len().to_string(), cx));
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(label_with_tooltip(
                        t("settings.group.programs"),
                        Some((
                            "launch-programs-tip".into(),
                            t("settings.field.panel_launch_programs.tip"),
                        )),
                        muted_fg,
                    ))
                    .children(count_pill),
            )
            .when(self.editor.is_none(), |row| {
                row.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .flex_shrink_0()
                        .when(overridden, |r| {
                            r.child(
                                Button::new("program-use-defaults")
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Undo2)
                                    .tooltip(t("settings.programs.use_defaults"))
                                    .accessibility_label(t("settings.programs.use_defaults"))
                                    .on_click(cx.listener(|this, _, _, cx| this.use_defaults(cx))),
                            )
                        })
                        .child(
                            Button::new("program-add")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Plus)
                                .label(t("settings.common.add"))
                                .accessibility_label(t("settings.programs.add"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_editor(None, window, cx)
                                })),
                        ),
                )
            });
        let list = (!programs.is_empty()).then(|| {
            programs
                .iter()
                .enumerate()
                .fold(v_flex().w_full().px_1().pb_2(), |list, (ix, p)| {
                    list.child(self.render_row(ix, p, cx))
                })
        });
        let editor = self.editor.as_ref().map(|e| self.render_editor(e, cx));
        v_flex()
            .id("launch-programs")
            .w_full()
            .child(header)
            .when(self.inherited && !programs.is_empty(), |col| {
                col.child(
                    div()
                        .px_4()
                        .pb_1()
                        .child(muted(t("settings.programs.inherited"), cx).text_xs()),
                )
            })
            .children(list)
            .children(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_program_and_its_delay() {
        assert_eq!(validate(" ", ""), Err("settings.programs.error.path"));
        assert_eq!(validate("/bin/x", ""), Ok(0));
        assert_eq!(validate("/bin/x", " 15 "), Ok(15));
        assert_eq!(
            validate("/bin/x", "-1"),
            Err("settings.programs.error.delay")
        );
        assert_eq!(
            validate("/bin/x", "601"),
            Err("settings.programs.error.delay")
        );
        assert_eq!(
            validate("/bin/x", "soon"),
            Err("settings.programs.error.delay")
        );
    }
}
