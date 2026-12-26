//! Visual section-grouped Mod Config Editor (`.ini`, `.cfg`, `.json`, `.toml`)
//! with key search, humanized labels, comment help, per-key and full-file reset
//! via `.irori-default`, and a Raw code-editor tab.

use irori_services_mods::ModsServiceExt as _;
mod editor;
mod files;

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services_mods::{ModConfigDocument, ModConfigValue};
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};

use irori_ui::surface::{icon_halo, surface_box};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{cap_icon_btn, muted_xs, notify_success, segmented_pill, segmented_track};

use super::detail_page::ModDetailTab;
use super::{ModStoreSection, ModStoreSubView, ui};

/// Preserve punctuation in filenames and keys while matching diacritics.
fn config_term(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        irori_core::text::fold_char(c, |ch| out.push(ch));
    }
    out
}

fn config_file_name(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback)
        .to_string()
}

type Continue = Box<dyn FnOnce(&mut ModStoreSection, &mut Window, &mut Context<ModStoreSection>)>;
#[derive(Default)]
pub(super) struct Session {
    pub(super) side: bool,
    pub(super) revision: u64,
    pub(super) pending: Option<Continue>,
    chain: Option<futures::channel::oneshot::Receiver<()>>,
    saving: bool,
    only_modified: bool,
    show_files: bool,
    collapsed: std::collections::HashSet<usize>,
}
impl ModStoreSection {
    fn config_files_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .child(crate::common::cap_btn(
                "mods-show-files",
                irori_ui::components::CapsuleBtnVariant::Outline,
                Some(if self.editor.show_files {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                }),
                t_args(
                    "manage.mod_store.config.files_heading",
                    &[("count", &self.config_files.len().to_string())],
                ),
                cx.listener(|this, _, _, cx| {
                    this.editor.show_files = !this.editor.show_files;
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    pub(super) fn guard_editor(
        &mut self,
        next: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.compact_picker = false;
        self.editor.show_files = false;
        self.editor.pending = Some(Box::new(next));
        cx.notify();
    }
    pub(super) fn close_side(&mut self, cx: &mut Context<Self>) {
        if self.config_raw_dirty {
            self.guard_editor(|s, _, c| s.close_side(c), cx);
            return;
        }
        self.editor.side = false;
        cx.notify()
    }
    pub(super) fn editor_guard_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::common::cap_btn;
        use irori_ui::components::CapsuleBtnVariant as V;
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(muted_xs(
                t_args(
                    "manage.mod_store.config.leave",
                    &[(
                        "file",
                        &self
                            .selected_config
                            .as_ref()
                            .map(|p| config_file_name(p, ""))
                            .unwrap_or_default(),
                    )],
                ),
                cx,
            ))
            .child(cap_btn(
                "continue-edit",
                V::Ghost,
                None,
                t("manage.mod_store.config.stay"),
                cx.listener(|s, _, _, cx| {
                    s.editor.pending = None;
                    cx.notify()
                }),
            ))
            .child(cap_btn(
                "drop-edit",
                V::Outline,
                None,
                t("manage.mod_store.config.leave_discard"),
                cx.listener(|s, _, w, cx| {
                    s.discard_raw(w, cx);
                    if let Some(next) = s.editor.pending.take() {
                        next(s, w, cx)
                    }
                }),
            ))
            .child(CapsuleBtn {
                disabled: self.editor.saving || self.is_selected_running(cx),
                ..cap_btn(
                    "save-edit",
                    V::Primary,
                    Some(IconName::Check),
                    t("manage.mod_store.config.leave_save"),
                    cx.listener(|s, _, w, cx| s.save_raw(w, cx)),
                )
            })
            .into_any_element()
    }

    pub(super) fn load_configs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.configs_gen = self.configs_gen.wrapping_add(1);
        let generation = self.configs_gen;
        if self.selected_game.is_none() {
            self.clear_config_state();
            return;
        }
        self.spawn_game_op(
            |b, id| async move { b.list_mod_configs(&id).await },
            move |this, res, w, cx| {
                let Ok(files) = res else {
                    return;
                };
                if this.configs_gen != generation {
                    return;
                }
                this.config_files = files;
                if this.config_raw_dirty {
                    cx.notify();
                    return;
                }
                let open_target =
                    if this.sub_view == ModStoreSubView::Config && this.detail_page.is_none() {
                        this.selected_config
                            .as_ref()
                            .and_then(|p| this.config_files.iter().find(|f| &f.path == p))
                            .or_else(|| this.config_files.first())
                            .cloned()
                    } else if let Some(d) = &this.detail_page
                        && d.tab == ModDetailTab::Configuration
                    {
                        this.config_file_for_mod(&d.card.name).cloned()
                    } else {
                        None
                    };
                if let Some(f) = open_target {
                    this.open_config_file(f.path, f.label, w, cx);
                } else if this.config_files.is_empty() {
                    this.selected_config = None;
                    this.config_doc = None;
                    this.config_raw_dirty = false;
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn open_config_file(
        &mut self,
        path: PathBuf,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.configs_gen = self.configs_gen.wrapping_add(1);
        let generation = self.configs_gen;
        if self.config_raw_dirty {
            if self.selected_config.as_ref() != Some(&path) {
                self.guard_editor(move |s, w, c| s.open_config_file(path, label, w, c), cx);
            }
            return;
        }
        self.editor.show_files = false;
        if self.selected_config.as_ref() != Some(&path) {
            self.config_doc = None;
            self.editor.only_modified = false;
            self.editor.collapsed.clear();
            self.config_raw_mode = false;
            self.config_search
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
        let revision = self.editor.revision;
        self.selected_config = Some(path.clone());
        let b = backend(cx).clone();
        let task = run(cx, async move { b.read_mod_config(path, label).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            {
                let _ = this.update_in(cx, |this, w, cx| {
                    if this.configs_gen != generation
                        || this.editor.revision != revision
                        || this.config_raw_dirty
                    {
                        return;
                    }
                    let doc = match result {
                        Ok(d) => d,
                        Err(e) => {
                            ui::push_error_toast(&e, w, cx);
                            return;
                        }
                    };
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
        for section in &doc.sections {
            for entry in &section.entries {
                if matches!(entry.value, ModConfigValue::Bool(_)) {
                    continue;
                }
                let orig_val = entry.value.as_display_string();
                let (sec_name, key_name, template, p) = (
                    section.name.clone(),
                    entry.key.clone(),
                    entry.value.clone(),
                    doc.path.clone(),
                );
                let input = cx.new(|cx| {
                    let mut s = InputState::new(window, cx);
                    s.set_value(orig_val.clone(), window, cx);
                    s
                });
                let sub =
                    cx.subscribe_in(&input, window, move |this, state, e: &InputEvent, w, cx| {
                        if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            let raw = state.read(cx).value().to_string();
                            if raw.trim() != orig_val.trim() {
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
                        }
                    });
                self.config_entry_subs.push(sub);
                self.config_entry_inputs
                    .insert((section.name.clone(), entry.key.clone()), input);
            }
        }
    }

    fn run_config_mutation<T: Send + 'static, Fut>(
        &mut self,
        path: PathBuf,
        success_msg: Option<SharedString>,
        make_fut: impl FnOnce(irori_services::Backend, PathBuf) -> Fut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        let label = self
            .config_doc
            .as_ref()
            .map(|d| d.label.clone())
            .unwrap_or_default();
        if self.is_selected_running(cx) {
            return;
        }
        let raw = self.config_raw_dirty;
        if raw && self.editor.saving {
            return;
        }
        self.editor.saving = true;
        self.editor.revision = self.editor.revision.wrapping_add(1);
        let revision = self.editor.revision;
        let game = self.selected_game.clone();
        let profile = self
            .mods_view
            .as_ref()
            .and_then(|v| v.list.active_profile.clone());
        let (sent, wait) = futures::channel::oneshot::channel();
        let previous = self.editor.chain.replace(wait);
        let operation = make_fut(backend(cx), path.clone());
        let task = run(cx, async move {
            if let Some(prev) = previous {
                let _previous_finished = prev.await;
            }
            let result = operation.await;
            let _next_waiting = sent.send(());
            result
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this
                    .editor
                    .chain
                    .as_mut()
                    .is_some_and(|wait| !matches!(wait.try_recv(), Ok(None)))
                {
                    this.editor.saving = false;
                    this.editor.chain = None;
                    cx.notify();
                }
                let current = this.selected_game == game
                    && this.selected_config.as_ref() == Some(&path)
                    && this.editor.revision == revision
                    && profile
                        == this
                            .mods_view
                            .as_ref()
                            .and_then(|v| v.list.active_profile.clone());
                match res {
                    Ok(_) => {
                        if !current {
                            return;
                        }
                        if raw {
                            this.config_raw_dirty = false;
                            if let Some(next) = this.editor.pending.take() {
                                next(this, w, cx);
                                return;
                            }
                        }

                        if let Some(msg) = success_msg {
                            notify_success(msg, w, cx);
                        }
                        this.open_config_file(path, label, w, cx);
                    }
                    Err(e) => {
                        if raw && let Some(err) = e.downcast_ref::<serde_json::Error>() {
                            irori_ui::toast::Toast::error(t_args(
                                "manage.mod_store.config.invalid_json",
                                &[
                                    ("line", &err.line().to_string()),
                                    ("column", &err.column().to_string()),
                                ],
                            ))
                            .push(w, cx);
                        } else {
                            ui::push_error_toast(&e, w, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn save_config_key(
        &mut self,
        path: PathBuf,
        section: String,
        key: String,
        value: ModConfigValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_config_mutation(
            path,
            None,
            move |b, p| async move { b.save_mod_config_key(p, section, key, value).await },
            window,
            cx,
        );
    }

    pub(super) fn save_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.config_doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        let raw = self.config_raw_input.read(cx).value().to_string();
        self.run_config_mutation(
            path,
            Some(t("manage.mod_store.config.saved")),
            move |b, p| async move { b.save_mod_config_raw(p, raw).await },
            window,
            cx,
        );
    }

    pub(super) fn discard_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(raw_text) = self.config_doc.as_ref().map(|d| d.raw_text.clone()) else {
            return;
        };
        self.config_raw_dirty = false;
        self.config_raw_input
            .update(cx, |s, cx| s.set_value(raw_text, window, cx));
        cx.notify();
    }

    pub(super) fn reset_key(
        &mut self,
        path: PathBuf,
        section: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_config_mutation(
            path,
            None,
            move |b, p| async move { b.reset_mod_config_key(p, section, key).await },
            window,
            cx,
        );
    }

    fn reset_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.config_raw_dirty {
            self.guard_editor(move |s, w, c| s.reset_file(path, w, c), cx);
            return;
        }
        self.run_config_mutation(
            path,
            Some(t("manage.mod_store.config.reset_done")),
            |b, p| async move { b.reset_mod_config_file(p).await },
            window,
            cx,
        );
    }

    pub(super) fn render_config_editor(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = self.is_selected_running(cx);
        let vis = irori_ui::style::visible_size(window);
        let vp_w: f32 = vis.width.into();
        let vp_w = if self.editor.side {
            vp_w.min(500.)
        } else {
            vp_w
        };
        let vp_h: f32 = vis.height.into();
        let use_sidebar =
            !self.editor.side && self.config_files.len() > 1 && ui::window_rem_width(window) >= 64.;

        if self.config_files.is_empty() {
            return ui::empty_surface(t("manage.mod_store.config.empty"), cx).into_any_element();
        }

        // The detail page owns a document scroll. Standalone and side editors
        // instead receive a bounded viewport from their parent.
        let bounded = self.detail_page.is_none();
        let sidebar = use_sidebar.then(|| self.file_picker(vp_h, window, cx));
        let short = vis.height < window.rem_size() * 41.;
        let mut col = v_flex()
            .flex_1()
            .min_w_0()
            .w_full()
            .gap_2()
            .when(short, |c| c.gap_1())
            .when(bounded, |el| el.h_full().min_h_0());
        if !self.editor.side && self.config_files.len() > 1 && !use_sidebar {
            col = col.child(self.config_files_toggle(cx));
            if self.editor.show_files || self.config_doc.is_none() {
                col = col.child(self.file_picker(0., window, cx));
                if bounded {
                    return col.into_any_element();
                }
            }
        }
        let wrap_layout = |pane: AnyElement| -> AnyElement {
            let layout = h_flex()
                .w_full()
                .max_w(rems(if use_sidebar { 83. } else { 66. }))
                .when(bounded, |el| el.h_full().min_h_0())
                .items_start()
                .gap_3()
                .children(sidebar)
                .child(pane);
            div()
                .w_full()
                .flex()
                .justify_center()
                .when(bounded, |el| el.h_full().min_h_0())
                .child(layout)
                .into_any_element()
        };

        let Some(doc) = &self.config_doc else {
            return wrap_layout(col.into_any_element());
        };

        let header = self.config_header(doc, short, running, cx);
        let body = if self.config_raw_mode {
            self.render_config_raw(doc, running, cx)
        } else {
            self.render_config_visual(doc, vp_w, running, window, cx)
        };
        wrap_layout(
            col.child(header)
                .children(
                    self.editor
                        .pending
                        .is_some()
                        .then(|| self.editor_guard_bar(cx)),
                )
                .child(body)
                .into_any_element(),
        )
    }
}

impl ModStoreSection {
    fn config_header(
        &self,
        doc: &ModConfigDocument,
        short: bool,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let file_name = files::title(&config_file_name(&doc.path, &doc.label));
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

        let mode_switch = self.mode_switch(cx);
        let header = surface_box(cx)
            .flex_shrink_0()
            .flex()
            .flex_row()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2()
            .when(short, |r| r.py_1())
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(IconName::FileText, c.primary, rems(1.85), cx))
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
                                            .text_color(c.fg)
                                            .min_w_0()
                                            .truncate()
                                            .child(file_name),
                                    )
                                    .child(ui::neutral_badge(format_badge, None, true, cx)),
                            )
                            .child(muted_xs(doc.label.clone(), cx).truncate()),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(CapsuleBtn {
                        compact: false,
                        ..cap_icon_btn(
                            "mod-cfg-open-folder",
                            Size::XSmall,
                            IconName::FolderOpen,
                            t("manage.mod_store.config.open_folder"),
                            move |_, _, cx| cx.open_with_system(&folder_path),
                        )
                    })
                    .when(doc.has_default_backup && !self.editor.side, |r| {
                        r.child(
                            Button::new("mod-cfg-reset-all")
                                .outline()
                                .danger()
                                .xsmall()
                                .rounded_full()
                                .icon(IconName::RotateCcw)
                                .disabled(running)
                                .label(t("manage.mod_store.config.reset_all"))
                                .on_click(cx.listener(move |_, _, w, cx| {
                                    let file = reset_path.clone();
                                    let section = cx.entity().downgrade();
                                    let spec = irori_ui::components::ConfirmModalSpec::new(
                                        "mod-reset-file",
                                        IconName::RotateCcw,
                                        t("manage.mod_store.config.reset_all"),
                                        t_args(
                                            "manage.mod_store.picker.restore",
                                            &[("file", &config_file_name(&file, ""))],
                                        ),
                                        t("manage.mod_store.cancel"),
                                        t("manage.mod_store.config.reset_all"),
                                    )
                                    .danger(true);
                                    irori_ui::components::open_confirm_modal(
                                        spec,
                                        std::rc::Rc::new(move |w, cx| {
                                            if let Err(err) = section.update(cx, |s, cx| {
                                                if s.selected_config.as_ref() == Some(&file)
                                                    && !s.is_selected_running(cx)
                                                {
                                                    s.reset_file(file.clone(), w, cx);
                                                }
                                            }) {
                                                tracing::debug!(
                                                    ?err,
                                                    "Mods view closed before action"
                                                );
                                            }
                                        }),
                                        w,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                    })
                    .child(mode_switch),
            );

        header.into_any_element()
    }
    fn mode_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let modes = [
            (
                "mod-cfg-mode-visual",
                false,
                IconName::SlidersHorizontal,
                t("manage.mod_store.config.visual"),
            ),
            (
                "mod-cfg-mode-raw",
                true,
                IconName::Terminal,
                t("manage.mod_store.config.raw"),
            ),
        ];
        let mode_switch = segmented_track(cx)
            .id("mod-cfg-mode")
            .children(modes.into_iter().map(|(id, raw, icon, label)| {
                segmented_pill(id, self.config_raw_mode == raw, c.primary, cx)
                    .child(Icon::new(icon).xsmall())
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.config_raw_mode != raw {
                            if this.config_raw_dirty {
                                this.guard_editor(
                                    move |s, _, c| {
                                        s.config_raw_mode = raw;
                                        c.notify()
                                    },
                                    cx,
                                );
                                return;
                            }
                            this.config_raw_mode = raw;
                            cx.notify();
                        }
                    }))
            }));

        mode_switch.into_any_element()
    }
}

#[cfg(test)]
mod narrow_tests {
    #[test]
    fn config_search_keeps_symbols_and_folds_diacritics() {
        assert_eq!(super::config_term("ILUMINAÇÃO_v2.cfg"), "iluminacao_v2.cfg");
        assert_ne!(super::config_term("a.b"), super::config_term("a_b"));
    }

    #[gpui_kit::test]
    fn pending_file_change_exposes_guard_in_compact_layout(cx: &mut gpui_kit::TestAppContext) {
        crate::ui_tests::setup(cx);
        let (mut vcx, section) = crate::ui_tests::open_root_window(cx, 960., 600., |w, c| {
            super::ModStoreSection::new(None, w, c)
        });
        vcx.update(|w, cx| {
            section.update(cx, |s, cx| {
                s.editor.show_files = true;
                s.selected_config = Some("one.json".into());
                s.config_raw_dirty = true;
                s.open_config_file("two.json".into(), "two".into(), w, cx);
                assert!(s.editor.pending.is_some());
                assert!(s.config_raw_dirty);
                assert_eq!(
                    s.selected_config.as_deref(),
                    Some(std::path::Path::new("one.json"))
                );
                assert!(!s.editor.show_files);
            });
        });
    }
}
