#![cfg(test)]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use irori_core::{Event, EventBus, GameInfo, Paths, Runner};
use irori_services_userdata::library::{
    EnrichmentMap, GameEnrichment, LibrarySnapshot, enrichment,
};
use irori_services_userdata::{SettingsService, UserDataService, copies};
use irori_settings_schema::{DynStore, SettingsFn};
use parking_lot::RwLock;

use crate::{MetadataDeps, MetadataService};

pub(crate) fn isolate_paths() {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().expect("tempdir"));
    let _ = Paths::init(Paths::under(dir.path()));
}

static TEST_REV: AtomicU64 = AtomicU64::new(0);

impl MetadataService {
    pub(crate) fn start_for_tests(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
    ) -> anyhow::Result<Self> {
        Self::start_test_instance(make_stores, true)
    }

    pub(crate) fn start_headless(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
    ) -> anyhow::Result<Self> {
        Self::start_test_instance(make_stores, true)
    }

    fn start_test_instance(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
        isolated: bool,
    ) -> anyhow::Result<Self> {
        isolate_paths();
        let rt: &'static tokio::runtime::Runtime = Box::leak(Box::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
        ));
        let _guard = rt.enter();
        let bus = EventBus::new();
        let settings = Arc::new(SettingsService::load(bus.clone(), Arc::new(|_, _, _| None)));
        settings.update_app(|s| *s = irori_settings_schema::AppSettings::default());
        let settings_fn: SettingsFn = {
            let settings = settings.clone();
            Arc::new(move || settings.app())
        };
        let ext_host = Arc::new(irori_extensions::ExtHostManager::for_paths(Paths::get()));
        let stores: BTreeMap<Runner, DynStore> = make_stores(bus.clone(), settings_fn)
            .into_iter()
            .map(|s| (s.runner(), s))
            .collect();
        let userdata = Arc::new(UserDataService::load(bus.clone()));
        let stores = Arc::new(RwLock::new(stores));
        let library = Arc::new(RwLock::new(Arc::new(LibrarySnapshot::default())));
        let online = Arc::new(AtomicBool::new(true));
        let stores_ready = Arc::new(AtomicBool::new(true));
        let svc = MetadataService::load(MetadataDeps {
            rt,
            bus: bus.clone(),
            settings,
            userdata,
            stores,
            library,
            online,
            stores_ready,
            isolated,
            ext_host,
        });
        let weak = Arc::downgrade(&svc.0);
        svc.set_rebuild_callback(Arc::new(move || {
            if let Some(inner) = weak.upgrade() {
                MetadataService(inner).rebuild_test_library();
            }
        }));
        svc.rebuild_test_library();
        Ok(svc)
    }

    pub(crate) fn rebuild_test_library(&self) {
        let user = self.userdata.snapshot();
        let store_facts = self.store_facts.read();
        let facts = self.facts.read();
        let mut enrichment_map: EnrichmentMap = Vec::new();
        let games: Vec<Arc<GameInfo>> = self
            .stores
            .read()
            .values()
            .flat_map(|s| s.games())
            .filter(|g| !g.is_dlc)
            .map(|g| {
                let key = g.key_str();
                let ov = user.overrides.get(key.as_str());
                let cleared = ov.map(|o| &o.cleared_art);
                let mut owned = store_facts
                    .would_fill_gaps(key.as_str(), g.as_ref(), cleared)
                    .then(|| {
                        let mut c = (*g).clone();
                        store_facts.apply_gaps(key.as_str(), &mut c, cleared);
                        c
                    });
                if !user.field_rules.is_empty()
                    && user
                        .field_rules
                        .would_apply(owned.as_ref().unwrap_or(g.as_ref()))
                {
                    user.field_rules
                        .apply(owned.get_or_insert_with(|| (*g).clone()));
                }
                if let Some(o) = ov {
                    let c = owned.get_or_insert_with(|| (*g).clone());
                    if let Some(t) = &o.title
                        && *t != c.title
                    {
                        c.alt_titles
                            .push(std::mem::replace(&mut c.title, t.clone()));
                    }
                    if let Some(v) = &o.art_cover {
                        c.art_cover = Some(v.clone());
                    }
                    if let Some(v) = &o.art_background {
                        c.art_background = Some(v.clone());
                    }
                    if let Some(v) = &o.art_logo {
                        c.art_logo = Some(v.clone());
                    }
                    if let Some(v) = &o.art_icon {
                        c.art_icon = Some(v.clone());
                    }
                    if let Some(v) = &o.art_square {
                        c.art_square = Some(v.clone());
                    }
                    if let Some(v) = &o.art_wide {
                        c.art_wide = Some(v.clone());
                    }
                    o.apply_metadata(c);
                }
                let final_game = match owned {
                    Some(c) => Arc::new(c),
                    None => g,
                };
                let mut overlay = GameEnrichment::default();
                let steam_app = self
                    .steam_links
                    .read()
                    .linked_with_key(key.as_str(), &final_game)
                    .app_id();
                facts.apply_enrichment(key.as_str(), &final_game, steam_app, &mut overlay);
                store_facts.apply_enrichment(key.as_str(), &final_game, &mut overlay);
                if !overlay.is_empty() {
                    enrichment::insert_enrichment(
                        &mut enrichment_map,
                        final_game.runner_ref(),
                        &final_game.app_name,
                        overlay,
                    );
                }
                final_game
            })
            .collect();
        let grouped = copies::group_with_enrichment(
            games,
            &user,
            true,
            &[],
            &std::collections::HashSet::new(),
            &enrichment_map,
        );
        let rev = TEST_REV.fetch_add(1, Ordering::Relaxed) + 1;
        let snap = Arc::new(LibrarySnapshot::with_enrichment(
            rev,
            grouped,
            HashMap::new(),
            enrichment_map,
        ));
        *self.library.write() = snap;
        self.bus.emit(Event::LibraryUpdated(rev));
    }

    pub(crate) fn runtime(&self) -> &'static tokio::runtime::Runtime {
        self.rt
    }

    pub(crate) async fn wait_until_stores_ready(&self, _timeout: std::time::Duration) -> bool {
        true
    }
}

#[test]
fn screenscraper_knows_systems_by_iroris_ids() {
    for (system, id) in [
        ("lynx", 28),
        ("jaguar", 27),
        ("coleco", 48),
        ("vsmile", 120),
    ] {
        assert!(irori_engines::systems::get(system).is_some(), "{system}");
        assert_eq!(irori_extras::screenscraper::system_id(system), Some(id));
    }
}
