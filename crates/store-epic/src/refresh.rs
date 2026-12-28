//! Library refresh and installed-build change detection for [`EpicStore`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{Event, Runner};
use irori_epic_api::library::GameRecord;
use irori_epic_api::{Asset, Client, Session};

use super::{EpicStore, state};

/// Compact 128-bit digest of the sync-relevant parts of `library.json`
/// (`app_name`, per-platform [`Asset`] entries including `build_version` and
/// `sidecar_rvn`, and third-party apps without builds).
///
/// Only populated when every cached record has non-empty metadata, no duplicate
/// `app_name`, no Unreal Engine (`namespace == "ue"`) assets, and an up-to-date
/// `sidecar` matching its Windows `sidecar_rvn`. Any violation yields `None` so
/// the next refresh falls back to loading `library.json` and running full sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyncFingerprint {
    count: usize,
    hi: u64,
    lo: u64,
}

struct Digest {
    hi: u64,
    lo: u64,
}

impl Digest {
    fn new() -> Self {
        Self {
            hi: 0xcbf2_9ce4_8422_2325,
            lo: 0x6c62_272e_07bb_0142,
        }
    }

    fn feed_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hi ^= u64::from(b);
            self.hi = self.hi.wrapping_mul(0x0100_0000_01b3);
            self.lo = self.lo.wrapping_mul(0x9e37_79b1_85eb_ca87);
            self.lo ^= u64::from(b).wrapping_add(0x517c_c1b7_2722_0a95);
        }
    }

    fn feed_u64(&mut self, value: u64) {
        self.feed_bytes(&value.to_le_bytes());
    }

    fn feed_str(&mut self, s: &str) {
        self.feed_u64(s.len() as u64);
        self.feed_bytes(s.as_bytes());
    }

    fn feed_entry(&mut self, app_name: &str, infos: &BTreeMap<String, Asset>) {
        self.feed_str(app_name);
        self.feed_u64(infos.len() as u64);
        for (platform, asset) in infos {
            self.feed_str(platform);
            self.feed_str(&asset.app_name);
            self.feed_str(&asset.asset_id);
            self.feed_str(&asset.build_version);
            self.feed_str(&asset.catalog_item_id);
            self.feed_str(&asset.label_name);
            self.feed_str(&asset.namespace);
            self.feed_u64(asset.sidecar_rvn);
        }
    }

    fn finish(self, count: usize) -> SyncFingerprint {
        SyncFingerprint {
            count,
            hi: self.hi,
            lo: self.lo,
        }
    }
}

impl SyncFingerprint {
    pub(super) fn from_records<'a>(
        records: impl IntoIterator<Item = &'a GameRecord>,
    ) -> Option<Self> {
        let mut sorted: Vec<&'a GameRecord> = records.into_iter().collect();
        sorted.sort_by(|a, b| a.app_name.cmp(&b.app_name));
        let mut prev_app: Option<&str> = None;
        let mut digest = Digest::new();
        for rec in &sorted {
            if prev_app == Some(rec.app_name.as_str()) {
                return None;
            }
            prev_app = Some(rec.app_name.as_str());
            if rec.metadata.is_empty() {
                return None;
            }
            if rec.asset_infos.values().any(|a| a.namespace == "ue") {
                return None;
            }
            let windows_rvn = rec.asset_infos.get("Windows").map_or(0, |a| a.sidecar_rvn);
            if windows_rvn > 0 && rec.sidecar.as_ref().map(|s| s.rev) != Some(windows_rvn) {
                return None;
            }
            digest.feed_entry(&rec.app_name, &rec.asset_infos);
        }
        Some(digest.finish(sorted.len()))
    }
}

/// Fetch live asset lists and third-party library items from Epic and compute
/// the same [`SyncFingerprint`] that `irori_epic_api::library::sync` would
/// observe if `library.json` were loaded.
async fn fetch_live_fingerprint(
    client: &Client,
    session: &Session,
    platforms: &BTreeSet<String>,
) -> Result<SyncFingerprint> {
    let mut entries: BTreeMap<String, BTreeMap<String, Asset>> = BTreeMap::new();
    for platform in platforms {
        for asset in client.assets(session, platform).await? {
            entries
                .entry(asset.app_name.clone())
                .or_default()
                .insert(platform.clone(), asset);
        }
    }
    entries.retain(|_, infos| !infos.values().any(|a| a.namespace == "ue"));
    for item in client.library_items(session).await? {
        if item.namespace == "ue" || item.sandbox_type == "PRIVATE" {
            continue;
        }
        let Some(app) = item.app_name else {
            continue;
        };
        if app == "1" || entries.contains_key(&app) {
            continue;
        }
        entries.insert(app, BTreeMap::new());
    }
    let mut digest = Digest::new();
    for (app, infos) in &entries {
        digest.feed_entry(app, infos);
    }
    Ok(digest.finish(entries.len()))
}

impl EpicStore {
    /// Load all persisted [`GameRecord`] entries from `library.json` on demand.
    pub(crate) async fn load_records(&self) -> Vec<GameRecord> {
        if self.user.read().is_none() {
            return Vec::new();
        }
        let layout = self.layout.clone();
        Self::blocking(move || state::read_library(&layout))
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn record(&self, app: &str) -> Option<Arc<GameRecord>> {
        if self.user.read().is_none() {
            return None;
        }
        let layout = self.layout.clone();
        let target = app.to_string();
        Self::blocking(move || {
            state::read_library(&layout)
                .into_iter()
                .find(|r| r.app_name == target)
                .map(Arc::new)
        })
        .await
        .ok()
        .flatten()
    }

    pub(crate) async fn require_record(&self, app: &str) -> Result<Arc<GameRecord>> {
        self.record(app)
            .await
            .with_context(|| format!("{app} is not in your Epic Games library"))
    }

    /// Records of the DLCs of `game`, loaded from `library.json` on demand.
    pub(crate) async fn dlc_records(&self, game: &GameRecord) -> Vec<Arc<GameRecord>> {
        let id = game.catalog_item_id().to_string();
        if id.is_empty() || self.user.read().is_none() {
            return Vec::new();
        }
        let layout = self.layout.clone();
        Self::blocking(move || {
            state::read_library(&layout)
                .into_iter()
                .filter(|r| r.main_game_id() == Some(id.as_str()))
                .map(Arc::new)
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Check whether any installed, unpinned Epic game has a different build
    /// version on Epic's servers than the one currently cached in `state.records`.
    pub(super) async fn installed_builds_changed(
        &self,
        platforms: &BTreeSet<String>,
    ) -> Result<bool> {
        let session = self.session().await?;
        let client = self.client().await?;
        let known: HashMap<String, HashMap<String, Option<String>>> = {
            let state = self.state.read();
            let mut by_platform: HashMap<String, HashMap<String, Option<String>>> = HashMap::new();
            for g in state
                .installed
                .values()
                .filter(|g| !g.third_party && !g.pinned_version)
            {
                let plat = g.platform_arg().to_string();
                let ver = state.version(&g.app_name, &plat).map(str::to_string);
                by_platform
                    .entry(plat)
                    .or_default()
                    .insert(g.app_name.clone(), ver);
            }
            by_platform
        };
        for platform in platforms {
            let Some(by_app) = known.get(platform) else {
                continue;
            };
            for asset in client.assets(&session, platform).await? {
                if let Some(known_ver) = by_app.get(&asset.app_name)
                    && known_ver.as_deref() != Some(asset.build_version.as_str())
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Refresh the Epic library, EGL state, and offline playtime.
    pub(super) async fn refresh_library(&self, full: bool) -> Result<()> {
        if self.user.read().is_none() {
            return Ok(());
        }
        if full {
            self.install_info.clear().await;
            self.extra_info.clear().await;
        }
        if self.epic_service_offline().await {
            tracing::warn!("Epic is offline right now, cannot refresh game list");
            return Ok(());
        }
        let changed = {
            let _guard = self.list_lock.lock().await;
            let session = self.session().await?;
            let client = self.client().await?;
            let mut platforms: BTreeSet<String> = {
                let state = self.state.read();
                state
                    .installed
                    .values()
                    .filter(|g| !g.third_party)
                    .map(|g| g.platform_arg().to_string())
                    .collect()
            };
            platforms.insert("Windows".into());
            if cfg!(target_os = "macos") {
                platforms.insert("Mac".into());
            }
            let cached_fp = (!full)
                .then(|| self.state.read().sync_fingerprint)
                .flatten();
            let library_exists = tokio::fs::try_exists(self.layout.library_json())
                .await
                .unwrap_or(false);
            let fast_unchanged = if let Some(expected) = cached_fp
                && library_exists
            {
                let live = fetch_live_fingerprint(&client, &session, &platforms)
                    .await
                    .context("Refreshing the Epic library failed")?;
                live == expected
            } else {
                false
            };

            if fast_unchanged {
                tracing::info!(
                    "Epic library: {} apps (unchanged)",
                    cached_fp.map_or(0, |fp| fp.count)
                );
                false
            } else {
                let known: HashMap<String, Arc<GameRecord>> = self
                    .load_records()
                    .await
                    .into_iter()
                    .map(|r| (r.app_name.clone(), Arc::new(r)))
                    .collect();
                let list =
                    irori_epic_api::library::sync(&client, &session, &platforms, &known, full)
                        .await
                        .context("Refreshing the Epic library failed")?;
                tracing::info!("Epic library: {} apps", list.len());
                let unchanged = list.len() == known.len()
                    && list.iter().all(|r| {
                        known
                            .get(&r.app_name)
                            .is_some_and(|old| Arc::ptr_eq(old, r) || old.as_ref() == r.as_ref())
                    });
                let needs_write = !unchanged || !library_exists;
                if needs_write {
                    let layout = self.layout.clone();
                    let saved = list.clone();
                    Self::blocking(move || state::write_library(&layout, &saved)).await??;
                }
                if !unchanged {
                    let mut state = self.state.write();
                    state.recompose_from(list.iter().map(Arc::as_ref));
                }
                !unchanged
            }
        };
        if let Some(prefix) = self.egl_prefix()
            && let Err(e) = self.egl_sync_with(&prefix).await
        {
            tracing::warn!("Epic Games Launcher sync: {e:#}");
        }
        if let Err(e) = self.adopt_egl_updates().await {
            tracing::warn!("reading builds the Epic Games Launcher installed: {e:#}");
        }
        // Sessions played offline go up once Epic is reachable again.
        self.flush_playtime().await;
        if changed {
            self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    use irori_core::{EventBus, Store as _};
    use irori_depot::test_server::{Resp, TestServer};
    use irori_epic_api::egl::{self, EglItem, ExportInfo};
    use irori_epic_api::{Endpoints, Manifest};
    use irori_settings_schema::AppSettings;
    use parking_lot::Mutex;
    use serde_json::json;

    use super::*;
    use crate::egl_sync;
    use crate::state::Layout;

    struct MockConfig {
        sidecar_rvn: AtomicU64,
        sidecar_fail: AtomicBool,
        include_extra_tp: AtomicBool,
        include_second_game: AtomicBool,
        catalog_hits: AtomicUsize,
        manifest_hits: AtomicUsize,
    }

    impl MockConfig {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                sidecar_rvn: AtomicU64::new(1),
                sidecar_fail: AtomicBool::new(false),
                include_extra_tp: AtomicBool::new(false),
                include_second_game: AtomicBool::new(false),
                catalog_hits: AtomicUsize::new(0),
                manifest_hits: AtomicUsize::new(0),
            })
        }
    }

    struct RefreshFixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        _server: TestServer,
        cfg: Arc<MockConfig>,
        settings: Arc<Mutex<AppSettings>>,
        store: Arc<EpicStore>,
    }

    impl RefreshFixture {
        async fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            let cfg = MockConfig::new();
            let c = cfg.clone();
            let server = TestServer::start(move |req| {
                let p = req.path.as_str();
                if p == "/account/api/oauth/token" {
                    return Resp::json(json!({
                        "access_token": "AT", "expires_in": 7200, "refresh_token": "RT",
                        "account_id": "acc", "displayName": "Player"
                    }));
                }
                if p.starts_with("/launcher/api/public/assets/Mac") {
                    return Resp::json(json!([]));
                }
                if p.starts_with("/launcher/api/public/assets/Windows") {
                    let rvn = c.sidecar_rvn.load(Ordering::SeqCst);
                    let mut assets = vec![json!({
                        "appName": "Alpha",
                        "assetId": "a1",
                        "buildVersion": "1.0",
                        "catalogItemId": "cat-alpha",
                        "labelName": "Live-Windows",
                        "namespace": "ns1",
                        "metadata": {"installationPoolId": "p1"},
                        "sidecarRvn": rvn
                    })];
                    if c.include_second_game.load(Ordering::SeqCst) {
                        assets.push(json!({
                            "appName": "Beta",
                            "assetId": "b1",
                            "buildVersion": "2.0",
                            "catalogItemId": "cat-beta",
                            "labelName": "Live-Windows",
                            "namespace": "ns2"
                        }));
                    }
                    return Resp::json(json!(assets));
                }
                if p.starts_with("/catalog/api/shared/namespace/ns1/bulk/items") {
                    c.catalog_hits.fetch_add(1, Ordering::SeqCst);
                    return Resp::json(json!({
                        "cat-alpha": {
                            "id": "cat-alpha", "namespace": "ns1", "title": "Alpha Game",
                            "releaseInfo": [{"appId": "Alpha", "platform": ["Windows"]}]
                        }
                    }));
                }
                if p.starts_with("/catalog/api/shared/namespace/ns2/bulk/items") {
                    c.catalog_hits.fetch_add(1, Ordering::SeqCst);
                    return Resp::json(json!({
                        "cat-beta": {
                            "id": "cat-beta", "namespace": "ns2", "title": "Beta Game",
                            "releaseInfo": [{"appId": "Beta", "platform": ["Windows"]}]
                        }
                    }));
                }
                if p.starts_with("/catalog/api/shared/namespace/tp/bulk/items") {
                    c.catalog_hits.fetch_add(1, Ordering::SeqCst);
                    return Resp::json(json!({
                        "cat-tp": {
                            "id": "cat-tp", "namespace": "tp", "title": "EA Partner Game",
                            "releaseInfo": [{"appId": "ThirdPartyApp", "platform": ["Windows"]}],
                            "customAttributes": {
                                "ThirdPartyManagedApp": {"type": "STRING", "value": "EA app"}
                            }
                        }
                    }));
                }
                if p.starts_with("/launcher/api/public/assets/v2/platform/Windows/namespace/ns1") {
                    c.manifest_hits.fetch_add(1, Ordering::SeqCst);
                    if c.sidecar_fail.load(Ordering::SeqCst) {
                        return Resp::status(500);
                    }
                    let rvn = c.sidecar_rvn.load(Ordering::SeqCst);
                    return Resp::json(json!({
                        "elements": [{
                            "appName": "Alpha",
                            "labelName": "Live-Windows",
                            "buildVersion": "1.0",
                            "hash": "deadbeef",
                            "manifests": [],
                            "sidecar": {
                                "config": format!("{{\"deploymentId\":\"dep-{rvn}\"}}"),
                                "rvn": rvn
                            }
                        }]
                    }));
                }
                if p.starts_with("/library/api/public/items") {
                    let mut recs = Vec::new();
                    if c.include_extra_tp.load(Ordering::SeqCst) {
                        recs.push(json!({
                            "appName": "ThirdPartyApp",
                            "namespace": "tp",
                            "catalogItemId": "cat-tp",
                            "sandboxType": "PUBLIC"
                        }));
                    }
                    return Resp::json(json!({"records": recs, "responseMetadata": {}}));
                }
                if p.starts_with("/api/v2/status") {
                    return Resp::json(json!({"status": {"indicator": "none"}}));
                }
                Resp::status(404)
            });

            let u = server.url("");
            let endpoints = Endpoints {
                oauth: u.clone(),
                launcher: u.clone(),
                launcher2: u.clone(),
                entitlements: u.clone(),
                catalog: u.clone(),
                ecommerce: u.clone(),
                datastorage: u.clone(),
                library: u.clone(),
                artifact_delivery: u,
            };
            let settings = Arc::new(Mutex::new(AppSettings::default()));
            let s = settings.clone();
            let store = EpicStore::with_layout(
                EventBus::new(),
                Arc::new(move || Arc::new(s.lock().clone())),
                Layout {
                    config: root.join("config"),
                    cache: root.join("cache"),
                    tools: root.join("tools"),
                },
                endpoints,
            );
            *store.service_status.lock() = Some((std::time::Instant::now(), false));
            store.overrides.set("versionInfo", &json!({})).await;
            store.init().await.unwrap();
            store
                .login("0123456789abcdef0123456789abcdef")
                .await
                .unwrap();
            Self {
                _dir: dir,
                root,
                _server: server,
                cfg,
                settings,
                store,
            }
        }
    }

    #[tokio::test]
    async fn incremental_refresh_skips_library_reload_when_unchanged() {
        let fx = RefreshFixture::start().await;
        fx.store.refresh(false).await.unwrap();
        assert_eq!(fx.store.games().len(), 1);
        assert_eq!(fx.cfg.catalog_hits.load(Ordering::SeqCst), 1);

        // Overwrite library.json with sentinel invalid JSON: if load_records()
        // were called, read_library would return empty and sync() would re-fetch
        // catalog_item and rewrite library.json.
        let lib_path = fx.root.join("config/library.json");
        let saved = std::fs::read(&lib_path).unwrap();
        std::fs::write(&lib_path, b"not-json-sentinel").unwrap();

        fx.store.refresh(false).await.unwrap();
        assert_eq!(
            fx.cfg.catalog_hits.load(Ordering::SeqCst),
            1,
            "unchanged incremental refresh must skip load_records() and catalog fetch"
        );
        assert_eq!(
            std::fs::read(&lib_path).unwrap(),
            b"not-json-sentinel",
            "unchanged incremental refresh must not touch library.json"
        );
        assert!(fx.store.game("Alpha").is_some());

        // Restoring valid library.json and forcing full=true still reloads.
        std::fs::write(&lib_path, &saved).unwrap();
        fx.store.refresh(true).await.unwrap();
        assert_eq!(fx.cfg.catalog_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn incremental_refresh_reloads_on_sidecar_rvn_change_or_missing_sidecar() {
        let fx = RefreshFixture::start().await;
        // First sync fails manifest_info so sidecar is missing despite sidecar_rvn=1.
        fx.cfg.sidecar_fail.store(true, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        assert!(fx.store.record("Alpha").await.unwrap().sidecar.is_none());
        assert!(
            fx.store.state.read().sync_fingerprint.is_none(),
            "missing sidecar with rvn>0 must invalidate fast-path fingerprint"
        );

        // Once manifest_info succeeds, next incremental refresh retries and populates sidecar.
        fx.cfg.sidecar_fail.store(false, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        let rec = fx.store.record("Alpha").await.unwrap();
        assert_eq!(rec.sidecar.as_ref().map(|s| s.rev), Some(1));
        assert_eq!(rec.deployment_id(), Some("dep-1"));
        assert!(fx.store.state.read().sync_fingerprint.is_some());

        // Bumping sidecar_rvn to 2 must miss the fast path and fetch the new sidecar.
        fx.cfg.sidecar_rvn.store(2, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        let rec = fx.store.record("Alpha").await.unwrap();
        assert_eq!(rec.sidecar.as_ref().map(|s| s.rev), Some(2));
        assert_eq!(rec.deployment_id(), Some("dep-2"));
    }

    #[tokio::test]
    async fn incremental_refresh_handles_third_party_apps_without_builds() {
        let fx = RefreshFixture::start().await;
        fx.store.refresh(false).await.unwrap();
        assert!(fx.store.game("ThirdPartyApp").is_none());

        // A third-party app with no builds appears in library_items().
        fx.cfg.include_extra_tp.store(true, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        let tp = fx.store.game("ThirdPartyApp").expect("third-party game");
        assert!(tp.is_ea_managed);
        let hits_after_add = fx.cfg.catalog_hits.load(Ordering::SeqCst);

        // Second incremental refresh with the same third-party app takes the fast path.
        let lib_path = fx.root.join("config/library.json");
        let saved = std::fs::read(&lib_path).unwrap();
        std::fs::write(&lib_path, b"sentinel").unwrap();
        fx.store.refresh(false).await.unwrap();
        assert_eq!(fx.cfg.catalog_hits.load(Ordering::SeqCst), hits_after_add);
        assert_eq!(std::fs::read(&lib_path).unwrap(), b"sentinel");

        // Removing the third-party app from library_items() must miss fast path and drop it.
        std::fs::write(&lib_path, &saved).unwrap();
        fx.cfg.include_extra_tp.store(false, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        assert!(fx.store.game("ThirdPartyApp").is_none());
    }

    #[tokio::test]
    async fn incremental_refresh_keeps_egl_sync_consistent() {
        let fx = RefreshFixture::start().await;
        fx.store.refresh(false).await.unwrap();

        // Set up an EGL prefix with a manifest for Alpha (already owned) and Beta (not yet owned).
        let prefix = fx.root.join("egl-prefix");
        let manifests_dir = egl_sync::linked_manifests_dir(&prefix);
        std::fs::create_dir_all(&manifests_dir).unwrap();
        let write_egl = |app: &str, ns: &str, cat: &str, ver: &str, guid: &str| {
            let install_dir = fx.root.join(format!("install-{app}"));
            let m = Manifest::new(app.into(), ver.into());
            let bytes = m.to_bytes().unwrap();
            let egstore = egl::egstore_dir(&install_dir);
            std::fs::create_dir_all(&egstore).unwrap();
            std::fs::write(egstore.join(format!("{guid}.manifest")), &bytes).unwrap();
            let loc = if cfg!(windows) {
                install_dir.to_string_lossy().replace('/', "\\")
            } else {
                format!("Z:{}", install_dir.to_string_lossy().replace('/', "\\"))
            };
            let item = EglItem::from_export(&ExportInfo {
                app_name: app,
                title: app,
                version: ver,
                namespace: ns,
                catalog_item_id: cat,
                folder_name: app,
                install_location: &loc,
                install_size: 1024,
                install_tags: &[],
                installation_guid: guid,
                launch_command: "",
                executable: "Game.exe",
                can_run_offline: true,
                requires_ownership_token: false,
                base_urls: &[],
            });
            egl::write_item(&manifests_dir, &item).unwrap();
        };
        write_egl("Alpha", "ns1", "cat-alpha", "1.0", "GUID-ALPHA");
        write_egl("Beta", "ns2", "cat-beta", "2.0", "GUID-BETA");
        fx.settings.lock().egs_linked_path = prefix.to_string_lossy().into_owned();

        // Unchanged incremental refresh takes fast path AND still runs egl_sync:
        // Alpha is owned in state.versions -> imported; Beta is not yet owned -> ignored.
        fx.store.refresh(false).await.unwrap();
        assert!(fx.store.game("Alpha").unwrap().is_installed);
        assert!(fx.store.game("Beta").is_none());

        // Once Beta appears on Epic, incremental refresh reloads, updates state.versions,
        // and egl_sync imports Beta in the same refresh.
        fx.cfg.include_second_game.store(true, Ordering::SeqCst);
        fx.store.refresh(false).await.unwrap();
        assert!(fx.store.game("Beta").unwrap().is_installed);
    }

    /// EGL 2 deletes v1's `.item` records and logs its installs in
    /// `installations.jsonl`: a game installed there must still show up as
    /// installed, and Irori must never write into EGL 2's folder.
    #[tokio::test]
    async fn linked_egl2_folder_imports_and_drops_installs() {
        let fx = RefreshFixture::start().await;
        fx.store.refresh(false).await.unwrap();

        let egl2 = fx.root.join("com.epicgames.eglv2");
        std::fs::create_dir_all(&egl2).unwrap();
        let install_dir = fx.root.join("install-Alpha");
        let egstore = egl::egstore_dir(&install_dir);
        std::fs::create_dir_all(&egstore).unwrap();
        let bytes = Manifest::new("Alpha".into(), "1.0".into())
            .to_bytes()
            .unwrap();
        std::fs::write(egstore.join("GUID-ALPHA.manifest"), &bytes).unwrap();
        let line = |app: &str, version: &str, complete: bool| {
            json!({
                "installationId": format!("GUID-{}", app.to_uppercase()),
                "complete": complete,
                "dir": fx.root.join(format!("install-{app}")).to_string_lossy(),
                "platform": "Windows",
                "namespace": "ns1",
                "itemId": format!("cat-{}", app.to_lowercase()),
                "artifactId": app,
                "version": version,
                "tags": [""],
                "launchCommand": "",
                "launchExecutable": "Game.exe"
            })
            .to_string()
        };
        let log = egl2.join(egl::V2_INSTALLATIONS);
        let header = r#"{"version":1,"writtenAt":"2026-12-17T16:52:54Z","entries":3}"#;
        std::fs::write(
            &log,
            [
                header.to_string(),
                line("Alpha", "1.0", false),
                line("Alpha", "1.0", true),
                line("Beta", "2.0", true),
            ]
            .join("\n"),
        )
        .unwrap();
        fx.settings.lock().egs_linked_path = egl2.to_string_lossy().into_owned();

        fx.store.refresh(false).await.unwrap();
        let alpha = fx.store.game("Alpha").unwrap();
        assert!(alpha.is_installed);
        assert_eq!(
            alpha.title, "Alpha Game",
            "EGL 2 has no title: the library's"
        );
        assert!(fx.store.game("Beta").is_none(), "Beta is not owned");
        let written: Vec<_> = std::fs::read_dir(&egl2)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            written,
            [egl::V2_INSTALLATIONS],
            "EGL 2's folder is read only"
        );

        // Uninstalled in EGL 2: gone from the log and from disk.
        std::fs::write(&log, header).unwrap();
        irori_core_io::fs_guard::remove_dir_all(&install_dir).unwrap();
        fx.store.refresh(false).await.unwrap();
        assert!(!fx.store.game("Alpha").unwrap().is_installed);
    }
}
