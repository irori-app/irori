//! Visual section-card editor and raw text editor panes for `mod_store/config.rs`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_services_mods::{ModConfigDocument, ModConfigValue};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, DisclosureRow, SettingRow, divided_stack, inline_empty_state,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, cap_btn_xs, cap_icon_btn, capsule_input, info_tip, muted_xs, notify_success,
    row_between,
};

use super::super::{ModStoreSection, ui};

fn config_capsule_input(
    state: &Entity<InputState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = !disabled && state.focus_handle(cx).is_focused(window);
    let c = UiColors::of(cx);
    let border = if focused {
        c.primary.opacity(0.65)
    } else {
        c.hairline
    };
    let input = Input::new(state)
        .appearance(false)
        .small()
        .font_family(cx.theme().mono_font_family.clone())
        .disabled(disabled);
    h_flex()
        .w_full()
        .h(rems(1.9))
        .px_3()
        .items_center()
        .rounded_full()
        .bg(c.bg.opacity(0.50))
        .border_1()
        .border_color(border)
        .when(disabled, |el| el.opacity(0.6))
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

impl ModStoreSection {
    pub(super) fn render_config_raw(
        &self,
        doc: &ModConfigDocument,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let line_count = self
            .config_raw_input
            .read(cx)
            .value()
            .lines()
            .count()
            .max(1);
        let dirty = self.config_raw_dirty;

        let bar = || {
            row_between()
                .flex_shrink_0()
                .gap_2()
                .px_3()
                .bg(c.bg.opacity(0.30))
                .border_color(c.hairline)
        };
        surface_box(cx)
            .flex()
            .flex_col()
            .w_full()
            .min_h(rems(12.))
            .when(self.detail_page.is_none(), |el| {
                el.flex_1().max_h(rems(32.))
            })
            .when(self.detail_page.is_some(), |el| el.h(rems(24.)))
            .overflow_hidden()
            .child(
                bar()
                    .py_2()
                    .border_b_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(ui::neutral_badge(
                                t_args(
                                    "manage.mod_store.config.lines_count",
                                    &[("count", &line_count.to_string())],
                                ),
                                None,
                                true,
                                cx,
                            ))
                            .when(dirty && self.editor.pending.is_none(), |row| {
                                row.child(ui::tonal_badge(
                                    t("manage.mod_store.config.unsaved"),
                                    c.warning,
                                    None,
                                    cx,
                                ))
                            }),
                    )
                    .child(cap_btn_xs(
                        "mod-cfg-copy-raw",
                        CapsuleBtnVariant::Ghost,
                        Some(IconName::Copy),
                        t("manage.mod_store.config.copy"),
                        cx.listener(|this, _, w, cx| {
                            let text = this.config_raw_input.read(cx).value().to_string();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            notify_success(t("manage.mod_store.config.copied"), w, cx);
                        }),
                    )),
            )
            .child(
                div().w_full().flex_1().min_h_0().overflow_hidden().child(
                    Editor::new(&self.config_raw_input)
                        .h_full()
                        .appearance(false)
                        .bordered(false)
                        .disabled(running),
                ),
            )
            .child(
                bar()
                    .py_2()
                    .border_t_1()
                    .debug_selector(|| "mod-config-footer".into())
                    .child(
                        muted_xs(doc.label.clone(), cx)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .when(dirty && self.editor.pending.is_none(), |row| {
                                row.child(CapsuleBtn {
                                    disabled: running,
                                    ..cap_btn(
                                        "mod-cfg-discard-raw",
                                        CapsuleBtnVariant::Ghost,
                                        Some(IconName::Undo2),
                                        t("manage.mod_store.config.discard"),
                                        cx.listener(|this, _, w, cx| this.discard_raw(w, cx)),
                                    )
                                })
                            })
                            .child(CapsuleBtn {
                                disabled: running
                                    || !dirty
                                    || self.editor.saving
                                    || self.editor.pending.is_some(),
                                ..cap_btn(
                                    "mod-cfg-save-raw",
                                    CapsuleBtnVariant::Primary,
                                    Some(IconName::Save),
                                    t("manage.mod_store.config.save_raw"),
                                    cx.listener(|this, _, w, cx| this.save_raw(w, cx)),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn visual_tools(
        &self,
        visible: Vec<usize>,
        changed: usize,
        count_text: gpui_kit::SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let fold = visible.iter().any(|ix| !self.editor.collapsed.contains(ix));
        row_between()
            .flex_wrap()
            .gap_3()
            .child(div().flex_1().min_w(rems(11.)).child(capsule_input(
                &self.config_search,
                Some(ui::search_icon(cx)),
                true,
                true,
                window,
                cx,
            )))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_wrap()
                    .when(changed > 0 || self.editor.only_modified, |bar| {
                        bar.child(
                            crate::common::tonal_pill_surface(
                                "cfg-modified",
                                self.editor.only_modified,
                                c.primary,
                                cx,
                            )
                            .child(t_args(
                                "manage.mod_store.picker.changed",
                                &[("count", &changed.to_string())],
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editor.only_modified = !this.editor.only_modified;
                                this.editor.collapsed.clear();
                                cx.notify();
                            })),
                        )
                    })
                    .when(!visible.is_empty(), |bar| {
                        bar.child(cap_btn_xs(
                            "cfg-fold",
                            CapsuleBtnVariant::Ghost,
                            None,
                            if fold {
                                t("manage.mod_store.picker.collapse")
                            } else {
                                t("manage.mod_store.picker.expand")
                            },
                            cx.listener(move |this, _, _, cx| {
                                for ix in &visible {
                                    if fold {
                                        this.editor.collapsed.insert(*ix);
                                    } else {
                                        this.editor.collapsed.remove(ix);
                                    }
                                }
                                cx.notify();
                            }),
                        ))
                    })
                    .child(ui::neutral_badge(count_text, None, false, cx))
                    .child(
                        crate::common::muted_xs(t("manage.mod_store.picker.autosave"), cx)
                            .text_color(c.success),
                    )
                    .child(info_tip(
                        "mod-cfg-autosave",
                        t("manage.mod_store.config.autosave_hint"),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn section_card(
        &self,
        doc: &ModConfigDocument,
        (six, section, matching): SectionMatches<'_>,
        layout: VisualLayout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let running = layout.running;
        let doc_path = &doc.path;
        let mono = cx.theme().mono_font_family.clone();
        let match_count = matching.len();
        let expanded = !self.editor.collapsed.contains(&six);
        let header = DisclosureRow::new(
            ElementId::Name(format!("cfg-section-{six}").into()),
            section.name.clone().into(),
            expanded,
            Box::new(cx.listener(move |this, _, _, cx| {
                if !this.editor.collapsed.remove(&six) {
                    this.editor.collapsed.insert(six);
                }
                cx.notify();
            })),
        )
        .icon(section_icon(&section.name))
        .summary(match_count.to_string().into());
        let card = surface_box(cx)
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(header);
        if !expanded {
            return card;
        }
        let rows: Vec<AnyElement> = matching
            .into_iter()
            .enumerate()
            .map(|(eix, entry)| {
                let (sec_name, key_name, p_save) =
                    (section.name.clone(), entry.key.clone(), doc_path.clone());
                let (p_reset, sec_reset, key_reset) =
                    (doc_path.clone(), section.name.clone(), entry.key.clone());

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
                        let input_w = match other {
                            ModConfigValue::Integer(_) | ModConfigValue::Float(_) => rems(8.5),
                            _ => rems(15.0),
                        };
                        match self
                            .config_entry_inputs
                            .get(&(section.name.clone(), entry.key.clone()))
                        {
                            Some(input) => div()
                                .w(input_w)
                                .child(config_capsule_input(input, running, window, cx))
                                .into_any_element(),
                            None => div()
                                .text_xs()
                                .font_family(mono.clone())
                                .child(entry.value.as_display_string())
                                .into_any_element(),
                        }
                    }
                };

                let reset = (entry.modified() && entry.original.is_some()).then(|| {
                    CapsuleBtn {
                        disabled: running,
                        ..cap_icon_btn(
                            ElementId::Name(format!("mod-cfg-rk-{six}-{eix}").into()),
                            Size::XSmall,
                            IconName::RotateCcw,
                            t("manage.mod_store.config.reset_key"),
                            cx.listener(move |this, _, w, cx| {
                                this.reset_key(
                                    p_reset.clone(),
                                    sec_reset.clone(),
                                    key_reset.clone(),
                                    w,
                                    cx,
                                );
                            }),
                        )
                    }
                    .into_any_element()
                });

                SettingRow {
                    help: entry
                        .comment
                        .as_deref()
                        .and_then(description)
                        .map(Into::into),
                    tooltip: Some((
                        format!("mod-cfg-{six}-{eix}").into(),
                        format!(
                            "{}\n{}",
                            entry.key,
                            entry.comment.as_deref().unwrap_or_default()
                        )
                        .trim()
                        .to_string()
                        .into(),
                    )),
                    changed_from_default: entry.modified(),
                    highlighted: entry.modified(),
                    stacked: layout.stacked && !matches!(entry.value, ModConfigValue::Bool(_)),
                    reset,
                    ..SettingRow::new(entry.label.clone().into(), control)
                }
                .into_any_element()
            })
            .collect();

        card.child(divided_stack(rows, cx))
    }
    pub(super) fn render_config_visual(
        &self,
        doc: &ModConfigDocument,
        vp_w: f32,
        running: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let needle = self
            .config_search
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let changed = doc
            .sections
            .iter()
            .flat_map(|s| &s.entries)
            .filter(|e| e.modified())
            .count();
        let total_entries: usize = doc.sections.iter().map(|s| s.entries.len()).sum();
        let filtered_sections: Vec<_> = doc
            .sections
            .iter()
            .enumerate()
            .filter_map(|(six, section)| {
                let matching: Vec<_> = section
                    .entries
                    .iter()
                    .filter(|e| !self.editor.only_modified || e.modified())
                    .filter(|e| {
                        needle.is_empty()
                            || e.key.to_ascii_lowercase().contains(&needle)
                            || e.label.to_ascii_lowercase().contains(&needle)
                            || section.name.to_ascii_lowercase().contains(&needle)
                            || e.comment
                                .as_deref()
                                .is_some_and(|cm| cm.to_ascii_lowercase().contains(&needle))
                    })
                    .collect();
                (!matching.is_empty()).then_some((six, section, matching))
            })
            .collect();
        let shown_entries: usize = filtered_sections.iter().map(|(_, _, m)| m.len()).sum();

        let count_text = if !self.editor.only_modified && needle.is_empty() {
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

        let visible = filtered_sections.iter().map(|(ix, _, _)| *ix).collect();
        let filter_row = self.visual_tools(visible, changed, count_text, window, cx);
        let bounded = self.detail_page.is_none();
        let col = v_flex()
            .w_full()
            .gap_2()
            .when(bounded, |el| el.flex_1().min_h(rems(12.)))
            .child(div().w_full().flex_shrink_0().child(filter_row));
        if filtered_sections.is_empty() {
            let clear = (!needle.is_empty() || self.editor.only_modified).then(|| {
                cap_btn_xs(
                    "mod-cfg-empty-clear",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::X),
                    t("manage.mod_store.clear_search"),
                    cx.listener(|this, _, w, cx| {
                        this.editor.only_modified = false;
                        this.config_search
                            .update(cx, |s, cx| s.set_value(String::new(), w, cx));
                        cx.notify();
                    }),
                )
                .into_any_element()
            });
            return col
                .child(surface_box(cx).w_full().child(inline_empty_state(
                    IconName::Search,
                    t("manage.mod_store.config.no_match"),
                    clear,
                    cx,
                )))
                .into_any_element();
        }

        let layout = VisualLayout {
            stacked: vp_w < 800.,
            running,
        };
        let section_cards = filtered_sections
            .into_iter()
            .map(|(six, section, entries)| {
                self.section_card(doc, (six, section, entries), layout, window, cx)
            });
        let sections = v_flex().w_full().gap_2().pb_2().children(section_cards);
        if bounded {
            col.child(
                div()
                    .id("mod-config-sections")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(sections),
            )
            .into_any_element()
        } else {
            col.child(sections).into_any_element()
        }
    }
}

#[derive(Clone, Copy)]
struct VisualLayout {
    stacked: bool,
    running: bool,
}
type SectionMatches<'a> = (
    usize,
    &'a irori_mods::config_editor::ConfigSection,
    Vec<&'a irori_mods::config_editor::ConfigEntry>,
);

fn description(comment: &str) -> Option<String> {
    let text = comment
        .lines()
        .map(|l| l.trim_start_matches('#').trim())
        .filter(|l| {
            ![
                "Setting type:",
                "Default value:",
                "Acceptable values:",
                "Acceptable value range:",
                "Multiple values can be set",
            ]
            .iter()
            .any(|k| l.starts_with(k))
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then(|| {
        if text.chars().count() > 155 {
            format!("{}…", text.chars().take(152).collect::<String>())
        } else {
            text
        }
    })
}
fn section_icon(section: &str) -> IconName {
    match section.split('.').next().unwrap_or(section) {
        "Caching" => IconName::HardDrive,
        "Chainloader" | "Preloader" => IconName::Zap,
        "Logging" | "Harmony" => IconName::FileText,
        _ => IconName::Layers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_metadata_only_in_summary() {
        assert_eq!(description("# Enable the cache.\n# Speeds up startup.\nSetting type: Boolean\nDefault value: true").as_deref(),Some("Enable the cache. Speeds up startup."));
        assert!(description("Default value: true").is_none());
        assert_eq!(
            description("🐧".repeat(160).as_str())
                .unwrap()
                .chars()
                .count(),
            153
        );
    }
}
