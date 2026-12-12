//! Key/value pair list editors (`EnvVars`, `DllOverrides`, `Wrappers`,
//! `GogSaves`) and raw text environment editor for [`SettingsForm`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_ui::i18n::t;

use crate::registry::{CustomKind, FieldSpec};
use crate::widgets::{
    CAPSULE_RADIUS, capsule_input_shell, label_with_tooltip, muted, neutral_pill_tag,
    semantic_pill_tag,
};

use super::SettingsForm;

impl SettingsForm {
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
        let theme = cx.theme();
        let (hairline, muted_fg, danger) = (
            irori_ui::surface::hairline_color(cx),
            theme.muted_foreground,
            theme.danger,
        );
        let list: Option<AnyElement> = (!rows.is_empty()).then(|| {
            let base = v_flex()
                .w_full()
                .rounded_md()
                .bg(theme.background.opacity(0.4))
                .border_1()
                .border_color(hairline);
            rows.into_iter()
                .enumerate()
                .fold(base, |list, (ix, (a, b))| {
                    let editing = editor.editing == Some(ix);
                    list.child(
                        h_flex()
                            .id(ElementId::Name(format!("{path}-row-{ix}").into()))
                            .gap_2()
                            .px_3()
                            .py_1()
                            .when(ix > 0, |r| r.border_t_1().border_color(hairline))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .when(editing, |d| d.text_color(muted_fg))
                                    .child(format!("{a}{sep}{b}")),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("{path}-edit-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Pencil)
                                    .tooltip(t("settings.common.edit"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_row(path, ix, window, cx)
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("{path}-remove-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Trash)
                                    .tooltip(t("settings.common.remove"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.remove_row(path, ix, window, cx)
                                    })),
                            ),
                    )
                })
                .into_any_element()
        });
        let editing = editor.editing.is_some();
        let add = h_flex()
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
            .child(
                Button::new(ElementId::Name(format!("{path}-add").into()))
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(if editing {
                        IconName::Check
                    } else {
                        IconName::Plus
                    })
                    .label(if editing {
                        t("settings.common.save")
                    } else {
                        t("settings.common.add")
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.commit_pair(path, window, cx)),
                    ),
            )
            .when(editing, |r| {
                r.child(
                    Button::new(ElementId::Name(format!("{path}-cancel").into()))
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.common.cancel"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.cancel_edit(path, window, cx)
                        })),
                )
            })
            .when(editor.kind == CustomKind::EnvVars && !editing, |r| {
                r.child(
                    Button::new(ElementId::Name(format!("{path}-as-text").into()))
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Pencil)
                        .label(t("settings.env_text.open"))
                        .tooltip(t("settings.env_text.open_tooltip"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_env_text(path, window, cx)
                        })),
                )
            });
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
                v.child(div().text_xs().text_color(danger).child(e))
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
    ) -> gpui_kit::AnyElement {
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
        let hairline = irori_ui::surface::hairline_color(cx);
        let (muted_fg, danger, primary, mono, shelf_bg, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.danger,
                theme.primary,
                theme.mono_font_family.clone(),
                theme.muted.opacity(0.45),
                theme.radius,
            )
        };
        let overridden = self.is_overridden(spec);
        let changed = self.is_changed_from_default(spec);
        let tooltip = spec.tooltip_text();
        let show_shelf = editor.adding || editor.editing.is_some();
        let is_text = editor.text.is_some();
        let is_env = editor.kind == CustomKind::EnvVars;
        let editing = editor.editing.is_some();

        let status_pill = if overridden {
            Some(semantic_pill_tag(t("settings.field.overridden"), primary, cx).into_any_element())
        } else if row_count > 0 {
            Some(neutral_pill_tag(row_count.to_string(), cx).into_any_element())
        } else {
            None
        };

        let reset_btn = (overridden || changed).then(|| {
            Button::new(ElementId::Name(format!("reset-{path}").into()))
                .debug_selector(move || format!("reset-{path}"))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)),
                )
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
                        muted_fg,
                    ))
                    .children(status_pill),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .children(reset_btn)
                    .when(is_env && !is_text, |r| {
                        r.child(
                            Button::new(ElementId::Name(format!("{path}-as-text").into()))
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Pencil)
                                .label(t("settings.env_text.open"))
                                .tooltip(t("settings.env_text.open_tooltip"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_env_text(path, window, cx)
                                })),
                        )
                    })
                    .when(!is_text, |r| {
                        r.child(
                            Button::new(ElementId::Name(format!("{path}-open-add").into()))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Plus)
                                .label(t("settings.common.add"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if show_shelf && !editing {
                                        this.cancel_edit(path, window, cx);
                                    } else {
                                        this.open_pair_add(path, window, cx);
                                    }
                                })),
                        )
                    }),
            );

        let list = (!rows.is_empty() && !is_text).then(|| {
            rows.into_iter().enumerate().fold(
                v_flex().w_full().px_4().pb_3(),
                |list, (ix, (a, b))| {
                    let row_editing = editor.editing == Some(ix);
                    let display = if b.is_empty() && editor.kind == CustomKind::Wrappers {
                        a
                    } else {
                        format!("{a}{sep}{b}")
                    };
                    list.child(
                        h_flex()
                            .id(ElementId::Name(format!("{path}-row-{ix}").into()))
                            .w_full()
                            .gap_2()
                            .py_1()
                            .items_center()
                            .when(ix > 0, |r| r.border_t_1().border_color(hairline))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .when(row_editing, |d| d.text_color(muted_fg))
                                    .child(display),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("{path}-edit-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Pencil)
                                    .tooltip(t("settings.common.edit"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_row(path, ix, window, cx)
                                    })),
                            )
                            .child(
                                Button::new(ElementId::Name(format!("{path}-remove-{ix}").into()))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Trash)
                                    .tooltip(t("settings.common.remove"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.remove_row(path, ix, window, cx)
                                    })),
                            ),
                    )
                },
            )
        });

        let text_shelf = editor.text.as_ref().map(|text| {
            div()
                .w_full()
                .px_4()
                .py_3()
                .bg(shelf_bg)
                .border_t_1()
                .border_color(hairline)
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
                .border_color(hairline)
                .child(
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
                        .child(
                            Button::new(ElementId::Name(format!("{path}-add").into()))
                                .primary()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::Check)
                                .label(if editing {
                                    t("settings.common.save")
                                } else {
                                    t("settings.common.add")
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.commit_pair(path, window, cx)
                                })),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("{path}-cancel").into()))
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.cancel_edit(path, window, cx)
                                })),
                        ),
                )
                .children(hint)
                .when_some(editor.error.clone(), |v, e| {
                    v.child(div().text_xs().text_color(danger).child(e))
                })
        });

        let highlighted = self.highlighted_field == Some(path);
        v_flex()
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .w_full()
            .when(highlighted, |d| {
                d.rounded(radius)
                    .bg(primary.opacity(0.14))
                    .border_1()
                    .border_color(primary.opacity(0.45))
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
    ) -> gpui_kit::Div {
        let danger = cx.theme().danger;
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
                v.child(div().text_xs().text_color(danger).child(e))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new(ElementId::Name(format!("{path}-text-apply").into()))
                            .primary()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Check)
                            .label(t("settings.env_text.apply"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_env_text(path, window, cx)
                            })),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("{path}-text-cancel").into()))
                            .ghost()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.cancel"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.close_env_text(path, cx)),
                            ),
                    ),
            )
    }
}
