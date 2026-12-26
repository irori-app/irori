//! Async cache and pure filter helpers for `collection.filter` extension
//! collections. Evaluates enabled `library_read` extensions off the GPUI UI
//! thread via [`irori_ui::run`] whenever `Event::LibraryUpdated` bumps the
//! library snapshot revision, skipping immediately with zero spawns when
//! suppressed or no eligible extension is enabled.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use irori_core::GameInfo;
use irori_core::process::CancellationToken;
use irori_services::{Backend, CategoryIndex, LibrarySnapshot, UserData};
use irori_ui::state::AppState;
use irori_ui::{Models, backend, models, run};
use serde::Serialize;

use crate::filter::ViewFilter;

/// One dynamic collection contributed by an enabled `collection.filter` extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtCollection {
    /// Canonical selection key (`"<ext_id>:<id>"`).
    pub key: String,
    pub ext_id: String,
    pub id: String,
    pub name: String,
    /// Validated game keys (`"<runner>:<app_name>"`).
    pub game_keys: HashSet<String>,
}

impl ExtCollection {
    pub fn new(
        ext_id: impl Into<String>,
        id: impl Into<String>,
        name: impl Into<String>,
        game_keys: impl IntoIterator<Item = String>,
    ) -> Self {
        let ext_id = ext_id.into();
        let id = id.into();
        Self {
            key: ext_collection_key(&ext_id, &id),
            ext_id,
            id,
            name: name.into(),
            game_keys: game_keys.into_iter().collect(),
        }
    }
}

/// Canonical selection key for an extension collection (`"<ext_id>:<id>"`).
pub fn ext_collection_key(ext_id: &str, id: &str) -> String {
    format!("{ext_id}:{id}")
}

#[derive(Serialize)]
struct WireCollectionInput {
    runner: String,
    app_name: String,
    title: String,
    genres: Vec<String>,
    tags: Vec<String>,
    playtime_mins: u64,
    is_installed: bool,
}

/// Whether `b.ext_host` has any enabled extension eligible for `collection.filter`
/// (`library_read` permission and not suppressed).
pub fn has_eligible_extensions(b: &Backend) -> bool {
    !b.ext_host.is_suppressed()
        && b.ext_host
            .enabled_manifests()
            .iter()
            .any(|m| m.permissions.library_read)
}

fn build_wire_inputs(snapshot: &LibrarySnapshot, user: &UserData) -> Vec<WireCollectionInput> {
    snapshot
        .games
        .iter()
        .map(|g| {
            let id = g.id();
            let key = id.key();
            let playtime_mins = user.playtime.get(&key).map_or(0, |p| p.total_minutes);
            let tags = snapshot
                .store_tags(g)
                .iter()
                .map(|t| t.to_string())
                .collect();
            WireCollectionInput {
                runner: id.runner.id().to_owned(),
                app_name: id.app_name.to_string(),
                title: g.title.clone(),
                genres: g.genres.clone(),
                tags,
                playtime_mins,
                is_installed: g.is_installed,
            }
        })
        .collect()
}

/// Evaluate `collection.filter` hooks for `snapshot` off the UI thread.
///
/// Returns immediately with zero worker spawns when `b.ext_host` is suppressed
/// or no enabled extension declares `library_read`.
pub async fn evaluate_extension_collections(
    b: &Backend,
    snapshot: &LibrarySnapshot,
    user: &UserData,
) -> Vec<ExtCollection> {
    if !has_eligible_extensions(b) || snapshot.games.is_empty() {
        return Vec::new();
    }
    let wire = build_wire_inputs(snapshot, user);
    let raw = match serde_json::to_value(&wire) {
        Ok(val) => val,
        Err(err) => {
            tracing::warn!(error = %err, "serializing collection.filter inputs failed");
            return Vec::new();
        }
    };
    let inputs: Vec<_> = match serde_json::from_value(raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            tracing::warn!(error = %err, "converting collection.filter inputs failed");
            return Vec::new();
        }
    };
    let results = b
        .ext_host
        .eval_collection_filters(&inputs, CancellationToken::new())
        .await;
    results
        .into_iter()
        .map(|r| ExtCollection::new(r.ext_id, r.id, r.name, r.game_keys))
        .collect()
}

/// Retain games matching selected/excluded categories, `smart:`/`collection:`
/// search terms, and extension collections.
pub(crate) fn retain_collections_and_query_terms(
    games: &mut Vec<Arc<GameInfo>>,
    filter: &ViewFilter,
    library: &LibrarySnapshot,
    user: &UserData,
    categories: &CategoryIndex,
    ext_collections: &[ExtCollection],
) {
    retain_selected_collections(games, filter, user, categories, ext_collections);
    let left_out: Vec<&String> = filter
        .excluded_smart_categories
        .iter()
        .filter(|id| user.smart_categories.contains_key(*id))
        .collect();
    if !filter.excluded_categories.is_empty() || !left_out.is_empty() {
        games.retain(|g| {
            let id = g.id();
            !crate::filter::in_categories(&filter.excluded_categories, user, &id.key())
                && !left_out.iter().any(|s| categories.contains(s, &id))
        });
    }
    let parsed_query = irori_services::search::ParsedQuery::new(&filter.query);
    let terms = parsed_query.smart_ids(user);
    if !terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            terms
                .iter()
                .all(|any| any.iter().any(|s| categories.contains(s, &id)))
        });
    }
    let col_terms = parsed_query.collection_targets(user);
    let exc_col_terms = parsed_query.excluded_collection_targets(user);
    if !col_terms.is_empty() || !exc_col_terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            let mut copy_keys: Vec<String> = library
                .copies_of(&id)
                .iter()
                .map(irori_core::GameId::key)
                .collect();
            if copy_keys.is_empty() {
                copy_keys.push(id.key());
            }
            let in_target = |(smart_ids, manual_names): &(Vec<String>, Vec<String>)| {
                smart_ids.iter().any(|s| categories.contains(s, &id))
                    || manual_names.iter().any(|name| {
                        user.categories
                            .get(name)
                            .is_some_and(|set| copy_keys.iter().any(|k| set.contains(k)))
                    })
            };
            col_terms.iter().all(in_target) && !exc_col_terms.iter().any(in_target)
        });
    }
}

/// Update or append the category filter chip when extension collections are active.
pub(crate) fn append_ext_collection_chip(
    chips: &mut Vec<crate::chips::FilterChip>,
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) {
    if filter.ext_collections.is_empty() {
        return;
    }
    let names = category_names_with_ext(filter, user, ext);
    if names.is_empty() {
        return;
    }
    let heading = category_heading_with_ext(filter, user, ext);
    let label = if names.len() == 1 {
        irori_ui::i18n::t_args("library.filter.describe.category", &[("name", &heading)])
            .to_string()
    } else {
        irori_ui::i18n::t_args("library.filter.describe.categories", &[("names", &heading)])
            .to_string()
    };
    if let Some(existing) = chips
        .iter_mut()
        .find(|c| c.kind == crate::chips::FilterChipKind::Categories)
    {
        existing.label = label;
    } else {
        chips.push(crate::chips::FilterChip {
            kind: crate::chips::FilterChipKind::Categories,
            label,
        });
    }
}

/// Active toolbar filter chips including any selected extension collections.
pub(crate) fn toolbar_filter_chips(
    filter: &ViewFilter,
    active_tab: Option<&crate::views::TabKey>,
    user: &UserData,
    cx: &App,
) -> Vec<crate::chips::FilterChip> {
    let mut chips = crate::chips::active_filter_chips(filter, active_tab, user);
    append_ext_collection_chip(&mut chips, filter, user, &current(cx));
    chips
}

/// Retain games matching any selected manual, smart, or extension collection.
pub(crate) fn retain_selected_collections(
    games: &mut Vec<Arc<GameInfo>>,
    filter: &ViewFilter,
    user: &UserData,
    categories: &CategoryIndex,
    ext_collections: &[ExtCollection],
) {
    let smart: Vec<&String> = filter
        .smart_categories
        .iter()
        .filter(|id| user.smart_categories.contains_key(*id))
        .collect();
    let active_ext: Vec<&ExtCollection> = ext_collections
        .iter()
        .filter(|c| filter.ext_collections.contains(&c.key))
        .collect();
    if filter.categories.is_empty() && smart.is_empty() && active_ext.is_empty() {
        return;
    }
    games.retain(|g| {
        let id = g.id();
        let key = id.key();
        crate::filter::in_categories(&filter.categories, user, &key)
            || smart.iter().any(|s| categories.contains(s, &id))
            || active_ext.iter().any(|c| c.game_keys.contains(&key))
    });
}

/// Extension-aware inputs for [`crate::filter::apply_with_ext`].
pub(crate) struct ExtFilterCtx<'a> {
    pub stores: &'a [irori_core::Runner],
    pub library: &'a LibrarySnapshot,
    pub user: &'a UserData,
    pub categories: &'a CategoryIndex,
    pub updates: &'a HashSet<irori_core::GameId>,
    pub missing: &'a HashSet<irori_core::GameId>,
    pub achievements: &'a irori_services::AchievementIndex,
    pub prefixes: Option<&'a irori_services_prefixes::LibraryPrefixIndex>,
    pub ext_collections: &'a [ExtCollection],
}

/// Display names of manual, smart, and selected extension collections.
pub(crate) fn category_names_with_ext(
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) -> Vec<String> {
    let mut names = filter.category_names(user);
    names.extend(selected_names(&filter.ext_collections, ext));
    names
}

/// Heading for selected manual, smart, and extension collections.
pub(crate) fn category_heading_with_ext(
    filter: &ViewFilter,
    user: &UserData,
    ext: &[ExtCollection],
) -> String {
    let names = category_names_with_ext(filter, user, ext);
    match names.len() {
        0 => String::new(),
        1..=3 => names.join(&irori_ui::i18n::t("library.filter.list_separator")),
        n => irori_ui::i18n::t_args(
            "library.filter.category_count",
            &[("count", &n.to_string())],
        )
        .to_string(),
    }
}

/// Display names of selected extension collections present in `ext_collections`.
pub(crate) fn selected_names(
    selected: &BTreeSet<String>,
    ext_collections: &[ExtCollection],
) -> Vec<String> {
    if selected.is_empty() || ext_collections.is_empty() {
        return Vec::new();
    }
    ext_collections
        .iter()
        .filter(|c| selected.contains(&c.key))
        .map(|c| c.name.clone())
        .collect()
}

/// Observable GPUI cache of dynamic `collection.filter` extension collections.
pub struct ExtCollectionsModel {
    collections: Arc<Vec<ExtCollection>>,
    revision: u64,
    last_library_rev: Option<u64>,
    last_ext_state: (bool, Vec<String>),
    in_flight: Option<Task<()>>,
}

impl ExtCollectionsModel {
    pub fn collections(&self) -> Arc<Vec<ExtCollection>> {
        Arc::clone(&self.collections)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn refresh_if_needed(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<AppState>().is_none() || cx.try_global::<Models>().is_none() {
            return;
        }
        let b = backend(cx);
        let ext_state = (b.ext_host.is_suppressed(), b.ext_host.enabled_extensions());
        let (snapshot, user) = {
            let lib = models(cx).library.read(cx);
            (lib.snapshot.clone(), lib.user.clone())
        };
        let lib_rev = snapshot.revision;
        if self.last_library_rev == Some(lib_rev) && self.last_ext_state == ext_state {
            return;
        }
        self.last_library_rev = Some(lib_rev);
        self.last_ext_state = ext_state;

        if !has_eligible_extensions(&b) || snapshot.games.is_empty() {
            self.in_flight = None;
            if !self.collections.is_empty() {
                self.collections = Arc::default();
                self.revision = self.revision.wrapping_add(1);
                cx.notify();
            }
            return;
        }

        let task = run(cx, async move {
            Ok(evaluate_extension_collections(&b, &snapshot, &user).await)
        });
        self.in_flight = Some(cx.spawn(async move |this, cx| {
            let results = match task.await {
                Ok(list) => list,
                Err(err) => {
                    tracing::warn!(error = %err, "collection.filter refresh task failed");
                    Vec::new()
                }
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.in_flight = None;
                if *this.collections != results {
                    this.collections = Arc::new(results);
                    this.revision = this.revision.wrapping_add(1);
                    cx.notify();
                }
            }) {
                tracing::debug!("ext_collections UI update dropped: {err:#}");
            }
        }));
    }
}

struct ExtCollectionsGlobal {
    model: Entity<ExtCollectionsModel>,
    _subscriptions: Vec<Subscription>,
}

impl Global for ExtCollectionsGlobal {}

/// Install (once per app) and return the reactive [`ExtCollectionsModel`].
pub fn ensure(cx: &mut App) -> Entity<ExtCollectionsModel> {
    if let Some(existing) = cx.try_global::<ExtCollectionsGlobal>() {
        return existing.model.clone();
    }
    let model = cx.new(|cx| {
        let mut m = ExtCollectionsModel {
            collections: Arc::default(),
            revision: 0,
            last_library_rev: None,
            last_ext_state: (false, Vec::new()),
            in_flight: None,
        };
        m.refresh_if_needed(cx);
        m
    });
    let mut subs = Vec::new();
    if cx.try_global::<Models>().is_some() {
        let m_lib = model.clone();
        let lib_e = models(cx).library.clone();
        subs.push(cx.observe(&lib_e, move |_, cx| {
            m_lib.update(cx, |m, cx| m.refresh_if_needed(cx));
        }));
        let m_set = model.clone();
        let set_e = models(cx).settings.clone();
        subs.push(cx.observe(&set_e, move |_, cx| {
            m_set.update(cx, |m, cx| m.refresh_if_needed(cx));
        }));
    }
    cx.set_global(ExtCollectionsGlobal {
        model: model.clone(),
        _subscriptions: subs,
    });
    model
}

/// Current cached extension collections and their revision (O(1), non-blocking).
pub fn current_with_rev(cx: &App) -> (u64, Arc<Vec<ExtCollection>>) {
    cx.try_global::<ExtCollectionsGlobal>().map_or_else(
        || (0, Arc::default()),
        |g| {
            let m = g.model.read(cx);
            (m.revision(), m.collections())
        },
    )
}

/// Current cached extension collections (O(1), non-blocking).
pub fn current(cx: &App) -> Arc<Vec<ExtCollection>> {
    current_with_rev(cx).1
}

#[cfg(test)]
#[path = "ext_collections_tests.rs"]
mod tests;
