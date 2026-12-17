//! "Manage genres and companies…": every genre, developer and publisher the
//! library's games carry, with how many games have it, and the rules that
//! rename one, merge it into another or remove it across the library
//! (`irori_services::field_rules`). Spellings that look alike are offered
//! for merging. The values are read off the UI thread when the dialog
//! opens; rules are written through `UserDataService::set_field_rule`,
//! which rebuilds the library.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    Selectable as _, Sizable as _, Size, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels,
    Render, SharedString, Styled as _, Subscription, Window, div, px, rems, size,
};
use irori_services::field_rules::{self, Field, FieldRules, FieldValue};
use irori_ui::components::{CapsuleTab, CapsuleTabs, close_modal_button, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::{
    CapsuleBtnExt as _, ghost_btn, labeled_input, muted_sm, open_modal, outline_btn, primary_btn,
    subscribe_enter,
};

const ROW_REMS: f32 = 2.5;
const SUGGESTIONS: usize = 4;

pub fn open_fields_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| FieldsDialog::new(window, cx));
    open_modal(t("library.fields.title"), 34.0, dialog, window, cx);
}

fn matching<'a>(values: &'a [FieldValue], query: &str) -> Vec<&'a FieldValue> {
    let query = query.trim().to_lowercase();
    values
        .iter()
        .filter(|v| query.is_empty() || v.value.to_lowercase().contains(&query))
        .collect()
}

struct FieldsDialog {
    field: Field,
    genres: Option<Vec<FieldValue>>,
    companies: Option<Vec<FieldValue>>,
    search: Entity<InputState>,
    rename: Entity<InputState>,
    selected: Option<String>,
    sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    sized_for: (usize, Pixels),
    _subscriptions: Vec<Subscription>,
}

impl FieldsDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = labeled_input(t("library.fields.search"), None, window, cx);
        let rename = labeled_input(t("library.fields.rename_to"), None, window, cx);
        let library = models(cx).library.clone();
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
            subscribe_enter(&rename, window, cx, Self::apply_rename),
            cx.observe(&library, |_, _, cx| cx.notify()),
        ];
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let reader = b.clone();
            b.spawn_blocking(move || {
                (
                    reader.field_values(Field::Genre),
                    reader.field_values(Field::Company),
                )
            })
            .await
            .unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let (genres, companies) = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                (this.genres, this.companies) = (Some(genres), Some(companies));
                cx.notify();
            });
        })
        .detach();
        Self {
            field: Field::Genre,
            genres: None,
            companies: None,
            search,
            rename,
            selected: None,
            sizes: Rc::new(Vec::new()),
            sized_for: (0, px(0.)),
            _subscriptions: subscriptions,
        }
    }

    fn values(&self) -> Option<&[FieldValue]> {
        match self.field {
            Field::Genre => self.genres.as_deref(),
            Field::Company => self.companies.as_deref(),
        }
    }

    fn rules(cx: &App) -> FieldRules {
        models(cx).library.read(cx).user.field_rules.clone()
    }

    fn shown(&self, cx: &App) -> Vec<FieldValue> {
        let query = self.search.read(cx).value().to_string();
        self.values()
            .map(|v| matching(v, &query).into_iter().cloned().collect())
            .unwrap_or_default()
    }

    fn select(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let to = Self::rules(cx)
            .rule(self.field, &value)
            .filter(|r| !r.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| value.clone());
        self.rename.update(cx, |s, cx| s.set_value(to, window, cx));
        self.selected = Some(value);
        cx.notify();
    }

    fn set_field(&mut self, field: Field, cx: &mut Context<Self>) {
        self.field = field;
        self.selected = None;
        cx.notify();
    }

    fn write(
        &mut self,
        value: String,
        to: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, field) = (backend(cx), self.field);
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || writer.userdata.set_field_rule(field, &value, to.as_deref()))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("library.fields.failed")),
                        cx,
                    )
                });
            }
        })
        .detach();
    }

    fn apply_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(value) = self.selected.clone() else {
            return;
        };
        let to = self.rename.read(cx).value().trim().to_string();
        if !to.is_empty() {
            self.write(value, Some(to), window, cx);
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (shown, rules, muted) = (self.shown(cx), Self::rules(cx), UiColors::of(cx).muted);
        range
            .filter_map(|ix| {
                let v = shown.get(ix)?.clone();
                let selected = self.selected.as_deref() == Some(v.value.as_str());
                let rule: Option<SharedString> = rules.rule(self.field, &v.value).map(|to| {
                    if to.is_empty() {
                        t("library.fields.removed")
                    } else {
                        t_args("library.fields.shown_as", &[("value", to)])
                    }
                });
                let count = if v.games == 1 {
                    t_args("library.fields.games_one", &[("count", "1")])
                } else {
                    t_args(
                        "library.fields.games_other",
                        &[("count", &v.games.to_string())],
                    )
                };
                let value = v.value.clone();
                Some(
                    Button::new(("field-value", ix))
                        .ghost()
                        .small()
                        .w_full()
                        .h(rems(ROW_REMS))
                        .selected(selected)
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_2()
                                .child(div().flex_1().min_w_0().truncate().child(v.value.clone()))
                                .children(rule.map(|r| {
                                    div()
                                        .flex_shrink_0()
                                        .max_w(rems(10.))
                                        .truncate()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(r)
                                }))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(count),
                                ),
                        )
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.select(value.clone(), w, cx)),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

impl Render for FieldsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (c, rules) = (UiColors::of(cx), Self::rules(cx));
        let tabs = CapsuleTabs::new("fields-tabs")
            .selected_index(usize::from(self.field == Field::Company))
            .child(CapsuleTab::new(t("library.fields.genres")).debug_selector("fields-genres"))
            .child(
                CapsuleTab::new(t("library.fields.companies")).debug_selector("fields-companies"),
            )
            .on_click(cx.listener(|this, ix, _, cx| {
                this.set_field(
                    if *ix == 0 {
                        Field::Genre
                    } else {
                        Field::Company
                    },
                    cx,
                );
            }));
        let Some(values) = self.values().map(<[FieldValue]>::to_vec) else {
            return v_flex()
                .gap_3()
                .child(tabs)
                .child(muted_sm(t("library.fields.loading"), cx));
        };
        let suggestion_rows = field_rules::duplicates(&values, self.field, &rules)
            .into_iter()
            .take(SUGGESTIONS)
            .enumerate()
            .map(|(i, (from, to))| {
                let label = t_args(
                    "library.fields.merge_suggestion",
                    &[("from", &from), ("to", &to)],
                );
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(label))
                    .child(
                        outline_btn(
                            ("field-merge", i),
                            t("library.fields.merge"),
                            cx.listener(move |this, _, w, cx| {
                                this.write(from.clone(), Some(to.clone()), w, cx)
                            }),
                        )
                        .with_size(Size::XSmall),
                    )
            });
        let count = self.shown(cx).len();
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (count, row_h);
        }
        let list = v_virtual_list(
            cx.entity(),
            "field-values",
            self.sizes.clone(),
            |this, range, _, cx| this.render_rows(range, cx),
        )
        .h(rems((count.clamp(1, 8) as f32) * ROW_REMS))
        .w_full();
        let editor = self.selected.clone().map(|value| {
            let has_rule = rules.rule(self.field, &value).is_some();
            let (remove_value, restore_value) = (value.clone(), value.clone());
            v_flex()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(c.border)
                .child(
                    div()
                        .text_sm()
                        .truncate()
                        .child(t_args("library.fields.editing", &[("value", &value)])),
                )
                .child(Input::new(&self.rename).small())
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .when(has_rule, |row| {
                            row.child(ghost_btn(
                                "field-restore",
                                t("library.fields.restore"),
                                cx.listener(move |this, _, w, cx| {
                                    this.write(restore_value.clone(), None, w, cx)
                                }),
                            ))
                        })
                        .child(
                            ghost_btn(
                                "field-remove",
                                t("library.fields.remove"),
                                cx.listener(move |this, _, w, cx| {
                                    this.write(remove_value.clone(), Some(String::new()), w, cx)
                                }),
                            )
                            .with_icon(IconName::Trash),
                        )
                        .child(primary_btn(
                            "field-rename",
                            t("library.fields.apply"),
                            cx.listener(|this, _, w, cx| this.apply_rename(w, cx)),
                        )),
                )
        });
        v_flex()
            .gap_3()
            .child(tabs)
            .child(muted_sm(t("library.fields.help"), cx))
            .when(!values.is_empty(), |col| {
                col.child(v_flex().gap_1().children(suggestion_rows))
            })
            .child(Input::new(&self.search).small())
            .child(if count == 0 {
                muted_sm(t("library.fields.none"), cx).into_any_element()
            } else {
                list.into_any_element()
            })
            .children(editor)
            .child(modal_footer(
                None,
                vec![close_modal_button("fields-done", t("library.fields.done"))],
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_finds_values_by_any_part() {
        let values = vec![
            FieldValue {
                value: "Role-playing".into(),
                games: 3,
            },
            FieldValue {
                value: "Action".into(),
                games: 2,
            },
        ];
        let names = |q: &str| -> Vec<String> {
            matching(&values, q)
                .iter()
                .map(|v| v.value.clone())
                .collect()
        };
        assert_eq!(names(""), ["Role-playing", "Action"]);
        assert_eq!(names("PLAY"), ["Role-playing"]);
        assert!(names("strategy").is_empty());
    }
}
