//! Pure data model, rule extraction, term suggestions, undoable delete, and
//! preview cache structs for [`super::CollectionDialog`].

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{App, Pixels, SharedString, Size, Window};
use irori_services::search::tag_key;
use irori_services::smart_categories::IndexKey;
use irori_services::{Condition, Match, Rule, SmartCategory};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::super::categories::{NameError, validate_name};
use super::super::collection_games::{GameRow, UnifiedGames};
use super::super::collection_tags::POPULAR_TAGS;
use crate::views::{self, TabKey};

/// Whether `category` is a simple `Match::Any` tag/genre (or manual-only)
/// collection that can be edited safely in [`super::CollectionDialog`] without
/// losing other rule types or `Match::All` semantics.
pub(crate) fn is_simple_tag_collection(category: &SmartCategory) -> bool {
    !category.is_unreadable()
        && category.matching == Match::Any
        && category.leave_out.is_empty()
        && category
            .rules
            .iter()
            .all(|c| matches!(c.rule, Some(Rule::Tags { .. } | Rule::Genre { .. })))
}

fn dedup_terms<'a>(terms: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    terms
        .into_iter()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            let key = tag_key(trimmed);
            (!key.is_empty() && seen.insert(key)).then(|| trimmed.to_owned())
        })
        .collect()
}

/// Extract every tag and genre currently matched by `category`, deduplicated by [`tag_key`].
pub(crate) fn extract_terms(category: &SmartCategory) -> Vec<String> {
    dedup_terms(
        category
            .rules
            .iter()
            .filter_map(|c| match &c.rule {
                Some(Rule::Tags { tags }) => Some(tags.as_slice()),
                Some(Rule::Genre { genres }) => Some(genres.as_slice()),
                _ => None,
            })
            .flatten()
            .map(String::as_str),
    )
}

/// Build a [`SmartCategory`] from `base`, replacing its name, colour, icon,
/// sidebar pin state, tag/genre rules, manually included games, and manually
/// excluded games while preserving any unknown fields and `leave_out` rows.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)] // Pure builder mirroring CollectionDialog fields.
pub(crate) fn build_collection_category(
    base: &SmartCategory,
    name: String,
    colour: Option<String>,
    icon: Option<String>,
    pinned: bool,
    terms: &[String],
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
) -> SmartCategory {
    let mut next = base.clone();
    next.name = name;
    next.matching = Match::Any;
    next.look.pinned = pinned;
    next.look.colour = colour;
    next.look.icon = icon.filter(|slug| slug != "sparkles");
    next.included_games = included_games.clone();
    next.excluded_games = excluded_games.clone();
    let cleaned = dedup_terms(terms.iter().map(String::as_str));
    // Returning from the rule editor must preserve arbitrary conditions and
    // the distinction between "all games" and an empty manual collection.
    if !is_simple_tag_collection(base) && (!base.rules.is_empty() || !base.leave_out.is_empty()) {
        next.matching = base.matching.clone();
        if !cleaned.is_empty() {
            next.rules
                .push(Condition::new(Rule::Tags { tags: cleaned }));
        }
        return next;
    }
    if cleaned == extract_terms(base) && !base.rules.is_empty() {
        next.matching = base.matching.clone();
        return next;
    }
    next.manual_only = cleaned.is_empty();
    next.rules = if cleaned.is_empty() {
        Vec::new()
    } else {
        vec![
            Condition::new(Rule::Tags {
                tags: cleaned.clone(),
            }),
            Condition::new(Rule::Genre { genres: cleaned }),
        ]
    };
    next
}

/// Combine library tags, library genres, and [`POPULAR_TAGS`] into a deduplicated
/// list of `(key, display_name)`. Tags actually present in the user's library come
/// first (ordered by frequency descending, then alphabetically) so real library
/// genres appear immediately for 1-click picking, followed by remaining popular tags.
pub(crate) fn available_terms(
    library: &irori_services::LibrarySnapshot,
) -> Vec<(String, String, usize)> {
    let mut map: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for game in &library.games {
        let mut seen_in_game = HashSet::new();
        for raw in library
            .store_tags(game)
            .iter()
            .map(std::sync::Arc::as_ref)
            .chain(game.genres.iter().map(String::as_str))
        {
            let trimmed = raw.trim();
            let key = tag_key(trimmed);
            if key.is_empty() || !seen_in_game.insert(key.clone()) {
                continue;
            }
            let entry = map
                .entry(key)
                .or_insert_with(|| (trimmed.to_owned(), 0usize));
            entry.1 += 1;
        }
    }
    for (k, name) in crate::filter::present_genres(library) {
        let key = tag_key(&name);
        let resolved = if !key.is_empty() { key } else { k };
        if !resolved.is_empty() {
            map.entry(resolved).or_insert((name, 1));
        }
    }
    for &popular in POPULAR_TAGS {
        let key = tag_key(popular);
        map.entry(key).or_insert_with(|| (popular.to_owned(), 0));
    }
    let mut out: Vec<(String, (String, usize))> = map.into_iter().collect();
    irori_core::util::sort_by(&mut out, |(ka, (na, ca)), (kb, (nb, cb))| {
        cb.cmp(ca)
            .then_with(|| na.to_lowercase().cmp(&nb.to_lowercase()))
            .then_with(|| ka.cmp(kb))
    });
    out.into_iter().map(|(k, (name, n))| (k, name, n)).collect()
}

/// Delete smart category `id`, remove its tab metadata, and push an Undo notification.
pub(crate) fn delete_collection_with_undo(id: String, window: &mut Window, cx: &mut App) {
    let saved = models(cx)
        .library
        .read(cx)
        .user
        .smart_categories
        .get(&id)
        .cloned();
    let Some(removed) = saved else {
        return;
    };
    let name = removed.name.clone();
    let b = backend(cx);
    let delete_id = id.clone();
    irori_ui::state::run_infallible(cx, async move {
        b.userdata.delete_smart_category(&delete_id);
    })
    .detach();
    let tab_key = TabKey::Collection(id.clone());
    let saved_prefs = views::saved_views(cx).update(cx, |m, cx| {
        m.update(
            |v| {
                let prefs = v.take_tab_prefs(&tab_key);
                v.forget_tab(&tab_key);
                prefs
            },
            cx,
        )
    });
    if let Some(filters) = crate::filters_panel::active_filters(cx) {
        let forget_id = id.clone();
        filters.update(cx, |m, cx| m.update(|f| f.forget_smart(&forget_id), cx));
    }

    let restore_backend = backend(cx);
    let restore_id = id.clone();
    let restore_cat = removed.clone();
    window.push_notification(
        Notification::info(t_args("library.collection.deleted", &[("name", &name)]))
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let b = restore_backend.clone();
                let id = restore_id.clone();
                let cat = restore_cat.clone();
                let prefs = saved_prefs.clone();
                Button::new("undo-delete-collection")
                    .label(t("library.bulk.undo"))
                    .small()
                    .on_click(move |_, window, cx| {
                        let b = b.clone();
                        let id_copy = id.clone();
                        let cat_copy = cat.clone();
                        irori_ui::state::run_infallible(cx, async move {
                            b.userdata.save_smart_category(Some(&id_copy), cat_copy);
                        })
                        .detach();
                        let key = TabKey::Collection(id.clone());
                        let prefs = prefs.clone();
                        views::saved_views(cx).update(cx, |m, cx| {
                            m.update(
                                |v| {
                                    v.ensure_tab_visible(&key);
                                    if let Some(prefs) = prefs {
                                        v.restore_tab_prefs(&key, prefs);
                                    }
                                },
                                cx,
                            )
                        });
                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true),
        cx,
    );
}

/// Validate a collection or smart category name against existing user categories.
pub(crate) fn validate_category_name(
    id: Option<&str>,
    base_name: &str,
    current_name: &str,
    cx: &App,
) -> Result<String, NameError> {
    let existing: Vec<String> = models(cx)
        .library
        .read(cx)
        .user
        .categories_in_order()
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    let renaming = id.map(|_| base_name);
    match validate_name(current_name, &existing, renaming) {
        Err(NameError::Unchanged) => Ok(base_name.to_owned()),
        other => other,
    }
}

/// Save a collection/smart category, make new tabs visible, close the dialog, and notify.
pub(crate) fn save_category_and_notify(
    id: Option<&str>,
    name: String,
    mut category: SmartCategory,
    window: &mut Window,
    cx: &mut App,
) {
    category.name = name.clone();
    let is_new = id.is_none();
    let target_id = id
        .map(str::to_owned)
        .unwrap_or_else(irori_services::smart_categories::new_id);
    let save_id = target_id.clone();
    let b = backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        b.userdata.save_smart_category(Some(&save_id), category);
    })
    .detach();
    if is_new {
        let tab = TabKey::Collection(target_id);
        views::saved_views(cx).update(cx, |m, cx| m.update(|v| v.ensure_tab_visible(&tab), cx));
    }
    window.close_dialog(cx);
    window.push_notification(
        Notification::success(t_args("library.smart.saved", &[("name", &name)])),
        cx,
    );
}

/// Localized live game-match count badge label shared by collection and smart editors.
pub(crate) fn match_count_label(count: usize) -> SharedString {
    match count {
        0 => t("library.collection.zero_games"),
        1 => t("library.smart.matches_one"),
        n => t_args("library.smart.matches_other", &[("count", &n.to_string())]),
    }
}

/// Inputs that affect rule evaluation and the unified `Games` pane.
///
/// Excluding cosmetic fields (`name`, `look`) keeps name edits, colour picks,
/// and icon changes from re-evaluating the library.
#[derive(Clone, PartialEq)]
pub(super) struct PreviewInput {
    pub(super) matching: Match,
    pub(super) rules: Vec<Condition>,
    pub(super) leave_out: Vec<Condition>,
    pub(super) manual_only: bool,
    pub(super) included_games: BTreeSet<String>,
    pub(super) excluded_games: BTreeSet<String>,
    pub(super) index: IndexKey,
}

impl PreviewInput {
    pub(super) fn from_draft(draft: &SmartCategory, index: IndexKey) -> Self {
        Self {
            matching: draft.matching.clone(),
            rules: draft.rules.clone(),
            leave_out: draft.leave_out.clone(),
            manual_only: draft.manual_only,
            included_games: draft.included_games.clone(),
            excluded_games: draft.excluded_games.clone(),
            index,
        }
    }
}

pub(super) struct CollectionPreview {
    pub(super) input: PreviewInput,
    pub(super) count: usize,
    pub(super) rule_matched: HashSet<irori_core::GameId>,
    pub(super) unified: UnifiedGames,
}

pub(super) struct GamesListCache {
    pub(super) input: PreviewInput,
    pub(super) query_lower: String,
    pub(super) rem_size: Pixels,
    pub(super) rows: Vec<GameRow>,
    pub(super) sizes: Rc<Vec<Size<Pixels>>>,
}
