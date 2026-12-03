//! Visual section-grouped Mod Config Editor (`.ini`, `.cfg`, `.json`, `.toml`)
//! with key search, humanized labels, comment help, per-key and full-file reset
//! via `.irori-default`, and a Raw code-editor tab.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_services::{ModConfigDocument, ModConfigValue};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use super::ModStoreSection;

impl ModStoreSection {
    pub(super) fn load_configs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_game.clone() else {
            self.config_files.clear();
            self.config_doc = None;
            self.config_raw_dirty = false;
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
                        this.config_raw_dirty = false;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn open_config_file(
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
        self.config_raw_dirty = false;
        self.config_raw_input
            .update(cx, |s, cx| s.set_value(doc.raw_text.clone(), window, cx));
        self.config_entry_inputs.clear();
        self.config_entry_subs.clear();
        let path = doc.path.clone();
        for section in &doc.sections {
            for entry in &section.entries {
                if matches!(entry.value, ModConfigValue::Bool(_)) {
                    continue;
                }
                let orig_val = entry.value.as_display_string();
                let sec_name = section.name.clone();
                let key_name = entry.key.clone();
                let template = entry.value.clone();
                let p = path.clone();
                let input = cx.new(|cx| {
                    let mut s = InputState::new(window, cx);
                    s.set_value(orig_val.clone(), window, cx);
                    s
                });
                let sub =
                    cx.subscribe_in(&input, window, move |this, state, e: &InputEvent, w, cx| {
                        if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            let raw = state.read(cx).value().to_string();
                            if raw.trim() == orig_val.trim() {
                                return;
                            }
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
                self.config_entry_subs.push(sub);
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

    fn discard_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(raw_text) = self.config_doc.as_ref().map(|d| d.raw_text.clone()) else {
            return;
        };
        self.config_raw_dirty = false;
        self.config_raw_input
            .update(cx, |s, cx| s.set_value(raw_text, window, cx));
        cx.notify();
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.is_selected_running(cx);
        let vp_w: f32 = window.viewport_size().width.into();
        let vp_h: f32 = window.viewport_size().height.into();
        let use_sidebar = self.config_files.len() > 1 && vp_w >= 1120.0;

        if self.config_files.is_empty() {
            return div()
                .w_full()
                .p_6()
                .rounded(theme.radius)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("manage.mod_store.config.empty"))
                .into_any_element();
        }

        let sidebar: Option<AnyElement> = if use_sidebar {
            let count_str = self.config_files.len().to_string();
            let heading = t_args(
                "manage.mod_store.config.files_heading",
                &[("count", count_str.as_str())],
            );
            let file_items = self.config_files.iter().enumerate().map(|(ix, f)| {
                let active = self.selected_config.as_ref() == Some(&f.path);
                let path = f.path.clone();
                let label = f.label.clone();
                let short_name = f
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&f.label)
                    .to_string();
                let parent_hint = f
                    .label
                    .rsplit_once('/')
                    .map(|(dir, _)| dir.to_string())
                    .unwrap_or_default();
                h_flex()
                    .id(ElementId::Name(format!("mod-cfg-side-{ix}").into()))
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .when(active, |r| {
                        r.bg(theme.foreground.opacity(0.12))
                            .border_1()
                            .border_color(theme.foreground.opacity(0.22))
                    })
                    .when(!active, |r| r.hover(|s| s.bg(theme.muted.opacity(0.6))))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_config_file(path.clone(), label.clone(), w, cx);
                    }))
                    .child(
                        Icon::new(IconName::FileText)
                            .xsmall()
                            .text_color(if active {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .truncate()
                                    .text_color(if active {
                                        theme.foreground
                                    } else {
                                        theme.foreground.opacity(0.9)
                                    })
                                    .child(short_name),
                            )
                            .when(!parent_hint.is_empty(), |c| {
                                c.child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme.muted_foreground.opacity(0.8))
                                        .child(parent_hint),
                                )
                            }),
                    )
            });
            Some(
                v_flex()
                    .w(rems(19.0))
                    .flex_shrink_0()
                    .rounded(theme.radius)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(
                        div()
                            .px_3()
                            .py_2p5()
                            .bg(theme.background.opacity(0.35))
                            .border_b_1()
                            .border_color(theme.border)
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(heading),
                    )
                    .child(
                        v_flex()
                            .id("mod-cfg-sidebar-list")
                            .max_h(rems(((vp_h / 16.0) - 16.0).clamp(20.0, 44.0)))
                            .overflow_y_scrollbar()
                            .p_1p5()
                            .gap_1()
                            .children(file_items),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut col = v_flex().flex_1().min_w_0().w_full().gap_4().pb_6();

        if self.config_files.len() > 1 && !use_sidebar {
            let file_pills = self.config_files.iter().enumerate().map(|(ix, f)| {
                let active = self.selected_config.as_ref() == Some(&f.path);
                let path = f.path.clone();
                let label = f.label.clone();
                let short_name = f
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&f.label)
                    .to_string();
                Button::new(ElementId::Name(format!("mod-cfg-file-{ix}").into()))
                    .xsmall()
                    .rounded(gpui_kit::px(999.0))
                    .icon(IconName::FileText)
                    .when(active, |b| b.outline())
                    .when(!active, |b| b.ghost())
                    .label(SharedString::from(short_name))
                    .tooltip(SharedString::from(f.label.clone()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_config_file(path.clone(), label.clone(), w, cx);
                    }))
            });
            col = col.child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .p_1p5()
                    .rounded(theme.radius)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .children(file_pills),
            );
        }

        let wrap_layout = |pane: AnyElement| -> AnyElement {
            if let Some(side) = sidebar {
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_4()
                    .child(side)
                    .child(pane)
                    .into_any_element()
            } else {
                pane
            }
        };

        let Some(doc) = &self.config_doc else {
            return wrap_layout(col.into_any_element());
        };

        let file_name = doc
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&doc.label)
            .to_string();
        let format_badge = doc
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "CFG".to_string());
        let folder_path = doc
            .path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| doc.path.clone());
        let reset_path = doc.path.clone();

        // Top file header bar + Visual / Raw segmented switcher
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(
                        Icon::new(IconName::FileText)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child(file_name),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(theme.radius)
                                            .bg(theme.background.opacity(0.6))
                                            .border_1()
                                            .border_color(theme.border)
                                            .text_xs()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_color(theme.muted_foreground)
                                            .child(format_badge),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(doc.label.clone()),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("mod-cfg-open-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .tooltip(t("manage.mod_store.config.open_folder"))
                            .on_click(move |_, _, cx| cx.open_with_system(&folder_path)),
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
                    })
                    .child(
                        CapsuleTabs::new("mod-cfg-mode")
                            .selected_index(usize::from(self.config_raw_mode))
                            .children([
                                CapsuleTab::new(t("manage.mod_store.config.visual"))
                                    .icon(IconName::SlidersHorizontal),
                                CapsuleTab::new(t("manage.mod_store.config.raw"))
                                    .icon(IconName::Terminal),
                            ])
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                let raw = *ix == 1;
                                if this.config_raw_mode != raw {
                                    this.config_raw_mode = raw;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        col = col.child(header);

        if self.config_raw_mode {
            let line_count = self
                .config_raw_input
                .read(cx)
                .value()
                .lines()
                .count()
                .max(1);
            let lines_label = t_args(
                "manage.mod_store.config.lines_count",
                &[("count", &line_count.to_string())],
            );
            let dirty = self.config_raw_dirty;
            let editor_h = rems(((vp_h / 16.0) - 21.0).clamp(22.0, 42.0));

            return wrap_layout(
                col.child(
                    v_flex()
                        .w_full()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(theme.border)
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_2()
                                .bg(theme.background.opacity(0.35))
                                .border_b_1()
                                .border_color(theme.border)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(lines_label),
                                        )
                                        .when(dirty, |row| {
                                            row.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(theme.radius)
                                                    .bg(theme.warning.opacity(0.18))
                                                    .text_xs()
                                                    .text_color(theme.warning)
                                                    .child(t("manage.mod_store.config.unsaved")),
                                            )
                                        }),
                                )
                                .child(
                                    Button::new("mod-cfg-copy-raw")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Copy)
                                        .label(t("manage.mod_store.config.copy"))
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            let text =
                                                this.config_raw_input.read(cx).value().to_string();
                                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                                            w.push_notification(
                                                Notification::success(t(
                                                    "manage.mod_store.config.copied",
                                                )),
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(
                            div().w_full().overflow_hidden().child(
                                Editor::new(&self.config_raw_input)
                                    .h(editor_h)
                                    .bordered(false)
                                    .disabled(running),
                            ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_2p5()
                                .bg(theme.background.opacity(0.35))
                                .border_t_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .truncate()
                                        .child(doc.label.clone()),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .when(dirty, |row| {
                                            row.child(
                                                Button::new("mod-cfg-discard-raw")
                                                    .ghost()
                                                    .small()
                                                    .icon(IconName::Undo2)
                                                    .disabled(running)
                                                    .label(t("manage.mod_store.config.discard"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.discard_raw(w, cx);
                                                    })),
                                            )
                                        })
                                        .child(
                                            Button::new("mod-cfg-save-raw")
                                                .primary()
                                                .small()
                                                .icon(IconName::Save)
                                                .disabled(running || !dirty)
                                                .label(t("manage.mod_store.config.save_raw"))
                                                .on_click(cx.listener(|this, _, w, cx| {
                                                    this.save_raw(w, cx);
                                                })),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
            );
        }

        // Visual mode: filter bar + section cards
        let needle = self
            .config_search
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let total_entries: usize = doc.sections.iter().map(|s| s.entries.len()).sum();
        let filtered_sections: Vec<_> = doc
            .sections
            .iter()
            .enumerate()
            .filter_map(|(six, section)| {
                let matching: Vec<_> = section
                    .entries
                    .iter()
                    .filter(|e| {
                        needle.is_empty()
                            || e.key.to_ascii_lowercase().contains(&needle)
                            || e.label.to_ascii_lowercase().contains(&needle)
                            || section.name.to_ascii_lowercase().contains(&needle)
                            || e.comment
                                .as_deref()
                                .is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
                    })
                    .collect();
                (!matching.is_empty()).then_some((six, section, matching))
            })
            .collect();
        let shown_entries: usize = filtered_sections.iter().map(|(_, _, m)| m.len()).sum();

        let count_text = if needle.is_empty() {
            t_args(
                "manage.mod_store.config.entries_count",
                &[("count", &total_entries.to_string())],
            )
        } else {
            t_args(
                "manage.mod_store.config.entries_filtered",
                &[
                    ("shown", &shown_entries.to_string()),
                    ("total", &total_entries.to_string()),
                ],
            )
        };

        let filter_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div().w(rems(24.0)).child(
                    Input::new(&self.config_search)
                        .px_3()
                        .prefix(
                            div().pl_1().pr_0p5().flex().items_center().child(
                                Icon::new(IconName::Search)
                                    .xsmall()
                                    .text_color(theme.muted_foreground.opacity(0.85)),
                            ),
                        )
                        .cleanable(true)
                        .rounded_full(),
                ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(count_text),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.8))
                            .child(t("manage.mod_store.config.autosave_hint")),
                    ),
            );
        col = col.child(filter_row);

        if filtered_sections.is_empty() {
            return wrap_layout(
                col.child(
                    v_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .p_5()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(t("manage.mod_store.config.no_match")),
                        )
                        .when(!needle.is_empty(), |box_| {
                            box_.child(
                                Button::new("mod-cfg-empty-clear")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::X)
                                    .label(t("manage.mod_store.clear_search"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.config_search
                                            .update(cx, |s, cx| s.set_value(String::new(), w, cx));
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .into_any_element(),
            );
        }

        let has_backup = doc.has_default_backup;
        let doc_path = doc.path.clone();
        let multi_col_sections = vp_w >= 1650.0 && filtered_sections.len() > 1;
        let mut section_cards = Vec::with_capacity(filtered_sections.len());

        for (six, section, matching) in filtered_sections {
            let match_count = matching.len();
            let mut sec_box = v_flex()
                .w_full()
                .rounded(theme.radius)
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_2p5()
                        .bg(theme.background.opacity(0.35))
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(section.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(match_count.to_string()),
                        ),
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
                    other => {
                        let input_width = match other {
                            ModConfigValue::Integer(_) | ModConfigValue::Float(_) => rems(8.5),
                            _ => rems(15.0),
                        };
                        match self
                            .config_entry_inputs
                            .get(&(section.name.clone(), entry.key.clone()))
                        {
                            Some(input) => div()
                                .w(input_width)
                                .child(
                                    Input::new(input)
                                        .small()
                                        .font_family(theme.mono_font_family.clone())
                                        .disabled(running),
                                )
                                .into_any_element(),
                            None => div()
                                .text_xs()
                                .font_family(theme.mono_font_family.clone())
                                .child(entry.value.as_display_string())
                                .into_any_element(),
                        }
                    }
                };

                sec_box = sec_box.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_6()
                        .px_4()
                        .py_3()
                        .when(eix > 0, |r| {
                            r.border_t_1().border_color(theme.border.opacity(0.45))
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_medium()
                                                .text_color(theme.foreground)
                                                .child(entry.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_color(theme.muted_foreground.opacity(0.75))
                                                .child(entry.key.clone()),
                                        ),
                                )
                                .when_some(entry.comment.clone(), |c, text| {
                                    c.child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(text),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .child(control)
                                .when(has_backup, |r| {
                                    r.child(
                                        Button::new(ElementId::Name(
                                            format!("mod-cfg-rk-{six}-{eix}").into(),
                                        ))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::RotateCcw)
                                        .disabled(running)
                                        .tooltip(t("manage.mod_store.config.reset_key"))
                                        .on_click(
                                            cx.listener(move |this, _, w, cx| {
                                                this.reset_key(
                                                    p_reset.clone(),
                                                    sec_reset.clone(),
                                                    key_reset.clone(),
                                                    w,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                }),
                        ),
                );
            }
            section_cards.push(sec_box);
        }

        if multi_col_sections {
            col = col.child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(2)
                    .items_start()
                    .gap_4()
                    .children(section_cards),
            );
        } else {
            col = col.children(section_cards);
        }

        wrap_layout(col.into_any_element())
    }
}
