//! Reactive cache and off-thread runner for `collection.filter` extension
//! collections. Evaluates enabled `library_read` extensions via
//! [`irori_ui::run`] whenever `Event::LibraryUpdated` bumps the library
//! snapshot revision, skipping immediately with zero spawns when suppressed
//! or no eligible extension is enabled.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Weak};

use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Task};
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::CollectionFilterInput;
use irori_services::{Backend, LibrarySnapshot, UserData};
use irori_ui::ext_collections::{ExtCollection, ExtCollectionsState};
use irori_ui::state::AppState;
use irori_ui::{Models, backend, models, run};

/// Whether `b.ext_host` has any enabled extension eligible for `collection.filter`
/// (`library_read` permission and not suppressed).
pub fn has_eligible_extensions(b: &Backend) -> bool {
    b.ext_host.has_collection_filters()
}

fn build_inputs(snapshot: &LibrarySnapshot, user: &UserData) -> Vec<CollectionFilterInput> {
    snapshot
        .games
        .iter()
        .filter(|g| {
            !g.store_hidden && (user.hidden.is_empty() || !user.hidden.contains(&g.id().key()))
        })
        .map(|g| {
            let id = g.id();
            let key = id.key();
            let overrides = user.overrides.get(&key);
            let playtime_mins = user.playtime.get(&key).map_or(0, |p| p.total_minutes);
            let tags = snapshot
                .store_tags(g)
                .iter()
                .map(|t| t.to_string())
                .collect();
            CollectionFilterInput {
                runner: id.runner.id().to_owned(),
                app_name: id.app_name.to_string(),
                title: overrides
                    .and_then(|o| o.title.as_ref())
                    .unwrap_or(&g.title)
                    .clone(),
                genres: overrides
                    .and_then(|o| o.genres.as_ref())
                    .unwrap_or(&g.genres)
                    .clone(),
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
    let inputs = build_inputs(snapshot, user);
    evaluate_inputs(b, &inputs, CancellationToken::new()).await
}

fn input_revision(inputs: &[CollectionFilterInput], extension_revision: u64) -> u64 {
    let mut hash = DefaultHasher::new();
    extension_revision.hash(&mut hash);
    inputs.hash(&mut hash);
    hash.finish()
}

async fn evaluate_inputs(
    b: &Backend,
    inputs: &[CollectionFilterInput],
    cancel: CancellationToken,
) -> Vec<ExtCollection> {
    let results = b.ext_host.eval_collection_filters(inputs, cancel).await;
    results
        .into_iter()
        .map(|r| {
            let thumbnails = r.game_keys.iter().take(8).cloned().collect();
            let ranks = if r.ranked || r.sort_only {
                r.game_keys
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(i, k)| (k, i))
                    .collect()
            } else {
                Default::default()
            };
            let mut collection = ExtCollection::new(r.ext_id, r.id, r.name, r.game_keys);
            collection.thumbnails = thumbnails;
            collection.public = r.public;
            let display = |v: serde_json::Value| match v {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            };
            collection.value = r.value.map(display);
            collection.values = r.values.into_iter().map(|(k, v)| (k, display(v))).collect();
            collection.ranks = ranks;
            collection.sort_only = r.sort_only;
            collection.series = r.series;
            collection.metric = r.metric;
            collection.caption = r.caption;
            collection
        })
        .collect()
}

struct ExtCollectionsDriver {
    state: Entity<ExtCollectionsState>,
    last_library_rev: Option<u64>,
    last_ext_state: u64,
    last_user: Weak<UserData>,
    last_snapshot: Weak<LibrarySnapshot>,
    last_result: Option<u64>,
    generation: u64,
    in_flight: Option<Task<()>>,
}

impl ExtCollectionsDriver {
    fn refresh_if_needed(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<AppState>().is_none() || cx.try_global::<Models>().is_none() {
            return;
        }
        let b = backend(cx);
        let ext_state = b.ext_host.extension_revision();
        let (snapshot, user) = {
            let lib = models(cx).library.read(cx);
            (lib.snapshot.clone(), lib.user.clone())
        };
        let lib_rev = snapshot.revision;
        if self.last_library_rev == Some(lib_rev)
            && self.last_ext_state == ext_state
            && self.last_user.ptr_eq(&Arc::downgrade(&user))
            && self.last_snapshot.ptr_eq(&Arc::downgrade(&snapshot))
        {
            return;
        }
        self.last_library_rev = Some(lib_rev);
        self.last_ext_state = ext_state;
        self.last_user = Arc::downgrade(&user);
        self.last_snapshot = Arc::downgrade(&snapshot);
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;

        if !has_eligible_extensions(&b) || snapshot.games.is_empty() {
            self.last_result = None;
            self.in_flight = None;
            self.state.update(cx, |s, cx| {
                if !s.collections.is_empty() {
                    s.collections = Arc::default();
                    s.revision = s.revision.wrapping_add(1);
                    cx.notify();
                }
            });
            return;
        }

        let previous = self.last_result;
        let cancel = CancellationToken::new();
        let guard = cancel.clone().drop_guard();
        let task = run(cx, async move {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            let inputs = build_inputs(&snapshot, &user);
            let revision = input_revision(&inputs, ext_state);
            if previous == Some(revision) || cancel.is_cancelled() {
                return Ok(None);
            }
            let results = evaluate_inputs(&b, &inputs, cancel).await;
            Ok(Some((revision, results)))
        });
        self.in_flight = Some(cx.spawn(async move |this, cx| {
            let _cancel_on_replace = guard;
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.in_flight = None;
                let (revision, results) = match result {
                    Ok(Some(batch)) => batch,
                    Ok(None) => return,
                    Err(err) => {
                        tracing::warn!(error = %err, "collection.filter refresh task failed");
                        this.last_library_rev = None;
                        return;
                    }
                };
                this.last_result = Some(revision);
                this.state.update(cx, |s, cx| {
                    if *s.collections != results {
                        s.collections = Arc::new(results);
                        s.revision = s.revision.wrapping_add(1);
                        cx.notify();
                    }
                });
            }) {
                tracing::debug!("ext_collections UI update dropped: {err:#}");
            }
        }));
    }
}

struct ExtCollectionsGlobal {
    state: Entity<ExtCollectionsState>,
    _driver: Entity<ExtCollectionsDriver>,
    _subscriptions: Vec<Subscription>,
}

impl Global for ExtCollectionsGlobal {}

/// Install (once per app) and return the observable [`ExtCollectionsState`].
pub fn ensure(cx: &mut App) -> Entity<ExtCollectionsState> {
    if let Some(existing) = cx.try_global::<ExtCollectionsGlobal>() {
        return existing.state.clone();
    }
    let state = cx.new(|_| ExtCollectionsState::default());
    let state_for_driver = state.clone();
    let driver = cx.new(|cx| {
        let mut d = ExtCollectionsDriver {
            state: state_for_driver,
            last_library_rev: None,
            last_ext_state: 0,
            last_user: Weak::new(),
            last_snapshot: Weak::new(),
            last_result: None,
            generation: 0,
            in_flight: None,
        };
        d.refresh_if_needed(cx);
        d
    });
    let mut subs = Vec::new();
    if cx.try_global::<Models>().is_some() {
        let d_lib = driver.clone();
        let lib_e = models(cx).library.clone();
        subs.push(cx.observe(&lib_e, move |_, cx| {
            d_lib.update(cx, |d, cx| d.refresh_if_needed(cx));
        }));
        let d_set = driver.clone();
        let set_e = models(cx).settings.clone();
        subs.push(cx.observe(&set_e, move |_, cx| {
            d_set.update(cx, |d, cx| d.refresh_if_needed(cx));
        }));
    }
    cx.set_global(ExtCollectionsGlobal {
        state: state.clone(),
        _driver: driver,
        _subscriptions: subs,
    });
    state
}

pub(crate) fn sync_registered_extensions(cx: &mut App) {
    if let Some(driver) = cx
        .try_global::<ExtCollectionsGlobal>()
        .map(|global| global._driver.clone())
    {
        driver.update(cx, |driver, cx| driver.refresh_if_needed(cx));
    }
}

pub(crate) fn retry(cx: &mut App) {
    if let Some(driver) = cx
        .try_global::<ExtCollectionsGlobal>()
        .map(|g| g._driver.clone())
    {
        driver.update(cx, |d, cx| {
            d.last_library_rev = None;
            d.last_result = None;
            d.refresh_if_needed(cx);
        });
    }
}

/// Current cached extension collections and their revision (O(1), non-blocking).
pub fn current_with_rev(cx: &App) -> (u64, Arc<Vec<ExtCollection>>) {
    cx.try_global::<ExtCollectionsGlobal>().map_or_else(
        || (0, Arc::default()),
        |g| {
            let s = g.state.read(cx);
            (s.revision, Arc::clone(&s.collections))
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, OnceLock};

    use gpui_kit::TestAppContext;
    use irori_core::{GameInfo, Paths, Runner};

    use super::*;

    fn sample_library() -> LibrarySnapshot {
        let games = vec![Arc::new(GameInfo {
            runner: Some(Runner::Steam),
            app_name: "620".into(),
            title: "Portal 2".into(),
            is_installed: true,
            ..Default::default()
        })];
        LibrarySnapshot::new(
            7,
            irori_services::copies::Grouped {
                entries: games,
                ..Default::default()
            },
            HashMap::new(),
        )
    }

    #[test]
    fn only_collection_inputs_and_extensions_change_the_result_key() {
        let mut library = sample_library();
        let mut user = UserData::default();
        let key = library.games[0].id().key();
        let before = input_revision(&build_inputs(&library, &user), 1);
        user.favourites.insert(key.clone());
        assert_eq!(input_revision(&build_inputs(&library, &user), 1), before);
        Arc::make_mut(&mut library.games[0])
            .store_tags
            .push("Puzzle".into());
        let tagged = input_revision(&build_inputs(&library, &user), 1);
        assert_ne!(tagged, before);
        user.overrides.entry(key).or_default().genres = Some(vec!["Co-op".into()]);
        let edited = build_inputs(&library, &user);
        assert_ne!(input_revision(&edited, 1), tagged);
        assert_ne!(input_revision(&edited, 1), input_revision(&edited, 2));
    }

    #[test]
    fn hidden_titles_never_enter_a_collection_payload() {
        let mut library = sample_library();
        let mut user = UserData::default();
        user.hidden.insert(library.games[0].id().key());
        assert!(build_inputs(&library, &user).is_empty());
        user.hidden.clear();
        Arc::make_mut(&mut library.games[0]).store_hidden = true;
        assert!(build_inputs(&library, &user).is_empty());
    }

    #[gpui_kit::test]
    async fn evaluate_extension_collections_skips_with_zero_spawns_when_empty_or_suppressed(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        static TEST_ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
        let root = TEST_ROOT.get_or_init(|| {
            let dir = std::env::temp_dir()
                .join(format!("irori-ext-colls-ui-test-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            dir
        });
        let _ = Paths::init(Paths::under(root));

        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        let lib = sample_library();
        let user = UserData::default();

        assert!(!has_eligible_extensions(&backend));
        let out = evaluate_extension_collections(&backend, &lib, &user).await;
        assert!(out.is_empty());
        assert_eq!(backend.ext_host.active_worker_count(), 0);

        backend.ext_host.set_suppressed(true);
        assert!(!has_eligible_extensions(&backend));
        let out = evaluate_extension_collections(&backend, &lib, &user).await;
        assert!(out.is_empty());
        assert_eq!(backend.ext_host.active_worker_count(), 0);
    }
}
