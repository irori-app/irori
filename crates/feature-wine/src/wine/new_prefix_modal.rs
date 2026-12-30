//! Modal for creating a standalone named Wine/Proton prefix before any game exists.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_services_prefixes::{CreatePrefixRequest, PrefixServiceExt as _};
use irori_settings_schema::{
    WineInstallation,
    prefix_profiles::{PROFILE_GAMING_ID, PROFILE_NONE_ID},
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::common::{notify_error, notify_success};

#[derive(Debug, Clone, PartialEq, Eq)]
struct SelectChoice {
    value: SharedString,
    title: SharedString,
}

impl SelectItem for SelectChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// Open the "New prefix..." modal dialog.
pub fn open_new_prefix_modal(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| NewPrefixModal::new(window, cx));
    irori_ui::components::open_dialog(window, cx, move |dialog, _, _| {
        dialog
            .title(t("manage.wine.prefixes.new.title"))
            .width(gpui_kit::px(512.))
            .child(view.clone())
    });
}

struct NewPrefixModal {
    focus: FocusHandle,
    name_input: Entity<InputState>,
    path_input: Entity<InputState>,
    path_edited: bool,
    wine_select: Entity<SelectState<Vec<SelectChoice>>>,
    wines: Vec<WineInstallation>,
    chosen_wine: Option<WineInstallation>,
    profile_select: Entity<SelectState<Vec<SelectChoice>>>,
    chosen_profile: String,
    arch: &'static str,
    creating: Option<CancellationToken>,
    step_text: Option<SharedString>,
    error: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl Focusable for NewPrefixModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NewPrefixModal {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let app = models(cx).settings.read(cx).app.clone();
        let default_root = irori_runtime::prefixes_root(&app);
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("manage.wine.prefixes.new.name_placeholder"))
        });
        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(SharedString::from(default_root.display().to_string()))
        });
        let wine_select =
            cx.new(|cx| SelectState::new(Vec::<SelectChoice>::new(), None, window, cx));

        let mut profile_items = vec![
            SelectChoice {
                value: PROFILE_NONE_ID.into(),
                title: t("manage.wine.prefixes.new.profile_none"),
            },
            SelectChoice {
                value: PROFILE_GAMING_ID.into(),
                title: t("manage.wine.prefixes.new.profile_gaming"),
            },
        ];
        for custom in &app.prefix_profiles {
            let title = if custom.name.trim().is_empty() {
                custom.id.clone()
            } else {
                custom.name.clone()
            };
            profile_items.push(SelectChoice {
                value: custom.id.clone().into(),
                title: title.into(),
            });
        }
        let profile_select = cx.new(|cx| {
            SelectState::new(profile_items, Some(IndexPath::default().row(0)), window, cx)
        });

        let subs = vec![
            cx.subscribe_in(&name_input, window, |this, input, e, window, cx| {
                if matches!(e, InputEvent::Change) && !this.path_edited {
                    let raw = input.read(cx).value().trim().to_string();
                    let app = models(cx).settings.read(cx).app.clone();
                    let next = if raw.is_empty() {
                        String::new()
                    } else {
                        irori_runtime::prefixes_root(&app)
                            .join(irori_core::paths::sanitize(&raw))
                            .display()
                            .to_string()
                    };
                    this.path_input
                        .update(cx, |s, cx| s.set_value(next, window, cx));
                }
            }),
            cx.subscribe(&path_input, |this, _, e, _| {
                if matches!(e, InputEvent::Change) {
                    this.path_edited = true;
                }
            }),
            cx.subscribe_in(
                &wine_select,
                window,
                |this, _, e: &SelectEvent<Vec<SelectChoice>>, _, cx| {
                    let SelectEvent::Confirm(val) = e;
                    this.chosen_wine = val
                        .as_ref()
                        .filter(|v| !v.is_empty())
                        .and_then(|bin| this.wines.iter().find(|w| w.bin == bin.as_ref()).cloned());
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &profile_select,
                window,
                |this, _, e: &SelectEvent<Vec<SelectChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(id)) = e {
                        this.chosen_profile = id.to_string();
                        cx.notify();
                    }
                },
            ),
        ];

        let mut this = Self {
            focus,
            name_input,
            path_input,
            path_edited: false,
            wine_select,
            wines: Vec::new(),
            chosen_wine: None,
            profile_select,
            chosen_profile: PROFILE_NONE_ID.to_string(),
            arch: "win64",
            creating: None,
            step_text: None,
            error: None,
            _subs: subs,
        };
        this.load_builds(window, cx);
        this
    }

    fn load_builds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = models(cx).settings.read(cx).app.clone();
        let default_name = app.game.wine_version.name.clone();
        let task = irori_ui::run(cx, async move {
            Ok(irori_runtime::wine_installations_with_sources(&app).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let default_label = if default_name.is_empty() {
                    t("ui.wine.default")
                } else {
                    t_args("ui.wine.default_named", &[("name", &default_name)])
                };
                let mut items = vec![SelectChoice {
                    value: SharedString::default(),
                    title: default_label,
                }];
                let mut wines = Vec::with_capacity(found.len());
                for (w, src) in found {
                    items.push(SelectChoice {
                        value: w.bin.clone().into(),
                        title: irori_ui::wine_choice::build_label(&w, src),
                    });
                    wines.push(w);
                }
                this.wines = wines;
                this.wine_select.update(cx, |sel, cx| {
                    sel.set_items(items, window, cx);
                    sel.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
                });
                cx.notify();
            }) {
                tracing::debug!("new prefix modal closed before builds loaded: {e:#}");
            }
        })
        .detach();
    }

    fn browse_location(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.wine.prefixes.new.browse_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = rx
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut v| v.pop())
            else {
                return;
            };
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let name = this.name_input.read(cx).value().trim().to_string();
                let target = if name.is_empty() {
                    folder
                } else {
                    folder.join(irori_core::paths::sanitize(&name))
                };
                this.path_edited = true;
                this.path_input.update(cx, |s, cx| {
                    s.set_value(target.display().to_string(), window, cx)
                });
                cx.notify();
            }) {
                tracing::debug!("new prefix modal closed before location chosen: {e:#}");
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating.is_some() {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error = Some(t("manage.wine.prefixes.new.error_name"));
            cx.notify();
            return;
        }
        let raw_path = self.path_input.read(cx).value().trim().to_string();
        let path = (!raw_path.is_empty()).then(|| PathBuf::from(raw_path));
        let cancel = CancellationToken::new();
        self.creating = Some(cancel.clone());
        self.error = None;
        self.step_text = Some(t("manage.wine.prefixes.new.creating"));
        cx.notify();

        let b = backend(cx);
        let profile_id =
            (self.chosen_profile != PROFILE_NONE_ID).then(|| self.chosen_profile.clone());
        let req = CreatePrefixRequest {
            name: name.clone(),
            path,
            wine: self.chosen_wine.clone(),
            arch: Some(self.arch.to_string()),
            profile_id,
            settings: Default::default(),
            on_step: Some(Arc::new(|_| {})),
        };
        let task = irori_ui::run(
            cx,
            async move { b.create_standalone_prefix(req, cancel).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.creating = None;
                this.step_text = None;
                match res {
                    Ok((record, _)) => {
                        window.close_dialog(cx);
                        notify_success(
                            t_args(
                                "manage.wine.prefixes.new.created",
                                &[("name", &record.name)],
                            ),
                            window,
                            cx,
                        );
                        navigate(Route::WinePrefix(record.path), cx);
                    }
                    Err(e) if irori_runtime::is_cancelled(&e) => {
                        cx.notify();
                    }
                    Err(e) => {
                        this.error = Some(format!("{e:#}").into());
                        notify_error(t("manage.wine.prefixes.new.failed"), &e, window, cx);
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("new prefix modal closed after create: {e:#}");
            }
        })
        .detach();
    }
}

impl Render for NewPrefixModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let busy = self.creating.is_some();
        let field_label = |label: SharedString| div().text_sm().font_semibold().child(label);

        let input_shell = |input: &Entity<InputState>, cx: &App| {
            let c = UiColors::of(cx);
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .px_3()
                .rounded_full()
                .bg(c.secondary.opacity(0.6))
                .border_1()
                .border_color(c.hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).appearance(false)),
                )
        };

        let arch_row = h_flex()
            .gap_2()
            .child(
                Button::new("new-prefix-arch-64")
                    .small()
                    .rounded_full()
                    .disabled(busy)
                    .map(|b| {
                        if self.arch == "win64" {
                            b.primary()
                        } else {
                            b.outline()
                        }
                    })
                    .label(t("manage.wine.prefixes.new.arch_64"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.arch = "win64";
                        cx.notify();
                    })),
            )
            .child(
                Button::new("new-prefix-arch-32")
                    .small()
                    .rounded_full()
                    .disabled(busy)
                    .map(|b| {
                        if self.arch == "win32" {
                            b.primary()
                        } else {
                            b.outline()
                        }
                    })
                    .label(t("manage.wine.prefixes.new.arch_32"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.arch = "win32";
                        cx.notify();
                    })),
            );

        v_flex()
            .id("new-prefix-modal")
            .track_focus(&self.focus)
            .w_full()
            .gap_3()
            .when_some(self.error.clone(), |col, msg| {
                col.child(Alert::error("new-prefix-error", msg))
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label(t("manage.wine.prefixes.new.name_label")))
                    .child(input_shell(&self.name_input, cx)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label(t("manage.wine.prefixes.new.build_label")))
                    .child(Select::new(&self.wine_select).disabled(busy)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label(t("manage.wine.prefixes.new.arch_label")))
                    .child(arch_row),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label(t("manage.wine.prefixes.new.location_label")))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(input_shell(&self.path_input, cx))
                            .child(
                                Button::new("new-prefix-browse")
                                    .outline()
                                    .small()
                                    .rounded_full()
                                    .disabled(busy)
                                    .icon(IconName::FolderOpen)
                                    .label(t("ui.wine.browse"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.browse_location(w, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label(t("manage.wine.prefixes.new.profile_label")))
                    .child(Select::new(&self.profile_select).disabled(busy)),
            )
            .when_some(self.step_text.clone(), |col, step| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(c.muted)
                        .child(Spinner::new().small())
                        .child(step),
                )
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("new-prefix-cancel")
                            .ghost()
                            .rounded_full()
                            .label(t("manage.wine.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(cancel) = &this.creating {
                                    cancel.cancel();
                                } else {
                                    window.close_dialog(cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("new-prefix-create")
                            .primary()
                            .rounded_full()
                            .icon(IconName::FolderPlus)
                            .loading(busy)
                            .disabled(busy)
                            .label(t("manage.wine.prefixes.new.create_cta"))
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}
