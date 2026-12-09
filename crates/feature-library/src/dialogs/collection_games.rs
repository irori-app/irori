//! Unified `Games` pane data model and row rendering for [`super::collection`].
//!
//! Computes the cached list of active (manually added + tag-matched) and
//! excluded games, plus live search results, so [`super::collection::CollectionDialog`]
//! can render arbitrarily large collections cleanly via `v_virtual_list`.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Size, Styled as _, div, px, rems, size,
};
use irori_core::{GameId, GameInfo};
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};

/// Max search results shown at once when searching for games to add.
pub(crate) const MAX_GAME_RESULTS: usize = 60;

/// Height of one game row (including bottom spacing) inside `v_virtual_list`.
pub(crate) const GAME_ROW_REMS: f32 = 2.25;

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

/// Build the unified `Games` list shown when the search bar is empty:
/// all active games (manually added and tag-matched) sorted alphabetically,
/// followed by excluded games under a clear section header so users can
/// restore any excluded game in one click.
pub(crate) fn build_unified_rows(
    snapshot: &LibrarySnapshot,
    user: &UserData,
    rule_matched: &HashSet<GameId>,
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
) -> UnifiedGames {
    let mut active: Vec<GameRow> = Vec::new();
    let mut excluded: Vec<GameRow> = Vec::new();
    let mut resolved_keys: HashSet<String> = HashSet::new();

    for game in &snapshot.games {
        let primary_key = game.id().key();
        let copy_keys = entry_copy_keys(snapshot, game);
        let is_excluded = copy_keys.iter().any(|k| excluded_games.contains(k));
        let is_included = copy_keys.iter().any(|k| included_games.contains(k));
        if is_excluded || is_included {
            for key in &copy_keys {
                resolved_keys.insert(key.clone());
            }
        }
        if is_excluded {
            excluded.push(GameRow::Excluded {
                primary_key,
                copy_keys,
                title: game.title.clone(),
            });
        } else if is_included {
            active.push(GameRow::Manual {
                primary_key,
                copy_keys,
                title: game.title.clone(),
                in_search: false,
            });
        } else if rule_matched.contains(&game.id()) && !user.hidden.contains(&primary_key) {
            active.push(GameRow::ByTag {
                primary_key,
                copy_keys,
                title: game.title.clone(),
            });
        }
    }

    // Preserve keys synced from another machine or an unloaded store so users
    // can still see and remove/restore them.
    for key in included_games {
        if !resolved_keys.contains(key) && !excluded_games.contains(key) {
            active.push(GameRow::Manual {
                primary_key: key.clone(),
                copy_keys: vec![key.clone()],
                title: key.clone(),
                in_search: false,
            });
        }
    }
    for key in excluded_games {
        if !resolved_keys.contains(key) {
            excluded.push(GameRow::Excluded {
                primary_key: key.clone(),
                copy_keys: vec![key.clone()],
                title: key.clone(),
            });
        }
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
        .map(|game| {
            let primary_key = game.id().key();
            let copy_keys = entry_copy_keys(snapshot, game);
            let is_excluded = copy_keys.iter().any(|k| excluded_games.contains(k));
            let is_included = copy_keys.iter().any(|k| included_games.contains(k));
            let by_rules = rule_matched.contains(&game.id());

            if is_excluded {
                GameRow::Excluded {
                    primary_key,
                    copy_keys,
                    title: game.title.clone(),
                }
            } else if is_included {
                GameRow::Manual {
                    primary_key,
                    copy_keys,
                    title: game.title.clone(),
                    in_search: true,
                }
            } else if by_rules {
                GameRow::ByTag {
                    primary_key,
                    copy_keys,
                    title: game.title.clone(),
                }
            } else {
                GameRow::SearchAdd {
                    primary_key,
                    copy_keys,
                    title: game.title.clone(),
                }
            }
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

/// Render a single [`GameRow`] at virtual index `ix`.
pub(crate) fn render_game_row<T: 'static>(
    ix: usize,
    row: &GameRow,
    actions: GameRowActions<T>,
    cx: &mut Context<T>,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = theme.border;
    let row_bg = theme.secondary.opacity(0.28);
    let excluded_bg = theme.secondary.opacity(0.16);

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
                    el.child(div().w_full().h(px(1.)).mb_1p5().bg(border))
                })
                .child(
                    div()
                        .px_1()
                        .pb_0p5()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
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
            let row_key = primary_key.clone();
            let btn_key = primary_key.clone();
            let rem_keys = copy_keys.clone();
            let button = if *in_search {
                Button::new(SharedString::from(format!("collection-game-act-{ix}")))
                    .xsmall()
                    .outline()
                    .icon(IconName::Check)
                    .label(t("library.collection.added_game"))
                    .text_color(active_fg)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        (actions.remove_manual)(this, &rem_keys, cx);
                    }))
            } else {
                Button::new(SharedString::from(format!("collection-included-{ix}")))
                    .xsmall()
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(t("library.collection.remove_game"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        (actions.remove_manual)(this, &rem_keys, cx);
                    }))
            };
            div()
                .w_full()
                .h(rems(GAME_ROW_REMS))
                .pb_1()
                .child(
                    h_flex()
                        .debug_selector(move || format!("collection-game-manual-{row_key}"))
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .bg(row_bg)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(fg)
                                .truncate()
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .debug_selector(move || format!("collection-game-remove-{btn_key}"))
                                .child(button),
                        ),
                )
                .into_any_element()
        }
        GameRow::ByTag {
            primary_key,
            copy_keys,
            title,
        } => {
            let row_key = primary_key.clone();
            let badge_key = primary_key.clone();
            let btn_key = primary_key.clone();
            let excl_key = primary_key.clone();
            let excl_keys = copy_keys.clone();
            div()
                .w_full()
                .h(rems(GAME_ROW_REMS))
                .pb_1()
                .child(
                    h_flex()
                        .debug_selector(move || format!("collection-game-by-tag-{row_key}"))
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .bg(row_bg)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(fg)
                                .truncate()
                                .child(title.clone()),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .debug_selector(move || {
                                            format!("collection-game-by-tag-badge-{badge_key}")
                                        })
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(primary.opacity(0.14))
                                        .text_xs()
                                        .text_color(active_fg)
                                        .child(t("library.collection.by_tag")),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .debug_selector(move || {
                                            format!("collection-game-exclude-{btn_key}")
                                        })
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "collection-game-excl-{ix}"
                                            )))
                                            .xsmall()
                                            .ghost()
                                            .icon(IconName::X)
                                            .tooltip(t("library.collection.exclude_game"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                (actions.exclude)(
                                                    this,
                                                    excl_key.clone(),
                                                    &excl_keys,
                                                    cx,
                                                );
                                            })),
                                        ),
                                ),
                        ),
                )
                .into_any_element()
        }
        GameRow::SearchAdd {
            primary_key,
            copy_keys,
            title,
        } => {
            let row_key = primary_key.clone();
            let btn_key = primary_key.clone();
            let add_key = primary_key.clone();
            let add_keys = copy_keys.clone();
            div()
                .w_full()
                .h(rems(GAME_ROW_REMS))
                .pb_1()
                .child(
                    h_flex()
                        .debug_selector(move || format!("collection-game-add-row-{row_key}"))
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .bg(row_bg)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(fg)
                                .truncate()
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .debug_selector(move || format!("collection-game-add-{btn_key}"))
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "collection-game-act-{ix}"
                                    )))
                                    .xsmall()
                                    .outline()
                                    .icon(IconName::Plus)
                                    .label(t("library.collection.add_game"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        (actions.add_manual)(this, add_key.clone(), &add_keys, cx);
                                    })),
                                ),
                        ),
                )
                .into_any_element()
        }
        GameRow::Excluded {
            primary_key,
            copy_keys,
            title,
        } => {
            let row_key = primary_key.clone();
            let btn_key = primary_key.clone();
            let restore_keys = copy_keys.clone();
            div()
                .w_full()
                .h(rems(GAME_ROW_REMS))
                .pb_1()
                .child(
                    h_flex()
                        .debug_selector(move || format!("collection-game-excluded-{row_key}"))
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .bg(excluded_bg)
                        .border_1()
                        .border_color(border.opacity(0.45))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted)
                                .truncate()
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .debug_selector(move || {
                                    format!("collection-game-restore-{btn_key}")
                                })
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "collection-restore-{ix}"
                                    )))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Undo2)
                                    .label(t("library.collection.restore"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        (actions.restore)(this, &restore_keys, cx);
                                    })),
                                ),
                        ),
                )
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use irori_core::Runner;

    use super::*;

    fn snapshot_of(games: Vec<Arc<GameInfo>>, user: &UserData) -> LibrarySnapshot {
        let store_priority = irori_core::settings::UiPrefs::default().effective_store_priority();
        LibrarySnapshot::new(
            1,
            irori_services::copies::group(games, user, true, &store_priority),
            HashMap::new(),
        )
    }

    #[test]
    fn unified_rows_list_tag_matches_manual_additions_and_exclusions() {
        let user = UserData::default();
        let re2 = crate::filter::tests::game(Runner::Steam, "10", "Resident Evil 2", true);
        let l4d = crate::filter::tests::game(Runner::Steam, "20", "Left 4 Dead 2", true);
        let hades = crate::filter::tests::game(Runner::Gog, "30", "Hades", true);
        let celeste = crate::filter::tests::game(Runner::Gog, "40", "Celeste", true);
        let snap = snapshot_of(vec![re2, l4d, hades, celeste], &user);

        let rule_matched = HashSet::from([
            GameId::new(Runner::Steam, "10"),
            GameId::new(Runner::Steam, "20"),
        ]);
        let included = BTreeSet::from(["gog:30".to_owned()]);
        let excluded = BTreeSet::from(["steam:20".to_owned()]);

        let unified = build_unified_rows(&snap, &user, &rule_matched, &included, &excluded);
        assert_eq!(unified.active_count, 2);
        assert_eq!(
            unified.rows,
            vec![
                GameRow::Manual {
                    primary_key: "gog:30".into(),
                    copy_keys: vec!["gog:30".into()],
                    title: "Hades".into(),
                    in_search: false,
                },
                GameRow::ByTag {
                    primary_key: "steam:10".into(),
                    copy_keys: vec!["steam:10".into()],
                    title: "Resident Evil 2".into(),
                },
                GameRow::ExcludedHeader {
                    count: 1,
                    has_rows_above: true,
                },
                GameRow::Excluded {
                    primary_key: "steam:20".into(),
                    copy_keys: vec!["steam:20".into()],
                    title: "Left 4 Dead 2".into(),
                },
            ]
        );
    }

    #[test]
    fn unified_rows_deduplicate_combined_copies_and_filter_hidden_rule_matches() {
        let mut user = UserData::default();
        user.hidden.insert("gog:50".into());

        let steam_hades = crate::filter::tests::game(Runner::Steam, "100", "Hades", true);
        let epic_hades = crate::filter::tests::game(Runner::Legendary, "200", "Hades", false);
        let hidden_game = crate::filter::tests::game(Runner::Gog, "50", "Secret Zombie", false);
        let snap = snapshot_of(vec![steam_hades, epic_hades, hidden_game], &user);

        let rule_matched = HashSet::from([
            GameId::new(Runner::Steam, "100"),
            GameId::new(Runner::Gog, "50"),
        ]);
        // Secondary copy manually included; offline key also included.
        let included = BTreeSet::from(["legendary:200".to_owned(), "epic:offline".to_owned()]);
        let excluded = BTreeSet::new();

        let unified = build_unified_rows(&snap, &user, &rule_matched, &included, &excluded);
        assert_eq!(unified.active_count, 2);
        assert_eq!(
            unified.rows,
            vec![
                GameRow::Manual {
                    primary_key: "epic:offline".into(),
                    copy_keys: vec!["epic:offline".into()],
                    title: "epic:offline".into(),
                    in_search: false,
                },
                GameRow::Manual {
                    primary_key: "steam:100".into(),
                    copy_keys: vec!["steam:100".into(), "legendary:200".into()],
                    title: "Hades".into(),
                    in_search: false,
                },
            ]
        );
    }

    #[test]
    fn unified_rows_show_excluded_without_divider_when_no_active_games() {
        let user = UserData::default();
        let re2 = crate::filter::tests::game(Runner::Steam, "10", "Resident Evil 2", true);
        let snap = snapshot_of(vec![re2], &user);
        let excluded = BTreeSet::from(["steam:10".to_owned()]);

        let unified =
            build_unified_rows(&snap, &user, &HashSet::new(), &BTreeSet::new(), &excluded);
        assert_eq!(unified.active_count, 0);
        assert_eq!(
            unified.rows,
            vec![
                GameRow::ExcludedHeader {
                    count: 1,
                    has_rows_above: false,
                },
                GameRow::Excluded {
                    primary_key: "steam:10".into(),
                    copy_keys: vec!["steam:10".into()],
                    title: "Resident Evil 2".into(),
                },
            ]
        );
    }

    #[test]
    fn search_rows_classify_manual_by_tag_excluded_and_addable_games() {
        let user = UserData::default();
        let g1 = crate::filter::tests::game(Runner::Steam, "1", "Zombie Army", true);
        let g2 = crate::filter::tests::game(Runner::Steam, "2", "Zombie Driver", true);
        let g3 = crate::filter::tests::game(Runner::Steam, "3", "Super Zombie", true);
        let g4 = crate::filter::tests::game(Runner::Steam, "4", "Zombie Night", true);
        let snap = snapshot_of(vec![g1, g2, g3, g4], &user);

        let rule_matched = HashSet::from([GameId::new(Runner::Steam, "1")]);
        let included = BTreeSet::from(["steam:2".to_owned()]);
        let excluded = BTreeSet::from(["steam:4".to_owned()]);

        let rows = build_search_rows(&snap, "zombie", &rule_matched, &included, &excluded);
        // Prefix matches ("Zombie ...") sort before mid-string match ("Super Zombie").
        assert_eq!(
            rows,
            vec![
                GameRow::ByTag {
                    primary_key: "steam:1".into(),
                    copy_keys: vec!["steam:1".into()],
                    title: "Zombie Army".into(),
                },
                GameRow::Manual {
                    primary_key: "steam:2".into(),
                    copy_keys: vec!["steam:2".into()],
                    title: "Zombie Driver".into(),
                    in_search: true,
                },
                GameRow::Excluded {
                    primary_key: "steam:4".into(),
                    copy_keys: vec!["steam:4".into()],
                    title: "Zombie Night".into(),
                },
                GameRow::SearchAdd {
                    primary_key: "steam:3".into(),
                    copy_keys: vec!["steam:3".into()],
                    title: "Super Zombie".into(),
                },
            ]
        );
    }
}
