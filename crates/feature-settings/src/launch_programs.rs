//! "Programs alongside" panel of the Launch section: programs started with
//! a game (trainers, overlays, voice chat, scripts), for the game defaults
//! or one game.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::settings::GameSettingsOverrides;
use irori_core::{HostPlatform, LaunchProgram, Runner};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, Pill, divided_stack};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::form::FormTarget;
use crate::i18n::LanguageStamp;
use crate::user_actions::{
    editor_box, in_prefix_switch, labeled_input, make_input, path_picker, pick_single_file,
    subscribe_editor_inputs, switch_field,
};
use crate::widgets::{label_with_tooltip, muted};

pub(crate) const KEY: &str = "iroriLaunchPrograms";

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

pub(crate) trait CapsuleBtnExt: Sized {
    fn btn_icon(self, icon: IconName) -> Self;
    fn xs(self) -> Self;
    fn md(self) -> Self;
    fn tip(self, tip: SharedString) -> Self;
    fn tip_a11y(self, tip: SharedString) -> Self;
    fn debug(self, id: impl Into<SharedString>) -> Self;
    fn off(self, disabled: bool) -> Self;
    fn busy(self, loading: bool) -> Self;
    fn on_press(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

impl CapsuleBtnExt for CapsuleBtn {
    fn btn_icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    fn xs(mut self) -> Self {
        self.size = Size::XSmall;
        self
    }
    fn md(mut self) -> Self {
        self.size = Size::Medium;
        self
    }
    fn tip(mut self, tip: SharedString) -> Self {
        self.tooltip = Some(tip);
        self
    }
    fn tip_a11y(mut self, tip: SharedString) -> Self {
        self.tooltip = Some(tip.clone());
        self.a11y_label = Some(tip);
        self
    }
    fn debug(mut self, id: impl Into<SharedString>) -> Self {
        self.debug_id = Some(id.into());
        self
    }
    fn off(mut self, disabled: bool) -> Self {
        self.disabled |= disabled;
        self
    }
    fn busy(mut self, loading: bool) -> Self {
        self.loading = loading;
        self.disabled |= loading;
        self
    }
    fn on_press(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

pub(crate) fn row_btn(
    id: ElementId,
    icon: IconName,
    tip: SharedString,
    a11y: Option<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    let mut btn = CapsuleBtn::new(id, CapsuleBtnVariant::Ghost)
        .xs()
        .btn_icon(icon)
        .tip(tip)
        .off(disabled)
        .on_press(on_click);
    btn.a11y_label = a11y;
    btn
}

pub(crate) fn list_panel(
    id: &'static str,
    header_info: (SharedString, &'static str, SharedString),
    trailing: Option<AnyElement>,
    note: Option<AnyElement>,
    rows: Vec<AnyElement>,
    editor: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let ((title, tip_key, tip), c, count) = (header_info, UiColors::of(cx), rows.len());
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
                    title,
                    Some((tip_key.into(), tip)),
                    c.muted,
                ))
                .when(count > 0, |r| {
                    r.child(Pill::neutral(count.to_string().into()))
                }),
        )
        .when_some(trailing, |row, el| row.child(el));
    let list = (count > 0).then(|| div().w_full().px_1().pb_2().child(divided_stack(rows, cx)));
    v_flex()
        .id(id)
        .w_full()
        .child(header)
        .children(note)
        .children(list)
        .children(editor)
        .into_any_element()
}

pub(crate) fn item_summary(
    title: String,
    dimmed: bool,
    tags: Vec<SharedString>,
    target: &str,
    args: &str,
    cx: &App,
) -> AnyElement {
    let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
    let command = if args.is_empty() {
        target.to_string()
    } else {
        format!("{target} {args}")
    };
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
                        .when(dimmed, |d| d.text_color(c.muted))
                        .child(title),
                )
                .children(tags.into_iter().map(Pill::neutral)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(c.muted)
                .font_family(mono)
                .child(command),
        )
        .into_any_element()
}

pub(crate) fn add_btn<T: 'static>(
    id: &'static str,
    a11y: SharedString,
    on_add: fn(&mut T, &mut Window, &mut Context<T>),
    cx: &mut Context<T>,
) -> CapsuleBtn {
    let mut btn = CapsuleBtn::outline(id, t("settings.common.add"))
        .xs()
        .btn_icon(IconName::Plus)
        .on_press(cx.listener(move |this, _, w, cx| on_add(this, w, cx)));
    btn.a11y_label = Some(a11y);
    btn
}

struct Editor {
    index: Option<usize>,
    path: Entity<InputState>,
    args: Entity<InputState>,
    name: Entity<InputState>,
    delay: Entity<InputState>,
    in_prefix: bool,
    stop_with_game: bool,
    start_before_game: bool,
    prefix_chosen: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct LaunchProgramsPanel {
    target: FormTarget,
    programs: Vec<LaunchProgram>,
    inherited: bool,
    prefix_possible: bool,
    steam: bool,
    editor: Option<Editor>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl LaunchProgramsPanel {
    pub(crate) fn new(target: FormTarget, _w: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let (b, host) = (backend(cx), HostPlatform::current());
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

    fn open_editor(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let p = index
            .and_then(|i| self.programs.get(i).cloned())
            .unwrap_or_default();
        let path = make_input(p.path, t("settings.programs.path_placeholder"), w, cx);
        let args = make_input(p.args, t("settings.programs.args_placeholder"), w, cx);
        let name = make_input(p.name, t("settings.programs.name_placeholder"), w, cx);
        let delay_s = if p.delay_seconds != 0 {
            p.delay_seconds.to_string()
        } else {
            String::new()
        };
        let delay = make_input(delay_s, SharedString::new_static("0"), w, cx);
        let subs = subscribe_editor_inputs(
            &[&path, &args, &name, &delay],
            w,
            cx,
            Self::commit,
            |this| this.editor.as_mut().and_then(|e| e.error.take()).is_some(),
        );
        path.focus_handle(cx).focus(w, cx);
        self.editor = Some(Editor {
            index,
            path,
            args,
            name,
            delay,
            in_prefix: p.in_prefix && self.prefix_possible,
            stop_with_game: p.stop_with_game,
            start_before_game: p.start_before_game,
            prefix_chosen: index.is_some(),
            error: None,
            _subscriptions: subs,
        });
        cx.notify();
    }

    fn commit(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        let (path, delay) = (
            ed.path.read(cx).value().to_string(),
            ed.delay.read(cx).value().to_string(),
        );
        let delay_seconds = match validate(&path, &delay) {
            Ok(d) => d,
            Err(key) => {
                ed.error = Some(t(key));
                cx.notify();
                return;
            }
        };
        let mut programs = self.programs.clone();
        let enabled = ed
            .index
            .and_then(|i| programs.get(i))
            .is_none_or(|p| p.enabled);
        let program = LaunchProgram {
            name: ed.name.read(cx).value().trim().to_string(),
            path: path.trim().to_string(),
            args: ed.args.read(cx).value().trim().to_string(),
            delay_seconds,
            start_before_game: ed.start_before_game,
            in_prefix: ed.in_prefix && self.prefix_possible,
            stop_with_game: ed.stop_with_game,
            enabled,
        };
        match ed.index.filter(|i| *i < programs.len()) {
            Some(i) => programs[i] = program,
            None => programs.push(program),
        }
        self.editor = None;
        self.save(programs, cx);
    }

    fn pick_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        pick_single_file(w, cx, |this, picked, w, cx| {
            let prefix_possible = this.prefix_possible;
            let Some(ed) = &mut this.editor else { return };
            let text = picked.to_string_lossy().into_owned();
            if !ed.prefix_chosen && prefix_possible {
                ed.in_prefix = LaunchProgram {
                    path: text.clone(),
                    ..Default::default()
                }
                .looks_like_windows();
            }
            ed.path.update(cx, |s, cx| s.set_value(text, w, cx));
            cx.notify();
        });
    }

    fn render_row(&self, ix: usize, p: &LaunchProgram, cx: &mut Context<Self>) -> AnyElement {
        let (label, seconds) = (p.label(), p.delay_seconds.to_string());
        let mut tags = vec![match (p.start_before_game, p.delay_seconds) {
            (true, 0) => t("settings.programs.before"),
            (true, _) => t_args("settings.programs.before_seconds", &[("seconds", &seconds)]),
            (false, 0) => t("settings.programs.with_game"),
            (false, _) => t_args("settings.programs.after", &[("seconds", &seconds)]),
        }];
        if p.in_prefix && self.prefix_possible {
            tags.push(t("settings.programs.in_prefix_tag"));
        }
        if !p.stop_with_game {
            tags.push(t("settings.programs.keeps_running"));
        }
        let dimmed = !p.enabled || self.editor.as_ref().is_some_and(|e| e.index == Some(ix));

        h_flex()
            .id(ElementId::Name(format!("program-row-{ix}").into()))
            .w_full()
            .gap_3()
            .px_3()
            .py_2()
            .child(
                Switch::new(ElementId::Name(format!("program-enabled-{ix}").into()))
                    .small()
                    .checked(p.enabled)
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
            .child(item_summary(
                label.clone(),
                dimmed,
                tags,
                &p.path,
                &p.args,
                cx,
            ))
            .child(row_btn(
                ElementId::Name(format!("program-edit-{ix}").into()),
                IconName::Pencil,
                t("settings.common.edit"),
                Some(t_args("settings.programs.edit", &[("name", &label)])),
                false,
                cx.listener(move |this, _, w, cx| this.open_editor(Some(ix), w, cx)),
            ))
            .child(row_btn(
                ElementId::Name(format!("program-remove-{ix}").into()),
                IconName::Trash,
                t("settings.common.remove"),
                Some(t_args("settings.programs.remove", &[("name", &label)])),
                false,
                cx.listener(move |this, _, _, cx| {
                    let mut programs = this.programs.clone();
                    if ix < programs.len() {
                        programs.remove(ix);
                        this.editor = None;
                        this.save(programs, cx);
                    }
                }),
            ))
            .into_any_element()
    }

    fn render_editor(&self, ed: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let delay_lbl = if ed.start_before_game {
            t("settings.programs.delay_before")
        } else {
            t("settings.programs.delay")
        };
        let mut fields = vec![
            path_picker(
                t("settings.programs.path"),
                &ed.path,
                "program-pick",
                Self::pick_file,
                cx,
            ),
            labeled_input(t("settings.programs.args"), &ed.args, cx),
            h_flex()
                .gap_3()
                .flex_wrap()
                .items_start()
                .child(div().flex_1().min_w(rems(12.)).child(labeled_input(
                    t("settings.programs.name"),
                    &ed.name,
                    cx,
                )))
                .child(div().w_48().child(labeled_input(delay_lbl, &ed.delay, cx)))
                .into_any_element(),
            switch_field(
                "program-before",
                label_with_tooltip(
                    t("settings.programs.start_before"),
                    Some((
                        "program-before-tip".into(),
                        t("settings.programs.start_before_help"),
                    )),
                    c.muted,
                ),
                ed.start_before_game,
                |this, on| {
                    if let Some(e) = &mut this.editor {
                        e.start_before_game = on;
                    }
                },
                cx,
            ),
        ];
        if cfg!(target_os = "linux")
            && self.prefix_possible
            && !self.steam
            && ed.in_prefix
            && ed.start_before_game
        {
            fields.push(
                muted(t("settings.programs.start_before_umu_help"), cx)
                    .text_xs()
                    .into_any_element(),
            );
        }
        if self.prefix_possible {
            fields.push(in_prefix_switch(
                ("program-in-prefix", "program-in-prefix-tip"),
                self.steam,
                true,
                ed.in_prefix,
                |this, on| {
                    if let Some(e) = &mut this.editor {
                        (e.in_prefix, e.prefix_chosen) = (on, true);
                    }
                },
                cx,
            ));
        }
        fields.push(switch_field(
            "program-stop",
            div()
                .text_sm()
                .child(t("settings.programs.stop_with_game"))
                .into_any_element(),
            ed.stop_with_game,
            |this, on| {
                if let Some(e) = &mut this.editor {
                    e.stop_with_game = on;
                }
            },
            cx,
        ));
        editor_box(
            ("program-editor", "program-save", "program-cancel"),
            ed.index.is_some(),
            ed.error.clone(),
            fields,
            Self::commit,
            |this| this.editor = None,
            cx,
        )
    }
}

impl Render for LaunchProgramsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() && self.editor.is_some() {
            let index = self.editor.as_ref().and_then(|e| e.index);
            cx.defer_in(window, move |this, w, cx| this.open_editor(index, w, cx));
        }
        let programs = self.programs.clone();
        let highlight_on = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings;
        let overridden = matches!(self.target, FormTarget::Game(_)) && !self.inherited;
        let defaults_changed = matches!(self.target, FormTarget::Defaults) && !programs.is_empty();
        let highlight_panel = highlight_on && (overridden || defaults_changed);
        let trailing = self.editor.is_none().then(|| {
            h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .when(overridden, |r| {
                    r.child(row_btn(
                        "program-use-defaults".into(),
                        IconName::Undo2,
                        t("settings.programs.use_defaults"),
                        Some(t("settings.programs.use_defaults")),
                        false,
                        cx.listener(|this, _, _, cx| {
                            if let FormTarget::Game(id) = &this.target {
                                backend(cx).settings.set_game_value(id, KEY, None);
                            }
                            this.editor = None;
                            this.read(cx);
                            cx.notify();
                        }),
                    ))
                })
                .when(highlight_on && defaults_changed, |r| {
                    r.child(
                        CapsuleBtn::ghost("reset-launch-programs", SharedString::default())
                            .btn_icon(IconName::RotateCcw)
                            .xs()
                            .debug("reset-launch-programs")
                            .tip_a11y(t("settings.field.use_default"))
                            .on_press(cx.listener(|this, _, _, cx| {
                                backend(cx)
                                    .settings
                                    .update_app(|s| s.game.launch_programs.clear());
                                this.editor = None;
                                this.read(cx);
                                cx.notify();
                            })),
                    )
                })
                .child(add_btn(
                    "program-add",
                    t("settings.programs.add"),
                    |this, w, cx| this.open_editor(None, w, cx),
                    cx,
                ))
                .into_any_element()
        });
        let note = (self.inherited && !programs.is_empty()).then(|| {
            div()
                .px_4()
                .pb_1()
                .child(muted(t("settings.programs.inherited"), cx).text_xs())
                .into_any_element()
        });
        let rows = programs
            .iter()
            .enumerate()
            .map(|(ix, p)| self.render_row(ix, p, cx))
            .collect();
        let editor = self.editor.as_ref().map(|e| self.render_editor(e, cx));
        let c = UiColors::of(cx);
        div()
            .w_full()
            .when(highlight_panel, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(list_panel(
                "launch-programs",
                (
                    t("settings.group.programs"),
                    "launch-programs-tip",
                    t("settings.field.panel_launch_programs.tip"),
                ),
                trailing,
                note,
                rows,
                editor,
                cx,
            ))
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
