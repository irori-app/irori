//! Clickable `(i)` popover inside the expanded library search bar that explains
//! supported search operators (`tag:`, `-tag:`, `collection:`, plus `exo:` and
//! `-exo:` when eXo packs exist) and offers 1-click popular-tag chips from the
//! user's own library.

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services::LibrarySnapshot;
use irori_services::search::tag_key;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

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
            for lc in c.to_lowercase() {
                out.push(lc);
            }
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
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    let mut per_game: HashSet<String> = HashSet::new();
    for g in &snapshot.games {
        per_game.clear();
        for raw in snapshot
            .store_tags(g)
            .iter()
            .map(AsRef::as_ref)
            .chain(g.genres.iter().map(String::as_str))
        {
            let key = tag_key(raw);
            if key.is_empty() || !per_game.insert(key.clone()) {
                continue;
            }
            counts
                .entry(key)
                .or_insert_with(|| (raw.trim().to_owned(), 0))
                .1 += 1;
        }
    }
    let mut items: Vec<(String, usize)> = counts.into_values().collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    items
        .into_iter()
        .take(MAX_SUGGESTED_TAGS)
        .filter_map(|(label, _)| {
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

                let theme = cx.theme();
                let fg = theme.foreground;
                let muted = theme.muted_foreground;
                let primary = theme.primary;
                let warning = theme.warning;
                let secondary = theme.secondary;
                let popover_bg = theme.popover;
                let hairline = irori_ui::surface::hairline_color(cx);
                let hover_bg = irori_ui::surface::hover_wash(cx);
                let primary_ink = legible(primary, &[popover_bg], TEXT_CONTRAST, cx);
                let warning_ink = legible(warning, &[popover_bg], TEXT_CONTRAST, cx);
                let mono = theme.mono_font_family.clone();

                let rows = BASE_OPERATORS
                    .iter()
                    .chain(has_exo.then_some(EXO_OPERATORS).into_iter().flatten())
                    .map(|op| {
                        let view = view.clone();
                        let insert = op.insert.to_owned();
                        let mono = mono.clone();
                        let (pill_bg, pill_border, pill_fg) = if op.is_exclude {
                            (warning.opacity(0.14), warning.opacity(0.45), warning_ink)
                        } else {
                            (primary.opacity(0.14), primary.opacity(0.45), primary_ink)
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
                            .child(
                                div()
                                    .flex_none()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(pill_border)
                                    .font_family(mono)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(pill_fg)
                                    .child(op.example),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(muted)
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
                                        .text_color(fg)
                                        .child(t("library.search.operators_title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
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
                                            .text_color(muted)
                                            .child(t("library.search.op.top_tags")),
                                    )
                                    .child(h_flex().w_full().flex_wrap().gap_1().children(
                                        top_tags.into_iter().enumerate().map(
                                            |(ix, (label, token))| {
                                                let view = view.clone();
                                                h_flex()
                                                    .id(SharedString::from(format!(
                                                        "search-quick-tag-{ix}"
                                                    )))
                                                    .items_center()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(secondary.opacity(0.5))
                                                    .border_1()
                                                    .border_color(hairline)
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .cursor_pointer()
                                                    .keyboard_focusable(cx)
                                                    .child(label)
                                                    .on_click(move |_, window, cx| {
                                                        let token = token.clone();
                                                        let _ = view.update(cx, |this, cx| {
                                                            this.insert_search_token(
                                                                token, window, cx,
                                                            );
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
                                .text_color(muted)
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
