//! Visual section-grouped Mod Config Editor (`.ini`, `.cfg`, `.json`, `.toml`)
//! with key search, humanized labels, comment help, per-key and full-file reset
//! via `.irori-default`, and a Raw code-editor tab.

mod editor;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services::{ModConfigDocument, ModConfigValue};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::{hairline_color, hover_wash, icon_halo};
use irori_ui::{backend, run};

use crate::common::{notify_success, segmented_pill, segmented_track, tonal_pill_surface};

use super::detail_page::ModDetailTab;
use super::{ModStoreSection, ModStoreSubView, ui};

impl ModStoreSection {
    pub(super) fn load_configs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.configs_gen = self.configs_gen.wrapping_add(1);
        let generation = self.configs_gen;
        let Some(id) = self.selected_game.clone() else {
            self.clear_config_state();
            return;
        };
        let b = backend(cx).clone();
        let task = run(cx, async move { b.list_mod_configs(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(files) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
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

    pub(super) fn save_config_key(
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
                Err(e) => ui::push_error_toast(&e, w, cx),
            });
        })
        .detach();
    }

    pub(super) fn save_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    notify_success(t("manage.mod_store.config.saved"), w, cx);
                    this.open_config_file(p_reload, label, w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
            });
        })
        .detach();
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
                Err(e) => ui::push_error_toast(&e, w, cx),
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
                    notify_success(t("manage.mod_store.config.reset_done"), w, cx);
                    this.open_config_file(p_reload, label, w, cx);
                }
                Err(e) => ui::push_error_toast(&e, w, cx),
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
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let primary = theme.primary;
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        let running = self.is_selected_running(cx);
        let vp_w: f32 = window.viewport_size().width.into();
        let vp_h: f32 = window.viewport_size().height.into();
        let use_sidebar = self.config_files.len() > 1 && vp_w >= 1120.0;

        if self.config_files.is_empty() {
            return div()
                .w_full()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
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
                    .border_1()
                    .cursor_pointer()
                    .when(active, |r| {
                        r.bg(primary.opacity(0.16))
                            .border_color(primary.opacity(0.55))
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
                            .text_color(if active {
                                active_fg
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
                                    .when(active, |el| el.font_semibold())
                                    .when(!active, |el| el.font_medium())
                                    .truncate()
                                    .text_color(if active {
                                        active_fg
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
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(hairline)
                    .overflow_hidden()
                    .child(
                        div()
                            .px_3p5()
                            .py_2p5()
                            .bg(theme.background.opacity(0.30))
                            .border_b_1()
                            .border_color(hairline)
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(heading),
                    )
                    .child(max_h_scroll(
                        "mod-cfg-sidebar-list",
                        rems(((vp_h / 16.0) - 16.0).clamp(20.0, 44.0)),
                        v_flex().w_full().p_1p5().gap_1().children(file_items),
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut col = v_flex().flex_1().min_w_0().w_full().gap_3p5().pb_6();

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
                let tip = SharedString::from(f.label.clone());
                tonal_pill_surface(
                    ElementId::Name(format!("mod-cfg-file-{ix}").into()),
                    active,
                    primary,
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
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1p5()
                    .p_2()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(hairline)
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

        let mode_switch = segmented_track(cx)
            .id("mod-cfg-mode")
            .child(
                segmented_pill("mod-cfg-mode-visual", !self.config_raw_mode, primary, cx)
                    .child(Icon::new(IconName::SlidersHorizontal).xsmall())
                    .child(t("manage.mod_store.config.visual"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.config_raw_mode {
                            this.config_raw_mode = false;
                            cx.notify();
                        }
                    })),
            )
            .child(
                segmented_pill("mod-cfg-mode-raw", self.config_raw_mode, primary, cx)
                    .child(Icon::new(IconName::Terminal).xsmall())
                    .child(t("manage.mod_store.config.raw"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.config_raw_mode {
                            this.config_raw_mode = true;
                            cx.notify();
                        }
                    })),
            );

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(theme.radius_lg)
            .bg(theme.secondary)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(IconName::FileText, primary, rems(1.85), cx))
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
                                    .child(ui::neutral_badge(format_badge, None, true, cx)),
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
                            .rounded_full()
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
        col = col.child(header);

        let body = if self.config_raw_mode {
            self.render_config_raw(doc, vp_h, running, cx)
        } else {
            self.render_config_visual(doc, vp_w, running, window, cx)
        };
        wrap_layout(col.child(body).into_any_element())
    }
}
