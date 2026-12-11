//! Visual section-card editor and raw text editor panes for `mod_store/config.rs`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, Focusable as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_services::{ModConfigDocument, ModConfigValue};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::common::{capsule_input, info_tip, notify_success};

use super::super::{ModStoreSection, ui};

/// Compact monospace capsule input matching [`crate::common::capsule_input`]
/// geometry while supporting `disabled` state and monospace styling.
fn config_capsule_input(
    state: &Entity<InputState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let focused = !disabled && state.focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let border = if focused {
        theme.primary.opacity(0.65)
    } else {
        hairline_color(cx)
    };
    let input = Input::new(state)
        .appearance(false)
        .small()
        .font_family(theme.mono_font_family.clone())
        .disabled(disabled);
    h_flex()
        .w_full()
        .h(rems(1.9))
        .px_3()
        .items_center()
        .rounded_full()
        .bg(theme.background.opacity(0.50))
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
        let theme = cx.theme();
        let hairline = hairline_color(cx);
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

        v_flex()
            .w_full()
            .rounded(theme.radius_lg)
            .bg(theme.secondary)
            .border_1()
            .border_color(hairline)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_2()
                    .bg(theme.background.opacity(0.30))
                    .border_b_1()
                    .border_color(hairline)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(ui::neutral_badge(lines_label, None, true, cx))
                            .when(dirty, |row| {
                                row.child(ui::tonal_badge(
                                    t("manage.mod_store.config.unsaved"),
                                    theme.warning,
                                    None,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        Button::new("mod-cfg-copy-raw")
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Copy)
                            .label(t("manage.mod_store.config.copy"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                let text = this.config_raw_input.read(cx).value().to_string();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                notify_success(t("manage.mod_store.config.copied"), w, cx);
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
                    .bg(theme.background.opacity(0.30))
                    .border_t_1()
                    .border_color(hairline)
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
                                        .rounded_full()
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
                                    .rounded_full()
                                    .icon(IconName::Save)
                                    .disabled(running || !dirty)
                                    .label(t("manage.mod_store.config.save_raw"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.save_raw(w, cx);
                                    })),
                            ),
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
        let theme = cx.theme();
        let hairline = hairline_color(cx);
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

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(theme.muted_foreground.opacity(0.85))
            .into_any_element();
        let filter_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().w(rems(22.0)).child(capsule_input(
                &self.config_search,
                Some(search_icon),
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

        let mut col = v_flex().w_full().gap_3p5().child(filter_row);

        if filtered_sections.is_empty() {
            return col
                .child(
                    v_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .p_5()
                        .rounded(theme.radius_lg)
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(hairline)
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
                                    .rounded_full()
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
                .into_any_element();
        }

        let has_backup = doc.has_default_backup;
        let doc_path = doc.path.clone();
        let multi_col_sections = vp_w >= 1650.0 && filtered_sections.len() > 1;
        let mut section_cards = Vec::with_capacity(filtered_sections.len());

        for (six, section, matching) in filtered_sections {
            let match_count = matching.len();
            let mut sec_box = v_flex()
                .w_full()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_2p5()
                        .bg(theme.background.opacity(0.30))
                        .border_b_1()
                        .border_color(hairline)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(section.name.clone()),
                        )
                        .child(ui::neutral_badge(match_count.to_string(), None, true, cx)),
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
                                .child(config_capsule_input(input, running, window, cx))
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
                        .when(eix > 0, |r| r.border_t_1().border_color(hairline))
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
                                        .rounded_full()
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

        col.into_any_element()
    }
}
