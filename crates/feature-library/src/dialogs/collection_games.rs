//! Unified `Games` pane data model and row rendering for [`super::collection`].
//!
//! Computes the cached list of active (manually added + tag-matched) and
//! excluded games, plus live search results, so [`super::collection::CollectionDialog`]
//! can render arbitrarily large collections cleanly via `v_virtual_list`.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, div, px, rems, size,
};
use irori_core::{GameId, GameInfo};
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

/// Max search results shown at once when searching for games to add.
pub(crate) const MAX_GAME_RESULTS: usize = 60;

/// Height of one game row (including bottom spacing) inside `v_virtual_list`.
pub(crate) const GAME_ROW_REMS: f32 = 2.65;

/// Height of the excluded-games section header when rows appear above it.
pub(crate) const EXCLUDED_HEADER_WITH_DIVIDER_REMS: f32 = 1.9;

/// Height of the excluded-games section header when it is the first row.
pub(crate) const EXCLUDED_HEADER_TOP_REMS: f32 = 1.35;

/// One virtualised row in the right-hand `Games` pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GameRow {
    /// Manually added game (`×` remove button in unified view, `✓ Added` toggle in search).
    Manual {
        primary_key: String,
        copy_keys: Vec<String>,
        title: String,
        in_search: bool,
    },
    /// Game matched dynamically by selected tags/genres (`By tag` badge + exclude button).
    ByTag {
        primary_key: String,
        copy_keys: Vec<String>,
        title: String,
    },
    /// Unmatched game shown only while searching (`+ Add` button).
    SearchAdd {
        primary_key: String,
        copy_keys: Vec<String>,
        title: String,
    },
    /// Divider + count label separating active games from excluded games.
    ExcludedHeader { count: usize, has_rows_above: bool },
    /// Excluded game with a `Restore` button.
    Excluded {
        primary_key: String,
        copy_keys: Vec<String>,
        title: String,
    },
}

/// Pre-computed default (non-search) contents of the unified `Games` pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnifiedGames {
    /// Number of active games (manually included + tag-matched, excluding excluded games).
    pub(crate) active_count: usize,
    /// Ordered rows ready for virtualised rendering (active games, optional excluded header + rows).
    pub(crate) rows: Vec<GameRow>,
}

/// Callbacks invoked when the user clicks a row action button.
pub(crate) struct GameRowActions<T: 'static> {
    pub(crate) add_manual: fn(&mut T, String, &[String], &mut Context<T>),
    pub(crate) remove_manual: fn(&mut T, &[String], &mut Context<T>),
    pub(crate) exclude: fn(&mut T, String, &[String], &mut Context<T>),
    pub(crate) restore: fn(&mut T, &[String], &mut Context<T>),
}

impl<T: 'static> Clone for GameRowActions<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for GameRowActions<T> {}

/// All copy keys of the library entry headed by `game` (itself alone when uncombined).
pub(crate) fn entry_copy_keys(snapshot: &LibrarySnapshot, game: &GameInfo) -> Vec<String> {
    let id = game.id();
    let copies = snapshot.copies_of(&id);
    if copies.is_empty() {
        vec![id.key()]
    } else {
        copies.iter().map(GameId::key).collect()
    }
}

fn classify_game(
    snapshot: &LibrarySnapshot,
    game: &GameInfo,
    rule_matched: &HashSet<GameId>,
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
    in_search: bool,
    hidden: Option<&BTreeSet<String>>,
) -> Option<(Vec<String>, GameRow)> {
    let primary_key = game.id().key();
    let copy_keys = entry_copy_keys(snapshot, game);
    let is_excluded = copy_keys.iter().any(|k| excluded_games.contains(k));
    let is_included = copy_keys.iter().any(|k| included_games.contains(k));
    let title = game.title.clone();
    let row = if is_excluded {
        GameRow::Excluded {
            primary_key,
            copy_keys: copy_keys.clone(),
            title,
        }
    } else if is_included {
        GameRow::Manual {
            primary_key,
            copy_keys: copy_keys.clone(),
            title,
            in_search,
        }
    } else if rule_matched.contains(&game.id()) && hidden.is_none_or(|h| !h.contains(&primary_key))
    {
        GameRow::ByTag {
            primary_key,
            copy_keys: copy_keys.clone(),
            title,
        }
    } else if in_search {
        GameRow::SearchAdd {
            primary_key,
            copy_keys: copy_keys.clone(),
            title,
        }
    } else {
        return None;
    };
    Some((copy_keys, row))
}

/// Build the unified `Games` list shown when the search bar is empty.
pub(crate) fn build_unified_rows(
    snapshot: &LibrarySnapshot,
    user: &UserData,
    rule_matched: &HashSet<GameId>,
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
) -> UnifiedGames {
    let (mut active, mut excluded, mut resolved) = (Vec::new(), Vec::new(), HashSet::new());

    for game in &snapshot.games {
        if let Some((copy_keys, row)) = classify_game(
            snapshot,
            game,
            rule_matched,
            included_games,
            excluded_games,
            false,
            Some(&user.hidden),
        ) {
            if matches!(row, GameRow::Excluded { .. } | GameRow::Manual { .. }) {
                resolved.extend(copy_keys);
            }
            if matches!(row, GameRow::Excluded { .. }) {
                excluded.push(row);
            } else {
                active.push(row);
            }
        }
    }

    // Preserve keys synced from another machine or an unloaded store.
    for key in included_games
        .iter()
        .filter(|k| !resolved.contains(*k) && !excluded_games.contains(*k))
    {
        active.push(GameRow::Manual {
            primary_key: key.clone(),
            copy_keys: vec![key.clone()],
            title: key.clone(),
            in_search: false,
        });
    }
    for key in excluded_games.iter().filter(|k| !resolved.contains(*k)) {
        excluded.push(GameRow::Excluded {
            primary_key: key.clone(),
            copy_keys: vec![key.clone()],
            title: key.clone(),
        });
    }

    irori_core::util::sort_by_cached_key(&mut active, row_sort_key);
    irori_core::util::sort_by_cached_key(&mut excluded, row_sort_key);

    let active_count = active.len();
    let mut rows = active;
    if !excluded.is_empty() {
        rows.push(GameRow::ExcludedHeader {
            count: excluded.len(),
            has_rows_above: active_count > 0,
        });
        rows.extend(excluded);
    }
    UnifiedGames { active_count, rows }
}

/// Build search result rows for `query_lower` (caller guarantees non-empty).
pub(crate) fn build_search_rows(
    snapshot: &LibrarySnapshot,
    query_lower: &str,
    rule_matched: &HashSet<GameId>,
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
) -> Vec<GameRow> {
    let mut matches: Vec<&GameInfo> = snapshot
        .games
        .iter()
        .map(std::sync::Arc::as_ref)
        .filter(|g| g.title.to_lowercase().contains(query_lower))
        .collect();
    irori_core::util::sort_by_cached_key(&mut matches, |g| {
        let lower = g.title.to_lowercase();
        (!lower.starts_with(query_lower), lower)
    });
    matches.truncate(MAX_GAME_RESULTS);
    matches
        .into_iter()
        .filter_map(|game| {
            classify_game(
                snapshot,
                game,
                rule_matched,
                included_games,
                excluded_games,
                true,
                None,
            )
            .map(|(_, row)| row)
        })
        .collect()
}

/// Compute per-row sizes for `v_virtual_list` from `rows` and the window's `rem_size`.
pub(crate) fn row_sizes(rows: &[GameRow], rem_size: Pixels) -> Rc<Vec<Size<Pixels>>> {
    Rc::new(
        rows.iter()
            .map(|row| {
                let height_rems = match row {
                    GameRow::ExcludedHeader {
                        has_rows_above: true,
                        ..
                    } => EXCLUDED_HEADER_WITH_DIVIDER_REMS,
                    GameRow::ExcludedHeader {
                        has_rows_above: false,
                        ..
                    } => EXCLUDED_HEADER_TOP_REMS,
                    GameRow::Manual { .. }
                    | GameRow::ByTag { .. }
                    | GameRow::SearchAdd { .. }
                    | GameRow::Excluded { .. } => GAME_ROW_REMS,
                };
                size(px(0.), rem_size * height_rems)
            })
            .collect(),
    )
}

fn row_sort_key(row: &GameRow) -> (String, String) {
    match row {
        GameRow::Manual {
            primary_key, title, ..
        }
        | GameRow::ByTag {
            primary_key, title, ..
        }
        | GameRow::SearchAdd {
            primary_key, title, ..
        }
        | GameRow::Excluded {
            primary_key, title, ..
        } => (title.to_lowercase(), primary_key.clone()),
        GameRow::ExcludedHeader { .. } => (String::new(), String::new()),
    }
}

fn game_row_shell(
    debug_sel: String,
    key: &str,
    title: &str,
    excluded: bool,
    origin: Option<SharedString>,
    trailing: AnyElement,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let game = super::collection::banner::game_for_key(key, irori_ui::models(cx).library.read(cx));
    div()
        .w_full()
        .h(rems(GAME_ROW_REMS))
        .pb_1()
        .child(
            h_flex()
                .id(SharedString::from(debug_sel.clone()))
                .when_some(origin, |row, tip| {
                    row.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                })
                .debug_selector(move || debug_sel.clone())
                .w_full()
                .h_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .rounded_md()
                .bg(c.secondary.opacity(if excluded { 0.16 } else { 0.28 }))
                .when_some(game, |el, g| {
                    el.child(
                        irori_ui::components::GameCover::new(g.clone())
                            .shape(irori_settings_schema::settings::CoverShape::Banner)
                            .width(rems(3.15))
                            .height(rems(1.8))
                            .radius(px(5.)),
                    )
                    .child(
                        irori_ui::components::runner_icon(&g.runner(), IconName::Gamepad2)
                            .xsmall()
                            .text_color(c.muted),
                    )
                })
                .when(excluded, |el| {
                    el.border_1().border_color(c.border.opacity(0.45))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(if excluded { c.muted } else { c.fg })
                        .truncate()
                        .child(title.to_owned()),
                )
                .child(trailing),
        )
        .into_any_element()
}

fn action_wrap(debug_sel: String, child: impl IntoElement) -> AnyElement {
    div()
        .flex_none()
        .debug_selector(move || debug_sel.clone())
        .child(child)
        .into_any_element()
}

fn game_btn(id: String, icon: IconName) -> Button {
    Button::new(SharedString::from(id)).xsmall().icon(icon)
}

/// Render a single [`GameRow`] at virtual index `ix`.
pub(crate) fn render_game_row<T: 'static>(
    ix: usize,
    row: &GameRow,
    actions: GameRowActions<T>,
    cx: &mut Context<T>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);

    match row {
        GameRow::ExcludedHeader {
            count,
            has_rows_above,
        } => {
            let heading = match count {
                1 => t("library.collection.excluded_one"),
                n => t_args(
                    "library.collection.excluded_other",
                    &[("count", &n.to_string())],
                ),
            };
            let height = if *has_rows_above {
                EXCLUDED_HEADER_WITH_DIVIDER_REMS
            } else {
                EXCLUDED_HEADER_TOP_REMS
            };
            v_flex()
                .debug_selector(|| "collection-games-excluded-header".into())
                .w_full()
                .h(rems(height))
                .justify_end()
                .when(*has_rows_above, |el| {
                    el.child(div().w_full().h(px(1.)).mb_1p5().bg(c.border))
                })
                .child(
                    div()
                        .px_1()
                        .pb_0p5()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted)
                        .child(heading),
                )
                .into_any_element()
        }
        GameRow::Manual {
            primary_key,
            copy_keys,
            title,
            in_search,
        } => {
            let keys = copy_keys.clone();
            let btn = if *in_search {
                game_btn(format!("collection-game-act-{ix}"), IconName::Check)
                    .outline()
                    .label(t("library.collection.added_game"))
                    .text_color(active_fg)
            } else {
                game_btn(format!("collection-included-{ix}"), IconName::X)
                    .ghost()
                    .tooltip(t("library.collection.remove_game"))
            }
            .on_click(cx.listener(move |this, _, _, cx| (actions.remove_manual)(this, &keys, cx)));
            let trailing = action_wrap(format!("collection-game-remove-{primary_key}"), btn);
            game_row_shell(
                format!("collection-game-manual-{primary_key}"),
                primary_key,
                title,
                false,
                Some(t("library.collection.origin_manual")),
                trailing,
                cx,
            )
        }
        GameRow::ByTag {
            primary_key,
            copy_keys,
            title,
        } => {
            let (excl_key, keys) = (primary_key.clone(), copy_keys.clone());
            let btn = game_btn(format!("collection-game-excl-{ix}"), IconName::X)
                .ghost()
                .tooltip(t("library.collection.exclude_game"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    (actions.exclude)(this, excl_key.clone(), &keys, cx);
                }));
            let trailing = action_wrap(format!("collection-game-exclude-{primary_key}"), btn);
            game_row_shell(
                format!("collection-game-by-tag-{primary_key}"),
                primary_key,
                title,
                false,
                Some(t("library.collection.origin_rule")),
                trailing,
                cx,
            )
        }
        GameRow::SearchAdd {
            primary_key,
            copy_keys,
            title,
        } => {
            let (add_key, keys) = (primary_key.clone(), copy_keys.clone());
            let btn = game_btn(format!("collection-game-act-{ix}"), IconName::Plus)
                .outline()
                .label(t("library.collection.add_game"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    (actions.add_manual)(this, add_key.clone(), &keys, cx);
                }));
            let trailing = action_wrap(format!("collection-game-add-{primary_key}"), btn);
            game_row_shell(
                format!("collection-game-add-row-{primary_key}"),
                primary_key,
                title,
                false,
                None,
                trailing,
                cx,
            )
        }
        GameRow::Excluded {
            primary_key,
            copy_keys,
            title,
        } => {
            let keys = copy_keys.clone();
            let btn = game_btn(format!("collection-restore-{ix}"), IconName::Undo2)
                .ghost()
                .label(t("library.collection.restore"))
                .on_click(cx.listener(move |this, _, _, cx| (actions.restore)(this, &keys, cx)));
            let trailing = action_wrap(format!("collection-game-restore-{primary_key}"), btn);
            game_row_shell(
                format!("collection-game-excluded-{primary_key}"),
                primary_key,
                title,
                true,
                None,
                trailing,
                cx,
            )
        }
    }
}

#[cfg(test)]
mod tests;
