//! Clickable `(i)` popover inside the expanded library search bar that explains
//! supported search operators (`tag:`, `-tag:`, `collection:`, plus `exo:` and
//! `-exo:` when eXo packs exist) and offers 1-click popular-tag chips from the
//! user's own library.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, pill_div};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::LibraryView;

const MAX_SUGGESTED_TAGS: usize = 6;

struct OperatorRow {
    id: &'static str,
    example: &'static str,
    insert: &'static str,
    description_key: &'static str,
    is_exclude: bool,
}

const BASE_OPERATORS: &[OperatorRow] = &[
    OperatorRow {
        id: "tag",
        example: "tag:rpg",
        insert: "tag:",
        description_key: "library.search.op.tag",
        is_exclude: false,
    },
    OperatorRow {
        id: "exclude-tag",
        example: "-tag:early-access",
        insert: "-tag:",
        description_key: "library.search.op.exclude_tag",
        is_exclude: true,
    },
    OperatorRow {
        id: "collection",
        example: "collection:backlog",
        insert: "collection:",
        description_key: "library.search.op.collection",
        is_exclude: false,
    },
];

const EXO_OPERATORS: &[OperatorRow] = &[
    OperatorRow {
        id: "exo",
        example: "exo:exodos",
        insert: "exo:",
        description_key: "library.search.op.exo",
        is_exclude: false,
    },
    OperatorRow {
        id: "exclude-exo",
        example: "-exo:exodos",
        insert: "-exo:",
        description_key: "library.search.op.exclude_exo",
        is_exclude: true,
    },
];

fn operator_prefix(token: &str) -> Option<&str> {
    let colon = token.find(':')?;
    token.get(..=colon)
}

fn is_bare_prefix(word: &str) -> bool {
    operator_prefix(word).is_some_and(|p| p.len() == word.len())
}

/// Merge `token` into `current` without duplicating: replaces any existing
/// token with the same operator prefix (or any trailing bare operator prefix).
fn apply_search_token(current: &str, token: &str) -> String {
    let mut words: Vec<String> = current.split_whitespace().map(str::to_owned).collect();
    if let Some(prefix) = operator_prefix(token) {
        if let Some(pos) = words.iter().position(|w| {
            operator_prefix(w).is_some_and(|existing| existing.eq_ignore_ascii_case(prefix))
        }) {
            if let Some(slot) = words.get_mut(pos) {
                *slot = token.to_owned();
            }
            return words.join(" ");
        }
        if words.last().is_some_and(|w| is_bare_prefix(w)) && is_bare_prefix(token) {
            words.pop();
        }
    }
    words.push(token.to_owned());
    words.join(" ")
}

fn slug_token(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in raw.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn top_library_tags(snapshot: &LibrarySnapshot) -> Vec<(String, String)> {
    let mut items: Vec<(usize, String)> = crate::filter::count_library_tags(snapshot)
        .into_values()
        .collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    items
        .into_iter()
        .take(MAX_SUGGESTED_TAGS)
        .filter_map(|(_, label)| {
            let token = slug_token(&label);
            (!token.is_empty()).then_some((label, format!("tag:{token}")))
        })
        .collect()
}

impl LibraryView {
    fn insert_search_token(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search_help_open = false;
        self.search_open = true;
        let next = apply_search_token(&self.search.read(cx).value(), &token);
        let query = next.clone();
        self.search.update(cx, |state, cx| {
            state.set_value(next, window, cx);
            state.focus(window, cx);
        });
        self.filters
            .update(cx, |m, cx| m.update(|f| f.query = query, cx));
        cx.notify();
    }

    pub(super) fn render_search_help_popover(
        &self,
        has_exo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.search_help_open;
        let view = cx.entity().downgrade();
        let trigger = Button::new("library-search-operators-info")
            .xsmall()
            .ghost()
            .rounded_full()
            .icon(IconName::Info)
            .tooltip(t("library.search.operators_title"));

        Popover::new("library-search-help-popover")
            .appearance(false)
            .anchor(Anchor::TopRight)
            .open(open)
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, window, cx| {
                if this.search_help_open != *open {
                    this.search_help_open = *open;
                    if *open {
                        this.search_open = true;
                    } else if this.search.read(cx).value().is_empty()
                        && !this.search.focus_handle(cx).is_focused(window)
                    {
                        this.search_open = false;
                    }
                    cx.notify();
                }
            }))
            .content(move |_, _, cx| {
                let snapshot = models(cx).library.read(cx).snapshot.clone();
                let top_tags = top_library_tags(&snapshot);
                let c = UiColors::of(cx);
                let hover_bg = irori_ui::surface::hover_wash(cx);

                let rows = BASE_OPERATORS
                    .iter()
                    .chain(has_exo.then_some(EXO_OPERATORS).into_iter().flatten())
                    .map(|op| {
                        let view = view.clone();
                        let insert = op.insert.to_owned();
                        let tone = if op.is_exclude {
                            PillTone::Warning
                        } else {
                            PillTone::Primary
                        };
                        h_flex()
                            .id(SharedString::from(format!("search-op-{}", op.id)))
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2p5()
                            .px_2()
                            .py_1()
                            .rounded(rems(0.5))
                            .cursor_pointer()
                            .keyboard_focusable(cx)
                            .hover(move |s| s.bg(hover_bg))
                            .child(Pill::tonal(op.example.into(), tone).mono())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(t(op.description_key)),
                            )
                            .on_click(move |_, window, cx| {
                                let token = insert.clone();
                                let _ = view.update(cx, |this, cx| {
                                    this.insert_search_token(token, window, cx);
                                });
                            })
                    });

                let has_tags = !top_tags.is_empty();
                let panel =
                    v_flex()
                        .id("library-search-help-content")
                        .debug_selector(|| "library-search-help-content".into())
                        .w(rems(25.))
                        .p_3()
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.fg)
                                        .child(t("library.search.operators_title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(t("library.search.op.click_to_insert")),
                                ),
                        )
                        .child(v_flex().w_full().gap_0p5().children(rows))
                        .when(has_tags, |el| {
                            el.child(irori_ui::surface::hairline(cx)).child(
                                v_flex()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(c.muted)
                                            .child(t("library.search.op.top_tags")),
                                    )
                                    .child(h_flex().w_full().flex_wrap().gap_1().children(
                                        top_tags.into_iter().enumerate().map(
                                            |(ix, (label, token))| {
                                                let view = view.clone();
                                                pill_div(
                                                    label.into(),
                                                    PillTone::Neutral,
                                                    None,
                                                    false,
                                                    cx,
                                                )
                                                .id(SharedString::from(format!(
                                                    "search-quick-tag-{ix}"
                                                )))
                                                .text_color(c.fg)
                                                .hover(move |s| s.bg(hover_bg))
                                                .cursor_pointer()
                                                .keyboard_focusable(cx)
                                                .on_click(move |_, window, cx| {
                                                    let token = token.clone();
                                                    let _ = view.update(cx, |this, cx| {
                                                        this.insert_search_token(token, window, cx);
                                                    });
                                                })
                                            },
                                        ),
                                    )),
                            )
                        })
                        .child(irori_ui::surface::hairline(cx))
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("library.search.op.multi_tip")),
                        );

                irori_ui::surface::popover_frame(panel, cx)
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::apply_search_token;

    #[test]
    fn clicking_operator_or_tag_overwrites_same_prefix_without_duplicating() {
        assert_eq!(apply_search_token("", "tag:rpg"), "tag:rpg");
        assert_eq!(apply_search_token("tag:rpg", "tag:rpg"), "tag:rpg");
        assert_eq!(apply_search_token("tag:rpg", "tag:action"), "tag:action");
        assert_eq!(
            apply_search_token("hades tag:rpg", "tag:indie"),
            "hades tag:indie"
        );
        assert_eq!(
            apply_search_token("tag:rpg", "-tag:early-access"),
            "tag:rpg -tag:early-access"
        );
        assert_eq!(apply_search_token("tag:", "-tag:"), "-tag:");
    }
}
