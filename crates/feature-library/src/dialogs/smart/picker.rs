//! Searchable multi-select option builders and non-closing checkbox popover
//! shared by rule rows in [`super::SmartEditor`].

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::GameMode;
use irori_services::search::tag_key;
use irori_services::{AchievementStatus, EffectiveStatus, LibrarySnapshot, Rule, UserData};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::SmartEditor;
use super::render::scroll_section;
use super::rows::RowCtx;
use crate::dialogs::collection::POPULAR_TAGS;
use crate::dialogs::collection_look::capsule_input;
use crate::dialogs::{muted_xs, text};

/// One toggleable choice for a multi-value rule row.
pub(super) struct PickerOption {
    pub(super) id: String,
    pub(super) label: SharedString,
    pub(super) count: usize,
    pub(super) selected: bool,
    pub(super) toggle: Rc<dyn Fn(&mut Rule)>,
}

fn toggle_set<T: Ord + Clone>(set: &mut BTreeSet<T>, val: &T) {
    if !set.remove(val) {
        set.insert(val.clone());
    }
}

fn toggle_keyed_vec(list: &mut Vec<String>, key: &str, label: &str) {
    let before = list.len();
    list.retain(|v| tag_key(v) != key);
    if list.len() == before {
        list.push(label.to_owned());
    }
}

fn count_with_extras<T: Eq + Hash>(
    iter: impl Iterator<Item = T>,
    extras: impl Iterator<Item = T>,
) -> HashMap<T, usize> {
    let mut counts = HashMap::new();
    for item in iter {
        *counts.entry(item).or_insert(0) += 1;
    }
    for item in extras {
        counts.entry(item).or_insert(0);
    }
    counts
}

fn sorted_counts<K>(
    counts: HashMap<K, usize>,
    mut key_str: impl FnMut(&K) -> String,
) -> Vec<(K, usize)> {
    let mut items: Vec<(K, usize)> = counts.into_iter().collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        b.1.cmp(&a.1)
            .then_with(|| key_str(&a.0).cmp(&key_str(&b.0)))
    });
    items
}

fn opt(
    id: String,
    label: SharedString,
    count: usize,
    selected: bool,
    toggle: impl Fn(&mut Rule) + 'static,
) -> PickerOption {
    PickerOption {
        id,
        label,
        count,
        selected,
        toggle: Rc::new(toggle),
    }
}

fn enum_opts<T: Copy + Eq + Hash + Ord + 'static>(
    all: &[T],
    picked: &BTreeSet<T>,
    counts: &HashMap<T, usize>,
    id: impl Fn(T) -> String,
    label: impl Fn(T) -> SharedString,
    get: fn(&mut Rule) -> Option<&mut BTreeSet<T>>,
) -> Vec<PickerOption> {
    all.iter()
        .copied()
        .map(|v| {
            opt(
                id(v),
                label(v),
                counts.get(&v).copied().unwrap_or(0),
                picked.contains(&v),
                move |rule| {
                    if let Some(set) = get(rule) {
                        toggle_set(set, &v);
                    }
                },
            )
        })
        .collect()
}

/// Build the available choices for `rule` from the current library snapshot and
/// user data, with real game counts and 1-click toggle closures.
pub(super) fn options_for_rule(
    rule: &Rule,
    snapshot: &LibrarySnapshot,
    user: &UserData,
) -> Vec<PickerOption> {
    match rule {
        Rule::Store { stores } => {
            let counts = count_with_extras(
                snapshot.games.iter().map(|g| g.runner()),
                stores.iter().cloned(),
            );
            sorted_counts(counts, |r| irori_ui::i18n::runner_name(r).to_string())
                .into_iter()
                .map(|(r, n)| {
                    opt(
                        r.id().to_owned(),
                        irori_ui::i18n::runner_name(&r),
                        n,
                        stores.contains(&r),
                        move |rule| {
                            if let Rule::Store { stores } = rule {
                                toggle_set(stores, &r);
                            }
                        },
                    )
                })
                .collect()
        }
        Rule::Status { statuses } => {
            let counts = count_with_extras(
                snapshot
                    .games
                    .iter()
                    .map(|g| user.effective_status(&g.id().key())),
                std::iter::empty(),
            );
            enum_opts(
                &EffectiveStatus::ALL,
                statuses,
                &counts,
                |s| format!("{s:?}"),
                irori_ui::play_status::label,
                |r| match r {
                    Rule::Status { statuses } => Some(statuses),
                    _ => None,
                },
            )
        }
        Rule::AchievementStatus { statuses } => enum_opts(
            &AchievementStatus::ALL,
            statuses,
            &HashMap::new(),
            |s| format!("ach-{s:?}"),
            crate::filter::achievement_status_label,
            |r| match r {
                Rule::AchievementStatus { statuses } => Some(statuses),
                _ => None,
            },
        ),
        Rule::Mode { modes } => {
            let counts = count_with_extras(
                snapshot
                    .games
                    .iter()
                    .flat_map(|g| snapshot.game_modes(g).iter().copied()),
                std::iter::empty(),
            );
            enum_opts(
                &GameMode::ALL,
                modes,
                &counts,
                |m| format!("{m:?}"),
                irori_ui::game_mode::label,
                |r| match r {
                    Rule::Mode { modes } => Some(modes),
                    _ => None,
                },
            )
        }
        Rule::ExoCollection { collections } => {
            let counts = count_with_extras(
                snapshot
                    .games
                    .iter()
                    .filter_map(|g| g.exo_collection.clone()),
                collections.iter().cloned(),
            );
            sorted_counts(counts, |s| s.to_lowercase())
                .into_iter()
                .map(|(name, n)| {
                    let sel = collections.iter().any(|c| c.eq_ignore_ascii_case(&name));
                    let key = name.clone();
                    opt(tag_key(&name), name.into(), n, sel, move |rule| {
                        if let Rule::ExoCollection { collections } = rule {
                            let before = collections.len();
                            collections.retain(|c| !c.eq_ignore_ascii_case(&key));
                            if collections.len() == before {
                                collections.insert(key.clone());
                            }
                        }
                    })
                })
                .collect()
        }
        Rule::System { systems } => {
            let counts = count_with_extras(
                snapshot.games.iter().filter_map(|g| g.system.clone()),
                systems.iter().cloned(),
            );
            sorted_counts(counts, |id| {
                irori_engines::systems::get(id)
                    .map_or_else(|| id.to_lowercase(), |s| s.short.to_lowercase())
            })
            .into_iter()
            .map(|(id, n)| {
                let label = irori_engines::systems::get(&id)
                    .map_or_else(|| id.clone(), |s| s.short.clone());
                let (sel, key) = (systems.contains(&id), id.clone());
                opt(id, label.into(), n, sel, move |rule| {
                    if let Rule::System { systems } = rule {
                        toggle_set(systems, &key);
                    }
                })
            })
            .collect()
        }
        Rule::Category { names } => {
            let mut counts: HashMap<String, usize> = user
                .categories
                .iter()
                .map(|(cat, members)| (cat.clone(), members.len()))
                .collect();
            for picked in names {
                counts.entry(picked.clone()).or_insert(0);
            }
            let mut items: Vec<(String, usize)> = counts.into_iter().collect();
            irori_core::util::sort_by(&mut items, |a, b| {
                a.0.to_lowercase().cmp(&b.0.to_lowercase())
            });
            items
                .into_iter()
                .map(|(name, n)| {
                    let (sel, key) = (names.contains(&name), name.clone());
                    opt(tag_key(&name), name.into(), n, sel, move |rule| {
                        if let Rule::Category { names } = rule {
                            toggle_set(names, &key);
                        }
                    })
                })
                .collect()
        }
        Rule::Tags { tags } => tag_or_genre_options(snapshot, tags, true),
        Rule::Genre { genres } => tag_or_genre_options(snapshot, genres, false),
        _ => Vec::new(),
    }
}

pub(super) fn prefix_options(
    selected: &str,
    choices: &[irori_services_prefixes::PrefixSectionInfo],
) -> Vec<PickerOption> {
    choices
        .iter()
        .map(|c| {
            let key = c.key.clone();
            let sel = !selected.is_empty() && selected.eq_ignore_ascii_case(&key);
            opt(
                key.clone(),
                c.name.clone().into(),
                c.game_count,
                sel,
                move |rule| {
                    if let Rule::Prefix { prefix } = rule {
                        *prefix = if prefix.eq_ignore_ascii_case(&key) {
                            String::new()
                        } else {
                            key.clone()
                        };
                    }
                },
            )
        })
        .collect()
}

fn tag_or_genre_options(
    snapshot: &LibrarySnapshot,
    picked: &[String],
    include_store_tags: bool,
) -> Vec<PickerOption> {
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    let mut per_game: HashSet<String> = HashSet::new();
    for g in &snapshot.games {
        per_game.clear();
        let store = include_store_tags
            .then(|| snapshot.store_tags(g).iter().map(std::sync::Arc::as_ref))
            .into_iter()
            .flatten();
        for raw in store.chain(g.genres.iter().map(String::as_str)) {
            let key = tag_key(raw);
            if !key.is_empty() && per_game.insert(key.clone()) {
                counts
                    .entry(key)
                    .or_insert_with(|| (raw.trim().to_owned(), 0))
                    .1 += 1;
            }
        }
    }
    if include_store_tags {
        for &popular in POPULAR_TAGS {
            counts
                .entry(tag_key(popular))
                .or_insert_with(|| (popular.to_owned(), 0));
        }
    }
    let picked_keys: HashSet<String> = picked.iter().map(|t| tag_key(t)).collect();
    for raw in picked {
        let key = tag_key(raw);
        if !key.is_empty() {
            counts
                .entry(key)
                .or_insert_with(|| (raw.trim().to_owned(), 0));
        }
    }
    let mut items: Vec<(String, (String, usize))> = counts.into_iter().collect();
    irori_core::util::sort_by(&mut items, |(ka, (la, na)), (kb, (lb, nb))| {
        picked_keys
            .contains(kb)
            .cmp(&picked_keys.contains(ka))
            .then_with(|| (*nb > 0).cmp(&(*na > 0)))
            .then_with(|| nb.cmp(na))
            .then_with(|| la.to_lowercase().cmp(&lb.to_lowercase()))
    });
    items
        .into_iter()
        .map(|(key, (label, count))| {
            let selected = picked_keys.contains(&key);
            let (label_t, key_t) = (label.clone(), key.clone());
            opt(key, label.into(), count, selected, move |rule| match rule {
                Rule::Tags { tags } if include_store_tags => {
                    toggle_keyed_vec(tags, &key_t, &label_t)
                }
                Rule::Genre { genres } if !include_store_tags => {
                    toggle_keyed_vec(genres, &key_t, &label_t)
                }
                _ => {}
            })
        })
        .collect()
}

impl SmartEditor {
    /// Render a non-closing searchable multi-select popover anchored to a compact trigger pill.
    fn apply_button(
        apply: gpui_kit::WeakEntity<SmartEditor>,
        list: super::List,
        row_id: usize,
    ) -> Button {
        Button::new("smart-apply")
            .primary()
            .rounded_full()
            .w_full()
            .label(t("library.fields.apply"))
            .on_click(move |_, window, cx| {
                apply
                    .update(cx, |this, cx| {
                        this.picker_before = None;
                        this.set_picker_open(list, row_id, false, window, cx);
                    })
                    .ok();
            })
    }
    pub(super) fn render_multi_picker(
        &self,
        rctx: RowCtx,
        popover_id: SharedString,
        trigger_label: SharedString,
        allow_custom_term: bool,
        options: Vec<PickerOption>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (list, row_id, is_leave_out) = (rctx.list, rctx.row_id, rctx.is_leave_out);
        let is_open = self.open_picker == Some((list, row_id));
        let search = self.picker_search.clone();
        let options = Rc::new(options);
        let editor = cx.entity().downgrade();
        let trigger = Button::new(SharedString::from(format!("{popover_id}-trigger")))
            .xsmall()
            .outline()
            .rounded_full()
            .label(trigger_label)
            .dropdown_caret(true);

        Popover::new(popover_id)
            .appearance(false)
            .anchor(Anchor::TopLeft)
            .open(is_open)
            .trigger(trigger)
            .on_open_change(cx.listener(move |this, open: &bool, window, cx| {
                this.set_picker_open(list, row_id, *open, window, cx);
            }))
            .content(move |_, window, cx| {
                let c = UiColors::of(cx);
                let theme = cx.theme();
                let hover_bg = irori_ui::surface::hover_wash(cx);
                let accent = if is_leave_out { c.warning } else { c.primary };
                let active_fg = legible(accent, &[theme.popover], TEXT_CONTRAST, cx);
                let primary_fg = theme.primary_foreground;
                let mono = theme.mono_font_family.clone();
                let query = text(&search, cx);
                let (query_lower, query_key) = (query.to_lowercase(), tag_key(&query));

                let can_add_custom = allow_custom_term
                    && !query.is_empty()
                    && !query_key.is_empty()
                    && !options.iter().any(|o| o.id == query_key);

                let picker_row = |id: SharedString, cx: &gpui_kit::App| {
                    h_flex()
                        .id(id)
                        .w_full()
                        .items_center()
                        .px_2()
                        .py_1()
                        .rounded(rems(0.5))
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                };

                let mut rows_el: Vec<AnyElement> = options
                    .iter()
                    .filter(|o| {
                        query_lower.is_empty()
                            || o.label.to_lowercase().contains(&query_lower)
                            || (!query_key.is_empty() && o.id.contains(&query_key))
                    })
                    .enumerate()
                    .map(|(ix, opt)| {
                        let (selected, toggle, editor, mono) = (
                            opt.selected,
                            Rc::clone(&opt.toggle),
                            editor.clone(),
                            mono.clone(),
                        );
                        let check = h_flex()
                            .flex_none()
                            .size(px(15.))
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .when(selected, |el| {
                                el.bg(accent)
                                    .border_color(accent)
                                    .text_color(primary_fg)
                                    .child(Icon::new(IconName::Check).xsmall())
                            })
                            .when(!selected, |el| el.border_color(c.hairline));

                        picker_row(format!("smart-pick-{row_id}-{ix}-{}", opt.id).into(), cx)
                            .justify_between()
                            .gap_2()
                            .when(selected, |el| {
                                el.bg(accent.opacity(0.14))
                                    .text_color(active_fg)
                                    .font_semibold()
                            })
                            .when(!selected, |el| {
                                el.text_color(c.fg).hover(move |s| s.bg(hover_bg))
                            })
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(check)
                                    .child(div().min_w_0().truncate().child(opt.label.clone())),
                            )
                            .when(opt.count > 0, |el| {
                                el.child(
                                    div()
                                        .flex_none()
                                        .font_family(mono)
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(opt.count.to_string()),
                                )
                            })
                            .on_click(move |_, _, cx| {
                                let toggle = Rc::clone(&toggle);
                                let _ = editor.update(cx, |this, cx| {
                                    this.edit_rule_by_id(list, row_id, |rule| toggle(rule), cx);
                                });
                            })
                            .into_any_element()
                    })
                    .collect();

                if can_add_custom {
                    let (add_term, editor, search_clear) =
                        (query.clone(), editor.clone(), search.clone());
                    rows_el.push(
                        picker_row(format!("smart-pick-add-{row_id}").into(), cx)
                            .gap_1p5()
                            .text_color(active_fg)
                            .hover(move |s| s.bg(hover_bg))
                            .child(Icon::new(IconName::Plus).xsmall())
                            .child(t_args(
                                "library.smart.picker_add_custom",
                                &[("value", &add_term)],
                            ))
                            .on_click(move |_, window, cx| {
                                let term = add_term.clone();
                                let _ = editor.update(cx, |this, cx| {
                                    this.edit_rule_by_id(
                                        list,
                                        row_id,
                                        |rule| {
                                            if let Rule::Tags { tags: items }
                                            | Rule::Genre { genres: items } = rule
                                                && !items
                                                    .iter()
                                                    .any(|t| tag_key(t) == tag_key(&term))
                                            {
                                                items.push(term.clone());
                                            }
                                        },
                                        cx,
                                    );
                                });
                                search_clear
                                    .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                            })
                            .into_any_element(),
                    );
                }

                if rows_el.is_empty() {
                    rows_el.push(
                        muted_xs(
                            t_args("library.filters.no_values", &[("query", &query)]),
                            cx,
                        )
                        .py_2()
                        .text_center()
                        .into_any_element(),
                    );
                }

                let apply = editor.clone();
                let panel = v_flex()
                    .w(rems(16.5))
                    .p_2()
                    .gap_2()
                    .child(capsule_input(&search, None, true, true, window, cx))
                    .child(scroll_section(
                        SharedString::from(format!("smart-pick-scroll-{row_id}")),
                        rems(13.),
                        rems(0.125),
                        rows_el,
                    ))
                    .child(Self::apply_button(apply, list, row_id));
                irori_ui::surface::popover_frame(panel, cx)
            })
            .into_any_element()
    }
}
