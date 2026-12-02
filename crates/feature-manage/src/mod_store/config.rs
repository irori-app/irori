//! Visual section-grouped Mod Config Editor (`.ini`, `.cfg`, `.json`, `.toml`)
//! with key search, humanized labels, comment help, per-key and full-file reset
//! via `.irori-default`, and a Raw text tab.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_services::{ModConfigDocument, ModConfigValue};
use irori_ui::i18n::t;
use irori_ui::{backend, run};

use super::ModStoreSection;

impl ModStoreSection {
    pub(super) fn load_configs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            self.config_files.clear();
            self.config_doc = None;
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.list_mod_configs(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(files) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    this.config_files = files;
                    let target = this
                        .selected_config
                        .as_ref()
                        .and_then(|p| this.config_files.iter().find(|f| &f.path == p))
                        .or_else(|| this.config_files.first())
                        .cloned();
                    if let Some(f) = target {
                        this.open_config_file(f.path, f.label, w, cx);
                    } else {
                        this.selected_config = None;
                        this.config_doc = None;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_config_file(
        &mut self,
        path: PathBuf,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_config = Some(path.clone());
        let b = backend(cx).clone();
        let task = run(cx, async move { b.read_mod_config(path, label).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(doc) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    this.hydrate_config_inputs(&doc, w, cx);
                    this.config_doc = Some(doc);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn hydrate_config_inputs(
        &mut self,
        doc: &ModConfigDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config_raw_input
            .update(cx, |s, cx| s.set_value(doc.raw_text.clone(), window, cx));
        self.config_entry_inputs.clear();
        let path = doc.path.clone();
        for section in &doc.sections {
            for entry in &section.entries {
                if matches!(entry.value, ModConfigValue::Bool(_)) {
                    continue;
                }
                let val_str = entry.value.as_display_string();
                let sec_name = section.name.clone();
                let key_name = entry.key.clone();
                let template = entry.value.clone();
                let p = path.clone();
                let input = cx.new(|cx| {
                    let mut s = InputState::new(window, cx);
                    s.set_value(val_str, window, cx);
                    s
                });
                let sub =
                    cx.subscribe_in(&input, window, move |this, state, e: &InputEvent, w, cx| {
                        if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            let raw = state.read(cx).value().to_string();
                            let parsed = ModConfigValue::parse_like(&template, &raw);
                            this.save_config_key(
                                p.clone(),
                                sec_name.clone(),
                                key_name.clone(),
                                parsed,
                                w,
                                cx,
                            );
                        }
                    });
                self._subs.push(sub);
                self.config_entry_inputs
                    .insert((section.name.clone(), entry.key.clone()), input);
            }
        }
    }

    fn save_config_key(
        &mut self,
        path: PathBuf,
        section: String,
        key: String,
        value: ModConfigValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = self
            .config_doc
            .as_ref()
            .map(|d| d.label.clone())
            .unwrap_or_default();
        let b = backend(cx).clone();
        let p_reload = path.clone();
        let task = run(cx, async move {
            b.save_mod_config_key(path, section, key, value).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(()) => this.open_config_file(p_reload, label, w, cx),
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn save_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.config_doc else {
            return;
        };
        let path = doc.path.clone();
        let label = doc.label.clone();
        let raw = self.config_raw_input.read(cx).value().to_string();
        let b = backend(cx).clone();
        let p_reload = path.clone();
        let task = run(cx, async move { b.save_mod_config_raw(path, raw).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(()) => {
                    w.push_notification(
                        Notification::success(t("manage.mod_store.config.saved")),
                        cx,
                    );
                    this.open_config_file(p_reload, label, w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn reset_key(
        &mut self,
        path: PathBuf,
        section: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = self
            .config_doc
            .as_ref()
            .map(|d| d.label.clone())
            .unwrap_or_default();
        let b = backend(cx).clone();
        let p_reload = path.clone();
        let task = run(cx, async move {
            b.reset_mod_config_key(path, section, key).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(_) => this.open_config_file(p_reload, label, w, cx),
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    fn reset_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let label = self
            .config_doc
            .as_ref()
            .map(|d| d.label.clone())
            .unwrap_or_default();
        let b = backend(cx).clone();
        let p_reload = path.clone();
        let task = run(cx, async move { b.reset_mod_config_file(path).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(_) => {
                    w.push_notification(
                        Notification::success(t("manage.mod_store.config.reset_done")),
                        cx,
                    );
                    this.open_config_file(p_reload, label, w, cx);
                }
                Err(e) => w.push_notification(Notification::error(format!("{e:#}")), cx),
            });
        })
        .detach();
    }

    pub(super) fn render_config_editor(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.is_selected_running(cx);

        if self.config_files.is_empty() {
            return div()
                .p_6()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("manage.mod_store.config.empty"))
                .into_any_element();
        }

        let file_pills = self.config_files.iter().enumerate().map(|(ix, f)| {
            let active = self.selected_config.as_ref() == Some(&f.path);
            let path = f.path.clone();
            let label = f.label.clone();
            Button::new(ElementId::Name(format!("mod-cfg-file-{ix}").into()))
                .xsmall()
                .when(active, |b| b.primary())
                .when(!active, |b| b.outline())
                .label(SharedString::from(f.label.clone()))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.open_config_file(path.clone(), label.clone(), w, cx);
                }))
        });

        let mut col = v_flex()
            .w_full()
            .gap_3()
            .child(h_flex().w_full().flex_wrap().gap_1p5().children(file_pills));

        let Some(doc) = &self.config_doc else {
            return col.into_any_element();
        };

        let reset_path = doc.path.clone();
        let toolbar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .w(rems(16.0))
                    .child(Input::new(&self.config_search).small()),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("mod-cfg-visual")
                            .xsmall()
                            .when(!self.config_raw_mode, |b| b.primary())
                            .when(self.config_raw_mode, |b| b.outline())
                            .label(t("manage.mod_store.config.visual"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.config_raw_mode = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("mod-cfg-raw")
                            .xsmall()
                            .when(self.config_raw_mode, |b| b.primary())
                            .when(!self.config_raw_mode, |b| b.outline())
                            .label(t("manage.mod_store.config.raw"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.config_raw_mode = true;
                                cx.notify();
                            })),
                    )
                    .when(doc.has_default_backup, |r| {
                        r.child(
                            Button::new("mod-cfg-reset-all")
                                .outline()
                                .danger()
                                .xsmall()
                                .icon(IconName::RotateCcw)
                                .disabled(running)
                                .label(t("manage.mod_store.config.reset_all"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.reset_file(reset_path.clone(), w, cx);
                                })),
                        )
                    }),
            );
        col = col.child(toolbar);

        if self.config_raw_mode {
            return col
                .child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .w_full()
                                .h(rems(22.0))
                                .child(Textarea::new(&self.config_raw_input).h_full()),
                        )
                        .child(
                            h_flex().justify_end().child(
                                Button::new("mod-cfg-save-raw")
                                    .primary()
                                    .small()
                                    .disabled(running)
                                    .label(t("manage.mod_store.config.save_raw"))
                                    .on_click(cx.listener(|this, _, w, cx| this.save_raw(w, cx))),
                            ),
                        ),
                )
                .into_any_element();
        }

        let needle = self
            .config_search
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let has_backup = doc.has_default_backup;
        let doc_path = doc.path.clone();

        for (six, section) in doc.sections.iter().enumerate() {
            let matching: Vec<_> = section
                .entries
                .iter()
                .filter(|e| {
                    needle.is_empty()
                        || e.key.to_ascii_lowercase().contains(&needle)
                        || e.label.to_ascii_lowercase().contains(&needle)
                        || e.comment
                            .as_deref()
                            .is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
                })
                .collect();
            if matching.is_empty() {
                continue;
            }
            let mut sec_box = v_flex()
                .w_full()
                .rounded(theme.radius)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .p_3()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child(section.name.clone()),
                );

            for (eix, entry) in matching.into_iter().enumerate() {
                let sec_name = section.name.clone();
                let key_name = entry.key.clone();
                let p_save = doc_path.clone();
                let p_reset = doc_path.clone();
                let sec_reset = section.name.clone();
                let key_reset = entry.key.clone();

                let control: AnyElement = match &entry.value {
                    ModConfigValue::Bool(b) => {
                        Switch::new(ElementId::Name(format!("mod-cfg-b-{six}-{eix}").into()))
                            .checked(*b)
                            .disabled(running)
                            .on_click(cx.listener(move |this, checked: &bool, w, cx| {
                                this.save_config_key(
                                    p_save.clone(),
                                    sec_name.clone(),
                                    key_name.clone(),
                                    ModConfigValue::Bool(*checked),
                                    w,
                                    cx,
                                );
                            }))
                            .into_any_element()
                    }
                    _ => match self
                        .config_entry_inputs
                        .get(&(section.name.clone(), entry.key.clone()))
                    {
                        Some(input) => div()
                            .w(rems(12.0))
                            .child(Input::new(input).small().disabled(running))
                            .into_any_element(),
                        None => div()
                            .text_xs()
                            .child(entry.value.as_display_string())
                            .into_any_element(),
                    },
                };

                sec_box = sec_box.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .py_1()
                        .border_t_1()
                        .border_color(theme.border.opacity(0.5))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_sm().font_medium().child(entry.label.clone()))
                                .when_some(entry.comment.clone(), |c, text| {
                                    c.child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(text),
                                    )
                                }),
                        )
                        .child(h_flex().items_center().gap_1p5().child(control).when(
                            has_backup,
                            |r| {
                                r.child(
                                    Button::new(ElementId::Name(
                                        format!("mod-cfg-rk-{six}-{eix}").into(),
                                    ))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RotateCcw)
                                    .disabled(running)
                                    .tooltip(t("manage.mod_store.config.reset_key"))
                                    .on_click(cx.listener(
                                        move |this, _, w, cx| {
                                            this.reset_key(
                                                p_reset.clone(),
                                                sec_reset.clone(),
                                                key_reset.clone(),
                                                w,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            },
                        )),
                );
            }
            col = col.child(sec_box);
        }

        col.into_any_element()
    }
}
