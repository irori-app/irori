//! Visual section-grouped Mod Config Editor (`.ini`, `.cfg`, `.json`, `.toml`)
//! with key search, humanized labels, comment help, per-key and full-file reset
//! via `.irori-default`, and a Raw code-editor tab.

use irori_services_mods::ModsServiceExt as _;
mod editor;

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
use irori_ui::style::{TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::{hover_wash, icon_halo, surface_box};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{
    cap_icon_btn, muted_xs, notify_success, segmented_pill, segmented_track, tonal_pill_surface,
};

use super::detail_page::ModDetailTab;
use super::{ModStoreSection, ModStoreSubView, ui};

fn config_file_name(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback)
        .to_string()
}

impl ModStoreSection {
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
        self.selected_config = Some(path.clone());
        let b = backend(cx).clone();
        let task = run(cx, async move { b.read_mod_config(path, label).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(doc) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    if this.configs_gen != generation {
                        return;
                    }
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
        let task = run(cx, make_fut(backend(cx), path.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| match res {
                Ok(_) => {
                    if let Some(msg) = success_msg {
                        notify_success(msg, w, cx);
                    }
                    this.open_config_file(path, label, w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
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
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let hover = hover_wash(cx);
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let running = self.is_selected_running(cx);
        let vis = irori_ui::style::visible_size(window);
        let vp_w: f32 = vis.width.into();
        let vp_h: f32 = vis.height.into();
        let use_sidebar = self.config_files.len() > 1 && vp_w >= 1120.0;

        if self.config_files.is_empty() {
            return ui::empty_surface(t("manage.mod_store.config.empty"), cx).into_any_element();
        }

        let sidebar: Option<AnyElement> = use_sidebar.then(|| {
            let count_str = self.config_files.len().to_string();
            let heading = t_args(
                "manage.mod_store.config.files_heading",
                &[("count", count_str.as_str())],
            );
            let file_items = self.config_files.iter().enumerate().map(|(ix, f)| {
                let active = self.selected_config.as_ref() == Some(&f.path);
                let (path, label) = (f.path.clone(), f.label.clone());
                let short_name = config_file_name(&f.path, &f.label);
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
                    .rounded(radius)
                    .border_1()
                    .cursor_pointer()
                    .when(active, |r| {
                        r.bg(c.primary.opacity(0.16))
                            .border_color(c.primary.opacity(0.55))
                    })
                    .when(!active, |r| {
                        r.border_color(gpui_kit::transparent_black())
                            .hover(move |s| s.bg(hover))
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_config_file(path.clone(), label.clone(), w, cx);
                    }))
                    .child(
                        Icon::new(IconName::FileText)
                            .xsmall()
                            .text_color(if active { active_fg } else { c.muted }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .when(active, |el| el.font_semibold())
                                    .when(!active, |el| el.font_medium())
                                    .truncate()
                                    .text_color(if active { active_fg } else { c.fg.opacity(0.9) })
                                    .child(short_name),
                            )
                            .when(!parent_hint.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(c.muted.opacity(0.8))
                                        .child(parent_hint),
                                )
                            }),
                    )
            });
            surface_box(cx)
                .flex()
                .flex_col()
                .w(rems(19.0))
                .flex_shrink_0()
                .overflow_hidden()
                .child(
                    div()
                        .px_3p5()
                        .py_2p5()
                        .bg(c.bg.opacity(0.30))
                        .border_b_1()
                        .border_color(c.hairline)
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted)
                        .child(heading),
                )
                .child(max_h_scroll(
                    "mod-cfg-sidebar-list",
                    rems(((vp_h / 16.0) - 16.0).clamp(20.0, 44.0)),
                    v_flex().w_full().p_1p5().gap_1().children(file_items),
                ))
                .into_any_element()
        });

        let mut col = v_flex().flex_1().min_w_0().w_full().gap_3p5().pb_6();
        if self.config_files.len() > 1 && !use_sidebar {
            let file_pills = self.config_files.iter().enumerate().map(|(ix, f)| {
                let active = self.selected_config.as_ref() == Some(&f.path);
                let (path, label) = (f.path.clone(), f.label.clone());
                let short_name = config_file_name(&f.path, &f.label);
                let tip = SharedString::from(f.label.clone());
                tonal_pill_surface(
                    ElementId::Name(format!("mod-cfg-file-{ix}").into()),
                    active,
                    c.primary,
                    cx,
                )
                .tooltip(move |w, cx| crate::common::plain_tooltip(tip.clone(), w, cx))
                .child(Icon::new(IconName::FileText).xsmall())
                .child(SharedString::from(short_name))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.open_config_file(path.clone(), label.clone(), w, cx);
                }))
            });
            col = col.child(
                surface_box(cx)
                    .flex()
                    .flex_row()
                    .w_full()
                    .flex_wrap()
                    .gap_1p5()
                    .p_2()
                    .children(file_pills),
            );
        }

        let wrap_layout = |pane: AnyElement| -> AnyElement {
            match sidebar {
                Some(side) => h_flex()
                    .w_full()
                    .items_start()
                    .gap_4()
                    .child(side)
                    .child(pane)
                    .into_any_element(),
                None => pane,
            }
        };

        let Some(doc) = &self.config_doc else {
            return wrap_layout(col.into_any_element());
        };

        let file_name = config_file_name(&doc.path, &doc.label);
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
                            this.config_raw_mode = raw;
                            cx.notify();
                        }
                    }))
            }));

        let header = surface_box(cx)
            .flex()
            .flex_row()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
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
                                            .child(file_name),
                                    )
                                    .child(ui::neutral_badge(format_badge, None, true, cx)),
                            )
                            .child(muted_xs(doc.label.clone(), cx).truncate()),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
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
                    .when(doc.has_default_backup, |r| {
                        r.child(
                            Button::new("mod-cfg-reset-all")
                                .outline()
                                .danger()
                                .xsmall()
                                .rounded_full()
                                .icon(IconName::RotateCcw)
                                .disabled(running)
                                .label(t("manage.mod_store.config.reset_all"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.reset_file(reset_path.clone(), w, cx);
                                })),
                        )
                    })
                    .child(mode_switch),
            );

        let body = if self.config_raw_mode {
            self.render_config_raw(doc, vp_h, running, cx)
        } else {
            self.render_config_visual(doc, vp_w, running, window, cx)
        };
        wrap_layout(col.child(header).child(body).into_any_element())
    }
}
