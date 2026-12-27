//! "Add emulator": an emulator of the user's own, for one Irori doesn't
//! know or a build it doesn't offer.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_engines::custom::{CustomEngine, PLACEHOLDERS};
use irori_engines::systems;
use irori_ui::backend;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::theme::UiColors;

use super::ui::{
    TitledDialog, btn, capsule_input_bg, close_btn, confirm_danger_dialog, dialog_scroll_height,
    open_titled_dialog, prompt_paths, scrollable_viewport,
};
use super::validation::FieldError;
use crate::common::{PILL, notify_error, notify_success};

/// Open the dialog: a new emulator, or `existing` (its id and what it is) to change.
pub fn open_custom_engine_dialog(
    existing: Option<(String, CustomEngine)>,
    window: &mut Window,
    cx: &mut App,
) {
    open_custom_engine_dialog_inner(existing, None, window, cx);
}

/// Open the "Add emulator" dialog with one platform pre-checked.
pub(super) fn open_custom_engine_dialog_for_system(
    system_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    open_custom_engine_dialog_inner(None, Some(system_id), window, cx);
}

fn open_custom_engine_dialog_inner(
    existing: Option<(String, CustomEngine)>,
    initial_system: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let is_edit = existing.is_some();
    let dialog = cx.new(|cx| CustomEngineDialog::new(existing, initial_system, window, cx));
    open_titled_dialog(
        TitledDialog {
            width_rem: 36.,
            icon: if is_edit {
                IconName::Settings
            } else {
                IconName::Plus
            },
            tone: PillTone::Primary,
            title: if is_edit {
                t("manage.emulators.custom.edit_title")
            } else {
                t("manage.emulators.custom.add_title")
            },
            tip: Some(("custom-emu-tip", t("manage.emulators.custom.description"))),
        },
        Rc::new(move |window, _| {
            div()
                .w_full()
                .h(dialog_scroll_height(34., 10., window))
                .child(dialog.clone())
                .into_any_element()
        }),
        None,
        window,
        cx,
    );
}

/// Ask before forgetting the emulator `id` the user added.
pub fn confirm_remove_custom_engine(id: String, name: String, window: &mut Window, cx: &mut App) {
    confirm_danger_dialog(
        "custom-remove-engine",
        t_args("manage.emulators.custom.remove_title", &[("engine", &name)]),
        t("manage.emulators.custom.remove_message"),
        t("manage.emulators.custom.remove_confirm"),
        move |window, cx| {
            let (b, engine, name) = (backend(cx), id.clone(), name.clone());
            let task = irori_ui::run(cx, async move { b.remove_custom_engine(&engine).await });
            window
                .spawn(cx, async move |cx| {
                    let result = task.await;
                    let _ = cx.update(|window, cx| {
                        if let Err(e) = result {
                            notify_error(
                                t_args(
                                    "manage.emulators.custom.remove_failed",
                                    &[("engine", &name)],
                                ),
                                &e,
                                window,
                                cx,
                            );
                        }
                    });
                })
                .detach();
        },
        window,
        cx,
    );
}

pub(super) fn capsule_text_input(
    state: &Entity<InputState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_color(cx)
    };
    h_flex()
        .w_full()
        .h(rems(2.05))
        .px_3()
        .items_center()
        .rounded_full()
        .bg(theme.background)
        .border_1()
        .border_color(border)
        .child(
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .appearance(false)
                    .small()
                    .disabled(disabled),
            ),
        )
        .into_any_element()
}

/// Build an editable `(id, CustomEngine)` pair from a custom engine's status.
pub(super) fn custom_definition(status: &irori_services::EngineStatus) -> (String, CustomEngine) {
    let m = &status.manifest;
    let program = status
        .installations
        .iter()
        .find(|i| i.origin == irori_engines::Origin::Custom)
        .map(|i| i.program.clone())
        .unwrap_or_default();
    (
        m.id.clone(),
        CustomEngine {
            name: m.name.clone(),
            program,
            args: irori_engines::custom::args_line(&m.launch.args),
            systems: m.systems.clone(),
            source: m.sources.first().cloned(),
            homepage: m.homepage.clone(),
            binaries: m.binaries.clone(),
            portable_layout: m.portable_layout.clone(),
            preserve_paths: m.preserve_paths.clone(),
            track_only: m.track_only,
        },
    )
}

pub(super) struct CustomEngineDialog {
    id: Option<String>,
    base: CustomEngine,
    name: Entity<InputState>,
    program: Entity<InputState>,
    args: Entity<InputState>,
    systems: BTreeSet<String>,
    saving: bool,
    args_error: Option<FieldError>,
    fields_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CustomEngineDialog {
    pub(super) fn new(
        existing: Option<(String, CustomEngine)>,
        initial_system: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (id, def) = match existing {
            Some((id, def)) => (Some(id), def),
            None => (
                None,
                CustomEngine {
                    args: "{rom}".into(),
                    systems: initial_system.into_iter().collect(),
                    ..Default::default()
                },
            ),
        };
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.custom.name_placeholder"))
                .default_value(def.name.clone())
        });
        let program = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.emulators.custom.program_placeholder"))
                .default_value(def.program.display().to_string())
        });
        let args = cx.new(|cx| InputState::new(window, cx).default_value(def.args.clone()));
        let repaint = |cx: &mut Context<Self>, input: &Entity<InputState>| {
            cx.subscribe(input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        };
        let subscriptions = vec![
            repaint(cx, &name),
            repaint(cx, &program),
            cx.subscribe(&args, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) && this.args_error.take().is_some() {
                    cx.notify();
                }
            }),
        ];
        let systems = def.systems.iter().cloned().collect();
        Self {
            id,
            base: def,
            name,
            program,
            args,
            systems,
            saving: false,
            args_error: None,
            fields_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn def(&self, cx: &App) -> CustomEngine {
        CustomEngine {
            name: self.name.read(cx).value().trim().to_string(),
            program: PathBuf::from(self.program.read(cx).value().trim()),
            args: self.args.read(cx).value().to_string(),
            systems: self.systems.iter().cloned().collect(),
            source: self.base.source.clone(),
            homepage: self.base.homepage.clone(),
            binaries: self.base.binaries.clone(),
            portable_layout: self.base.portable_layout.clone(),
            preserve_paths: self.base.preserve_paths.clone(),
            track_only: self.base.track_only,
        }
    }

    fn pick_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        prompt_paths(
            true,
            // A macOS app is a folder.
            cfg!(target_os = "macos"),
            false,
            t("manage.emulators.custom.choose_program"),
            window,
            cx,
            |this, paths, window, cx| {
                if let Some(path) = paths.into_iter().next() {
                    this.program.update(cx, |s, cx| {
                        s.set_value(path.display().to_string(), window, cx)
                    });
                    cx.notify();
                }
            },
        );
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let def = self.def(cx);
        if let Err(e) = irori_engines::custom::parse_args(&def.args) {
            self.args_error = FieldError::from_error(&e);
            if self.args_error.is_some() {
                // Arguments is the third field, above the systems checklist.
                self.fields_scroll.scroll_to_item(2);
            } else {
                notify_error(t("manage.emulators.custom.save_failed"), &e, window, cx);
            }
            cx.notify();
            return;
        }
        self.saving = true;
        cx.notify();
        let (b, id, name) = (backend(cx), self.id.clone(), def.name.clone());
        let task = irori_ui::run(cx, async move { b.save_custom_engine(id, def).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        window.close_dialog(cx);
                        notify_success(
                            t_args("manage.emulators.custom.saved", &[("engine", &name)]),
                            window,
                            cx,
                        );
                    }
                    Err(e) => {
                        notify_error(t("manage.emulators.custom.save_failed"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn field(label: SharedString, body: impl IntoElement) -> AnyElement {
        v_flex()
            .flex_shrink_0()
            .gap_1()
            .child(div().text_xs().font_semibold().child(label))
            .child(body)
            .into_any_element()
    }
}

impl Render for CustomEngineDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let def = self.def(cx);
        let ready = !def.name.is_empty()
            && !def.program.as_os_str().is_empty()
            && !def.systems.is_empty()
            && !self.saving;
        let placeholders = PLACEHOLDERS
            .iter()
            .filter(|p| **p != "rom")
            .map(|p| format!("{{{p}}}"))
            .collect::<Vec<_>>()
            .join(", ");
        let boxes: Vec<AnyElement> = systems::all()
            .iter()
            .map(|s| {
                let id = s.id.clone();
                Checkbox::new(SharedString::from(format!("custom-system-{}", s.id)))
                    .label(s.name.clone())
                    .checked(self.systems.contains(&s.id))
                    .disabled(self.saving)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.systems.insert(id.clone());
                        } else {
                            this.systems.remove(&id);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let choose_btn = btn("custom-choose-program", t("manage.emulators.custom.choose"))
            .outline()
            .small()
            .icon(IconName::FolderOpen)
            .disabled(self.saving)
            .on_click(cx.listener(|this, _, window, cx| this.pick_program(window, cx)));
        let save_btn = Button::new("custom-save")
            .debug_selector(|| "custom-save".into())
            .primary()
            .rounded(PILL)
            .label(t("manage.emulators.custom.save"))
            .loading(self.saving)
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));

        let fields = v_flex()
            .id("custom-fields")
            .debug_selector(|| "custom-fields".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.fields_scroll)
            .pr_1()
            .gap_3p5()
            .child(Self::field(
                t("manage.emulators.custom.name"),
                capsule_input_bg(&self.name, false, self.saving, window, cx),
            ))
            .child(Self::field(
                t("manage.emulators.custom.program"),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(capsule_input_bg(
                        &self.program,
                        false,
                        self.saving,
                        window,
                        cx,
                    )))
                    .child(choose_btn),
            ))
            .child(Self::field(
                t("manage.emulators.custom.args"),
                v_flex()
                    .gap_1()
                    .child(capsule_input_bg(&self.args, false, self.saving, window, cx))
                    .children(self.args_error.as_ref().map(|error| error.render(cx)))
                    .child(div().text_xs().text_color(c.muted).child(t_args(
                        "manage.emulators.custom.args_help",
                        &[("rom", "{rom}"), ("placeholders", &placeholders)],
                    ))),
            ))
            .child(Self::field(
                t("manage.emulators.custom.systems"),
                scrollable_viewport(
                    "custom-systems-viewport",
                    dialog_scroll_height(13., 24., window),
                    div()
                        .id("custom-systems")
                        .size_full()
                        .p_3()
                        .overflow_y_scrollbar()
                        .child(
                            div()
                                .debug_selector(|| "custom-systems-grid".into())
                                .grid()
                                .grid_cols(2)
                                .gap_x_4()
                                .gap_y_2()
                                .children(boxes),
                        ),
                )
                .rounded(cx.theme().radius)
                .bg(c.secondary)
                .border_1()
                .border_color(c.hairline)
                .overflow_hidden(),
            ));
        v_flex()
            .size_full()
            .gap_3p5()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(fields)
                    .vertical_scrollbar(&self.fields_scroll),
            )
            .child(
                DialogFooter::new()
                    .flex_shrink_0()
                    .child(
                        close_btn("custom-cancel", t("manage.emulators.cancel"))
                            .debug_selector(|| "custom-cancel".into())
                            .ghost(),
                    )
                    .child(save_btn),
            )
    }
}

#[cfg(test)]
mod tests;
