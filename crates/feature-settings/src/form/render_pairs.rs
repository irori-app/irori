//! Key/value pair list editors (`EnvVars`, `DllOverrides`, `Wrappers`,
//! `GogSaves`) and raw text environment editor for [`SettingsForm`].

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_ui::components::{CapsuleBtnVariant, label_with_tooltip};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use crate::registry::{CustomKind, FieldSpec};
use crate::widgets::{capsule_input_shell, muted, neutral_pill_tag, semantic_pill_tag};

use super::render::capsule_btn;
use super::{PairEditor, SettingsForm};

impl SettingsForm {
    fn render_pair_item_row(
        &self,
        path: &'static str,
        ix: usize,
        display: String,
        editing: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let mut edit_btn = capsule_btn(
            ElementId::Name(format!("{path}-edit-{ix}").into()),
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            Some(IconName::Pencil),
            None,
            Box::new(cx.listener(move |this, _, window, cx| this.edit_row(path, ix, window, cx))),
        );
        edit_btn.tooltip = Some(t("settings.common.edit"));
        let mut rm_btn = capsule_btn(
            ElementId::Name(format!("{path}-remove-{ix}").into()),
            CapsuleBtnVariant::Ghost,
            Size::XSmall,
            Some(IconName::Trash),
            None,
            Box::new(cx.listener(move |this, _, window, cx| this.remove_row(path, ix, window, cx))),
        );
        rm_btn.tooltip = Some(t("settings.common.remove"));

        h_flex()
            .id(ElementId::Name(format!("{path}-row-{ix}").into()))
            .w_full()
            .gap_2()
            .when(!compact, |r| r.px_3())
            .py_1()
            .items_center()
            .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(compact, |d| d.text_xs())
                    .when(!compact, |d| d.text_sm())
                    .font_family(mono)
                    .when(editing, |d| d.text_color(c.muted))
                    .child(display),
            )
            .child(edit_btn)
            .child(rm_btn)
            .into_any_element()
    }

    fn render_pair_inputs(
        &self,
        path: &'static str,
        editor: &PairEditor,
        primary_submit: bool,
        cx: &Context<Self>,
    ) -> Div {
        let editing = editor.editing.is_some();
        let variant = if primary_submit {
            CapsuleBtnVariant::Primary
        } else {
            CapsuleBtnVariant::Outline
        };
        let submit_icon = if primary_submit || editing {
            IconName::Check
        } else {
            IconName::Plus
        };
        let submit_label = if editing {
            t("settings.common.save")
        } else {
            t("settings.common.add")
        };
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                capsule_input_shell(cx).flex_1().min_w(rems(8.)).child(
                    Input::new(&editor.first)
                        .id(ElementId::Name(format!("{path}-first").into()))
                        .appearance(false),
                ),
            )
            .child(
                capsule_input_shell(cx).flex_1().min_w(rems(8.)).child(
                    Input::new(&editor.second)
                        .id(ElementId::Name(format!("{path}-second").into()))
                        .appearance(false),
                ),
            )
            .child(capsule_btn(
                ElementId::Name(format!("{path}-add").into()),
                variant,
                Size::Small,
                Some(submit_icon),
                Some(submit_label),
                Box::new(
                    cx.listener(move |this, _, window, cx| this.commit_pair(path, window, cx)),
                ),
            ))
            .when(primary_submit || editing, |r| {
                r.child(capsule_btn(
                    ElementId::Name(format!("{path}-cancel").into()),
                    CapsuleBtnVariant::Ghost,
                    Size::Small,
                    None,
                    Some(t("settings.common.cancel")),
                    Box::new(
                        cx.listener(move |this, _, window, cx| this.cancel_edit(path, window, cx)),
                    ),
                ))
            })
    }

    pub(super) fn render_pairs(
        &self,
        spec: &'static FieldSpec,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = spec.path;
        let Some(editor) = self.pairs.get(path) else {
            return v_flex();
        };
        if let Some(text) = &editor.text {
            return self.render_env_text(path, text, editor.error.clone(), cx);
        }
        let rows = self.rows(path);
        let sep = match editor.kind {
            CustomKind::EnvVars | CustomKind::DllOverrides => "=",
            _ => " ",
        };
        let c = UiColors::of(cx);
        let list = (!rows.is_empty()).then(|| {
            v_flex()
                .w_full()
                .rounded_md()
                .bg(c.bg.opacity(0.4))
                .border_1()
                .border_color(c.hairline)
                .children(rows.into_iter().enumerate().map(|(ix, (a, b))| {
                    self.render_pair_item_row(
                        path,
                        ix,
                        format!("{a}{sep}{b}"),
                        editor.editing == Some(ix),
                        false,
                        cx,
                    )
                }))
        });
        let mut add = self.render_pair_inputs(path, editor, false, cx);
        if editor.kind == CustomKind::EnvVars && editor.editing.is_none() {
            let mut btn = capsule_btn(
                ElementId::Name(format!("{path}-as-text").into()),
                CapsuleBtnVariant::Ghost,
                Size::Small,
                Some(IconName::Pencil),
                Some(t("settings.env_text.open")),
                Box::new(
                    cx.listener(move |this, _, window, cx| this.open_env_text(path, window, cx)),
                ),
            );
            btn.tooltip = Some(t("settings.env_text.open_tooltip"));
            add = add.child(btn);
        }
        let hint = (editor.kind == CustomKind::Wrappers)
            .then(|| muted(t("settings.pairs.wrapper_hint"), cx).text_xs());
        let detected_dlls = (editor.kind == CustomKind::DllOverrides)
            .then(|| self.render_detected_proxy_dlls(cx))
            .flatten();
        v_flex()
            .gap_2()
            .w_full()
            .children(list)
            .child(add)
            .children(detected_dlls)
            .children(hint)
            .when_some(editor.error.clone(), |v, e| {
                v.child(div().text_xs().text_color(c.danger).child(e))
            })
    }

    /// Compact on-demand section for Launch's `Wrapper commands` and
    /// `Environment variables`: 1-line header with count/`Overridden` pill and
    /// `+ Add` (plus `Edit as text` for env vars), compact hairline rows when
    /// populated, and a borderless tonal shelf only while adding or editing.
    pub(super) fn render_launch_pair_section(
        &self,
        spec: &'static FieldSpec,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = spec.path;
        let Some(editor) = self.pairs.get(path) else {
            return v_flex().into_any_element();
        };
        let rows = self.rows(path);
        let row_count = rows.len();
        let sep = if editor.kind == CustomKind::EnvVars {
            "="
        } else {
            " "
        };
        let c = UiColors::of(cx);
        let (shelf_bg, radius) = {
            let theme = cx.theme();
            (theme.muted.opacity(0.45), theme.radius)
        };
        let overridden = self.is_overridden(spec);
        let changed = self.is_changed_from_default(spec);
        let tooltip = spec.tooltip_text();
        let show_shelf = editor.adding || editor.editing.is_some();
        let is_text = editor.text.is_some();
        let is_env = editor.kind == CustomKind::EnvVars;
        let editing = editor.editing.is_some();

        let status_pill = if overridden && !changed {
            Some(
                semantic_pill_tag(t("settings.field.overridden"), c.primary, cx).into_any_element(),
            )
        } else if row_count > 0 {
            Some(neutral_pill_tag(row_count.to_string(), cx).into_any_element())
        } else {
            None
        };
        let as_text_btn = (is_env && !is_text).then(|| {
            let mut btn = capsule_btn(
                ElementId::Name(format!("{path}-as-text").into()),
                CapsuleBtnVariant::Ghost,
                Size::XSmall,
                Some(IconName::Pencil),
                Some(t("settings.env_text.open")),
                Box::new(
                    cx.listener(move |this, _, window, cx| this.open_env_text(path, window, cx)),
                ),
            );
            btn.tooltip = Some(t("settings.env_text.open_tooltip"));
            btn
        });
        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(label_with_tooltip(
                        spec.label_text(),
                        (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
                        cx,
                    ))
                    .children(status_pill),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .children((overridden || changed).then(|| self.reset_path_btn(path, cx)))
                    .children(as_text_btn)
                    .when(!is_text, |r| {
                        r.child(capsule_btn(
                            ElementId::Name(format!("{path}-open-add").into()),
                            CapsuleBtnVariant::Outline,
                            Size::XSmall,
                            Some(IconName::Plus),
                            Some(t("settings.common.add")),
                            Box::new(cx.listener(move |this, _, window, cx| {
                                if show_shelf && !editing {
                                    this.cancel_edit(path, window, cx);
                                } else {
                                    this.open_pair_add(path, window, cx);
                                }
                            })),
                        ))
                    }),
            );

        let list = (!rows.is_empty() && !is_text).then(|| {
            v_flex()
                .w_full()
                .px_4()
                .pb_3()
                .children(rows.into_iter().enumerate().map(|(ix, (a, b))| {
                    let display = if b.is_empty() && editor.kind == CustomKind::Wrappers {
                        a
                    } else {
                        format!("{a}{sep}{b}")
                    };
                    self.render_pair_item_row(
                        path,
                        ix,
                        display,
                        editor.editing == Some(ix),
                        true,
                        cx,
                    )
                }))
        });

        let text_shelf = editor.text.as_ref().map(|text| {
            div()
                .w_full()
                .px_4()
                .py_3()
                .bg(shelf_bg)
                .border_t_1()
                .border_color(c.hairline)
                .child(self.render_env_text(path, text, editor.error.clone(), cx))
        });

        let add_shelf = (show_shelf && !is_text).then(|| {
            let hint = (editor.kind == CustomKind::Wrappers)
                .then(|| muted(t("settings.pairs.wrapper_hint"), cx).text_xs());
            v_flex()
                .w_full()
                .gap_2()
                .px_4()
                .py_3()
                .bg(shelf_bg)
                .border_t_1()
                .border_color(c.hairline)
                .child(self.render_pair_inputs(path, editor, true, cx))
                .children(hint)
                .when_some(editor.error.clone(), |v, e| {
                    v.child(div().text_xs().text_color(c.danger).child(e))
                })
        });

        let highlighted = self.highlighted_field == Some(path);
        v_flex()
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .w_full()
            .when(highlighted, |d| {
                d.rounded(radius)
                    .bg(c.primary.opacity(0.14))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
            })
            .when(!highlighted && changed, |d| {
                d.bg(c.warning.opacity(0.08))
                    .border_l_2()
                    .border_color(c.warning)
            })
            .child(header)
            .children(list)
            .children(text_shelf)
            .children(add_shelf)
            .into_any_element()
    }

    /// The environment variables as text, with Apply and Cancel.
    pub(super) fn render_env_text(
        &self,
        path: &'static str,
        text: &Entity<TextareaState>,
        error: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        v_flex()
            .gap_2()
            .w_full()
            .child(
                Textarea::new(text)
                    .aria_label(t("settings.field.environment_options.label"))
                    .font_family(cx.theme().mono_font_family.clone()),
            )
            .child(muted(t("settings.env_text.hint"), cx).text_xs())
            .when_some(error, |v, e| {
                v.child(div().text_xs().text_color(c.danger).child(e))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(capsule_btn(
                        ElementId::Name(format!("{path}-text-apply").into()),
                        CapsuleBtnVariant::Primary,
                        Size::Medium,
                        Some(IconName::Check),
                        Some(t("settings.env_text.apply")),
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.apply_env_text(path, window, cx)
                        })),
                    ))
                    .child(capsule_btn(
                        ElementId::Name(format!("{path}-text-cancel").into()),
                        CapsuleBtnVariant::Ghost,
                        Size::Medium,
                        None,
                        Some(t("settings.common.cancel")),
                        Box::new(cx.listener(move |this, _, _, cx| this.close_env_text(path, cx))),
                    )),
            )
    }
}
