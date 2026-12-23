//! Visual section-card editor and raw text editor panes for `mod_store/config.rs`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, Focusable as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::{ModConfigDocument, ModConfigValue};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, SettingRow, divided_stack, inline_empty_state,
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
        vp_h: f32,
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
        let editor_h = rems(((vp_h / 16.0) - 21.0).clamp(22.0, 42.0));

        let bar = || {
            row_between()
                .px_4()
                .bg(c.bg.opacity(0.30))
                .border_color(c.hairline)
        };
        surface_box(cx)
            .flex()
            .flex_col()
            .w_full()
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
                            .when(dirty, |row| {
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
                div().w_full().overflow_hidden().child(
                    Editor::new(&self.config_raw_input)
                        .h(editor_h)
                        .bordered(false)
                        .disabled(running),
                ),
            )
            .child(
                bar()
                    .py_2p5()
                    .border_t_1()
                    .child(muted_xs(doc.label.clone(), cx).truncate())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .when(dirty, |row| {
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
                                disabled: running || !dirty,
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

    pub(super) fn render_config_visual(
        &self,
        doc: &ModConfigDocument,
        vp_w: f32,
        running: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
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
                                .is_some_and(|cm| cm.to_ascii_lowercase().contains(&needle))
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

        let filter_row = row_between()
            .flex_wrap()
            .gap_3()
            .child(div().w(rems(22.0)).child(capsule_input(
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
                    .child(ui::neutral_badge(count_text, None, false, cx))
                    .child(info_tip(
                        "mod-cfg-autosave",
                        t("manage.mod_store.config.autosave_hint"),
                        cx,
                    )),
            );

        let col = v_flex().w_full().gap_3p5().child(filter_row);
        if filtered_sections.is_empty() {
            let clear = (!needle.is_empty()).then(|| {
                cap_btn_xs(
                    "mod-cfg-empty-clear",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::X),
                    t("manage.mod_store.clear_search"),
                    cx.listener(|this, _, w, cx| {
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

        let (has_backup, doc_path) = (doc.has_default_backup, doc.path.clone());
        let multi_col = vp_w >= 1650.0 && filtered_sections.len() > 1;
        let section_cards = filtered_sections
            .into_iter()
            .map(|(six, section, matching)| {
                let match_count = matching.len();
                let rows: Vec<AnyElement> = matching
                    .into_iter()
                    .enumerate()
                    .map(|(eix, entry)| {
                        let (sec_name, key_name, p_save) =
                            (section.name.clone(), entry.key.clone(), doc_path.clone());
                        let (p_reset, sec_reset, key_reset) =
                            (doc_path.clone(), section.name.clone(), entry.key.clone());

                        let control: AnyElement = match &entry.value {
                            ModConfigValue::Bool(b) => Switch::new(ElementId::Name(
                                format!("mod-cfg-b-{six}-{eix}").into(),
                            ))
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
                            .into_any_element(),
                            other => {
                                let input_w = match other {
                                    ModConfigValue::Integer(_) | ModConfigValue::Float(_) => {
                                        rems(8.5)
                                    }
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

                        let reset = has_backup.then(|| {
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
                            help: entry.comment.clone().map(Into::into),
                            tag: Some(entry.key.clone().into()),
                            reset,
                            ..SettingRow::new(entry.label.clone().into(), control)
                        }
                        .into_any_element()
                    })
                    .collect();

                surface_box(cx)
                    .flex()
                    .flex_col()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        row_between()
                            .px_4()
                            .py_2p5()
                            .bg(c.bg.opacity(0.30))
                            .border_b_1()
                            .border_color(c.hairline)
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(section.name.clone()),
                            )
                            .child(ui::neutral_badge(match_count.to_string(), None, true, cx)),
                    )
                    .child(divided_stack(rows, cx))
            });

        if multi_col {
            col.child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(2)
                    .items_start()
                    .gap_4()
                    .children(section_cards),
            )
        } else {
            col.children(section_cards)
        }
        .into_any_element()
    }
}
