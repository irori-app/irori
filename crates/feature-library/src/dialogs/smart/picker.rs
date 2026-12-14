//! Searchable multi-select option builders and non-closing checkbox popover
//! shared by rule rows in [`super::SmartEditor`].

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::{GameMode, Runner};
use irori_services::search::tag_key;
use irori_services::{AchievementStatus, EffectiveStatus, LibrarySnapshot, Rule, UserData};
use irori_ui::i18n::t_args;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::{List, SmartEditor};
use crate::dialogs::collection::POPULAR_TAGS;
use crate::dialogs::collection_look::capsule_input;
use crate::dialogs::text;

/// One toggleable choice for a multi-value rule row.
pub(super) struct PickerOption {
    pub(super) id: String,
    pub(super) label: SharedString,
    pub(super) count: usize,
    pub(super) selected: bool,
    pub(super) toggle: Rc<dyn Fn(&mut Rule)>,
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
            let mut counts: HashMap<Runner, usize> = HashMap::new();
            for g in &snapshot.games {
                *counts.entry(g.runner()).or_insert(0) += 1;
            }
            for &r in stores {
                counts.entry(r).or_insert(0);
            }
            let mut list: Vec<(Runner, usize)> = counts.into_iter().collect();
            irori_core::util::sort_by(&mut list, |a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.0.store_name().cmp(b.0.store_name()))
            });
            list.into_iter()
                .map(|(r, count)| PickerOption {
                    id: r.id().to_owned(),
                    label: r.store_name().into(),
                    count,
                    selected: stores.contains(&r),
                    toggle: Rc::new(move |rule| {
                        if let Rule::Store { stores } = rule
                            && !stores.remove(&r)
                        {
                            stores.insert(r);
                        }
                    }),
                })
                .collect()
        }
        Rule::Status { statuses } => {
            let mut counts: HashMap<EffectiveStatus, usize> = HashMap::new();
            for g in &snapshot.games {
                *counts
                    .entry(user.effective_status(&g.id().key()))
                    .or_insert(0) += 1;
            }
            EffectiveStatus::ALL
                .into_iter()
                .map(|s| PickerOption {
                    id: format!("{s:?}"),
                    label: irori_ui::play_status::label(s),
                    count: counts.get(&s).copied().unwrap_or(0),
                    selected: statuses.contains(&s),
                    toggle: Rc::new(move |rule| {
                        if let Rule::Status { statuses } = rule
                            && !statuses.remove(&s)
                        {
                            statuses.insert(s);
                        }
                    }),
                })
                .collect()
        }
        Rule::AchievementStatus { statuses } => AchievementStatus::ALL
            .into_iter()
            .map(|s| PickerOption {
                id: format!("ach-{s:?}"),
                label: crate::filter::achievement_status_label(s),
                count: 0,
                selected: statuses.contains(&s),
                toggle: Rc::new(move |rule| {
                    if let Rule::AchievementStatus { statuses } = rule
                        && !statuses.remove(&s)
                    {
                        statuses.insert(s);
                    }
                }),
            })
            .collect(),
        Rule::Mode { modes } => {
            let mut counts: HashMap<GameMode, usize> = HashMap::new();
            for g in &snapshot.games {
                for &m in snapshot.game_modes(g) {
                    *counts.entry(m).or_insert(0) += 1;
                }
            }
            GameMode::ALL
                .into_iter()
                .map(|m| PickerOption {
                    id: format!("{m:?}"),
                    label: irori_ui::game_mode::label(m),
                    count: counts.get(&m).copied().unwrap_or(0),
                    selected: modes.contains(&m),
                    toggle: Rc::new(move |rule| {
                        if let Rule::Mode { modes } = rule
                            && !modes.remove(&m)
                        {
                            modes.insert(m);
                        }
                    }),
                })
                .collect()
        }
        Rule::ExoCollection { collections } => {
            let mut counts: HashMap<String, usize> = HashMap::new();
            for exo in snapshot
                .games
                .iter()
                .filter_map(|g| g.exo_collection.as_ref())
            {
                *counts.entry(exo.clone()).or_insert(0) += 1;
            }
            for picked in collections {
                counts.entry(picked.clone()).or_insert(0);
            }
            let mut items: Vec<(String, usize)> = counts.into_iter().collect();
            irori_core::util::sort_by(&mut items, |a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            });
            items
                .into_iter()
                .map(|(name, count)| {
                    let selected = collections.iter().any(|c| c.eq_ignore_ascii_case(&name));
                    let name_toggle = name.clone();
                    PickerOption {
                        id: tag_key(&name),
                        label: name.into(),
                        count,
                        selected,
                        toggle: Rc::new(move |rule| {
                            if let Rule::ExoCollection { collections } = rule {
                                let before = collections.len();
                                collections.retain(|c| !c.eq_ignore_ascii_case(&name_toggle));
                                if collections.len() == before {
                                    collections.insert(name_toggle.clone());
                                }
                            }
                        }),
                    }
                })
                .collect()
        }
        Rule::System { systems } => {
            let mut counts: HashMap<String, usize> = HashMap::new();
            for sys in snapshot.games.iter().filter_map(|g| g.system.as_ref()) {
                *counts.entry(sys.clone()).or_insert(0) += 1;
            }
            for picked in systems {
                counts.entry(picked.clone()).or_insert(0);
            }
            let mut items: Vec<(String, String, usize)> = counts
                .into_iter()
                .map(|(id, n)| {
                    let label =
                        irori_engines::systems::get(&id).map_or(id.clone(), |s| s.short.clone());
                    (id, label, n)
                })
                .collect();
            irori_core::util::sort_by(&mut items, |a, b| {
                b.2.cmp(&a.2)
                    .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            });
            items
                .into_iter()
                .map(|(id, label, count)| {
                    let selected = systems.contains(&id);
                    let id_toggle = id.clone();
                    PickerOption {
                        id,
                        label: label.into(),
                        count,
                        selected,
                        toggle: Rc::new(move |rule| {
                            if let Rule::System { systems } = rule
                                && !systems.remove(&id_toggle)
                            {
                                systems.insert(id_toggle.clone());
                            }
                        }),
                    }
                })
                .collect()
        }
        Rule::Category { names } => {
            let mut counts: HashMap<String, usize> = HashMap::new();
            for (cat, members) in &user.categories {
                counts.insert(cat.clone(), members.len());
            }
            for picked in names {
                counts.entry(picked.clone()).or_insert(0);
            }
            let mut items: Vec<(String, usize)> = counts.into_iter().collect();
            irori_core::util::sort_by(&mut items, |a, b| {
                a.0.to_lowercase().cmp(&b.0.to_lowercase())
            });
            items
                .into_iter()
                .map(|(name, count)| {
                    let selected = names.contains(&name);
                    let name_toggle = name.clone();
                    PickerOption {
                        id: tag_key(&name),
                        label: name.into(),
                        count,
                        selected,
                        toggle: Rc::new(move |rule| {
                            if let Rule::Category { names } = rule
                                && !names.remove(&name_toggle)
                            {
                                names.insert(name_toggle.clone());
                            }
                        }),
                    }
                })
                .collect()
        }
        Rule::Tags { tags } => tag_or_genre_options(snapshot, tags, true),
        Rule::Genre { genres } => tag_or_genre_options(snapshot, genres, false),
        _ => Vec::new(),
    }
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
        if include_store_tags {
            for raw in snapshot.store_tags(g) {
                let key = tag_key(raw);
                if !key.is_empty() && per_game.insert(key.clone()) {
                    counts
                        .entry(key)
                        .or_insert_with(|| (raw.trim().to_owned(), 0))
                        .1 += 1;
                }
            }
        }
        for raw in &g.genres {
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
            let key = tag_key(popular);
            counts.entry(key).or_insert_with(|| (popular.to_owned(), 0));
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
    let mut items: Vec<(String, String, usize)> = counts
        .into_iter()
        .map(|(k, (label, n))| (k, label, n))
        .collect();
    irori_core::util::sort_by(&mut items, |a, b| {
        let sa = picked_keys.contains(&a.0);
        let sb = picked_keys.contains(&b.0);
        sb.cmp(&sa)
            .then_with(|| (b.2 > 0).cmp(&(a.2 > 0)))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    items
        .into_iter()
        .map(|(key, label, count)| {
            let selected = picked_keys.contains(&key);
            let label_toggle = label.clone();
            let key_toggle = key.clone();
            PickerOption {
                id: key,
                label: label.into(),
                count,
                selected,
                toggle: Rc::new(move |rule| match rule {
                    Rule::Tags { tags } if include_store_tags => {
                        let before = tags.len();
                        tags.retain(|t| tag_key(t) != key_toggle);
                        if tags.len() == before {
                            tags.push(label_toggle.clone());
                        }
                    }
                    Rule::Genre { genres } if !include_store_tags => {
                        let before = genres.len();
                        genres.retain(|g| tag_key(g) != key_toggle);
                        if genres.len() == before {
                            genres.push(label_toggle.clone());
                        }
                    }
                    _ => {}
                }),
            }
        })
        .collect()
}

/// Render a non-closing searchable multi-select popover anchored to a compact
/// trigger pill.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_multi_picker_popover(
    popover_id: SharedString,
    trigger_label: SharedString,
    list: List,
    row_id: usize,
    is_open: bool,
    is_leave_out: bool,
    allow_custom_term: bool,
    options: Vec<PickerOption>,
    search: Entity<InputState>,
    cx: &mut Context<SmartEditor>,
) -> AnyElement {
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
            let theme = cx.theme();
            let fg = theme.foreground;
            let muted = theme.muted_foreground;
            let border = irori_ui::surface::hairline_color(cx);
            let hover_bg = irori_ui::surface::hover_wash(cx);
            let accent = if is_leave_out {
                theme.warning
            } else {
                theme.primary
            };
            let active_fg = legible(accent, &[theme.popover], TEXT_CONTRAST, cx);
            let mono = theme.mono_font_family.clone();
            let query = text(&search, cx);
            let query_lower = query.to_lowercase();
            let query_key = tag_key(&query);

            let can_add_custom = allow_custom_term
                && !query.is_empty()
                && !query_key.is_empty()
                && !options.iter().any(|o| o.id == query_key);

            let mut rows_el: Vec<AnyElement> = options
                .iter()
                .filter(|o| {
                    query_lower.is_empty()
                        || o.label.to_lowercase().contains(&query_lower)
                        || (!query_key.is_empty() && o.id.contains(&query_key))
                })
                .enumerate()
                .map(|(ix, opt)| {
                    let selected = opt.selected;
                    let toggle = Rc::clone(&opt.toggle);
                    let editor = editor.clone();
                    let mono = mono.clone();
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
                                .text_color(theme.primary_foreground)
                                .child(Icon::new(IconName::Check).xsmall())
                        })
                        .when(!selected, |el| el.border_color(border));

                    h_flex()
                        .id(SharedString::from(format!(
                            "smart-pick-{row_id}-{ix}-{}",
                            opt.id
                        )))
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(rems(0.5))
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
                        .when(selected, |el| {
                            el.bg(accent.opacity(0.14))
                                .text_color(active_fg)
                                .font_semibold()
                        })
                        .when(!selected, |el| {
                            el.text_color(fg).hover(move |s| s.bg(hover_bg))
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
                                    .text_color(muted)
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
                let add_term = query.clone();
                let editor = editor.clone();
                let search_clear = search.clone();
                rows_el.push(
                    h_flex()
                        .id(SharedString::from(format!("smart-pick-add-{row_id}")))
                        .w_full()
                        .items_center()
                        .gap_1p5()
                        .px_2()
                        .py_1()
                        .rounded(rems(0.5))
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_xs()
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
                                    |rule| match rule {
                                        Rule::Tags { tags }
                                            if !tags
                                                .iter()
                                                .any(|t| tag_key(t) == tag_key(&term)) =>
                                        {
                                            tags.push(term.clone());
                                        }
                                        Rule::Genre { genres }
                                            if !genres
                                                .iter()
                                                .any(|g| tag_key(g) == tag_key(&term)) =>
                                        {
                                            genres.push(term.clone());
                                        }
                                        _ => {}
                                    },
                                    cx,
                                );
                            });
                            search_clear.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        })
                        .into_any_element(),
                );
            }

            let panel = v_flex()
                .w(rems(16.5))
                .p_2()
                .gap_2()
                .child(capsule_input(&search, None, true, true, window, cx))
                .child(
                    v_flex().w_full().max_h(rems(13.)).child(
                        v_flex().flex_1().overflow_hidden().child(
                            div().flex_1().overflow_hidden().child(
                                v_flex()
                                    .id(SharedString::from(format!("smart-pick-scroll-{row_id}")))
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .pr_1p5()
                                    .gap_0p5()
                                    .when(rows_el.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .py_2()
                                                .text_center()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(t_args(
                                                    "library.filters.no_values",
                                                    &[("query", &query)],
                                                )),
                                        )
                                    })
                                    .children(rows_el),
                            ),
                        ),
                    ),
                );
            irori_ui::surface::popover_frame(panel, cx)
        })
        .into_any_element()
}
