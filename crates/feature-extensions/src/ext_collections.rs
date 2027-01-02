//! Reactive cache and off-thread runner for `collection.filter` extension
//! collections. Evaluates enabled `library_read` extensions via
//! [`irori_ui::run`] whenever `Event::LibraryUpdated` bumps the library
//! snapshot revision, skipping immediately with zero spawns when suppressed
//! or no eligible extension is enabled.

use std::sync::Arc;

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
    !b.ext_host.is_suppressed()
        && b.ext_host
            .enabled_manifests()
            .iter()
            .any(|m| m.permissions.library_read)
}

fn build_inputs(snapshot: &LibrarySnapshot, user: &UserData) -> Vec<CollectionFilterInput> {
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
            CollectionFilterInput {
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
    let inputs = build_inputs(snapshot, user);
    let results = b
        .ext_host
        .eval_collection_filters(&inputs, CancellationToken::new())
        .await;
    results
        .into_iter()
        .map(|r| ExtCollection::new(r.ext_id, r.id, r.name, r.game_keys))
        .collect()
}

struct ExtCollectionsDriver {
    state: Entity<ExtCollectionsState>,
    last_library_rev: Option<u64>,
    last_ext_state: (bool, Vec<String>),
    in_flight: Option<Task<()>>,
}

impl ExtCollectionsDriver {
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
            self.state.update(cx, |s, cx| {
                if !s.collections.is_empty() {
                    s.collections = Arc::default();
                    s.revision = s.revision.wrapping_add(1);
                    cx.notify();
                }
            });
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
            last_ext_state: (false, Vec::new()),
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
