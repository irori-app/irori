//! User-subscribed remote JSON emulator catalogs, local JSON import/export,
//! and origin tracking for the engine registry.
//!
//! Security invariants:
//! - Subscribed catalog URLs must be strict HTTPS URLs without credentials.
//! - Every imported or subscribed manifest passes [`EngineManifest::validate`].
//! - Subscribed catalogs can never overwrite an official (built-in or remote
//!   official) engine ID; collisions are isolated and reported rather than
//!   silently replacing official definitions.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{Paths, util};
use irori_core_io::json_store;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::{self, ENGINES_CATALOG_FILE, EnginesCatalog, MAX_CATALOG_BYTES};
use crate::manifest::EngineManifest;

/// Where an engine manifest in the active registry came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CatalogOrigin {
    Official,
    Subscribed { id: String, name: String },
    Custom,
    LocalOverride,
}

fn default_true() -> bool {
    true
}

/// A user-subscribed remote JSON catalog URL (Obtainium-style).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSubscription {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub engine_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SubscriptionsFile {
    subscriptions: Vec<CatalogSubscription>,
}

/// How [`import_manifests`] handles an incoming manifest whose ID already
/// exists in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Keep existing engine untouched and skip the colliding entry.
    Skip,
    /// Import colliding entries under a new `custom-<slug>` ID (never
    /// overwriting official or existing entries).
    RenameCustom,
}

/// Summary of a JSON catalog import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported: Vec<String>,
    pub skipped_official: Vec<String>,
    pub skipped_existing: Vec<String>,
    pub renamed: Vec<(String, String)>,
}

/// Result of syncing the official remote catalog and all enabled subscriptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogSyncSummary {
    pub official_count: usize,
    pub official_error: Option<String>,
    pub synced_subscriptions: usize,
    pub failed_subscriptions: Vec<(String, String)>,
}

static SUB_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

fn subscriptions_file() -> PathBuf {
    Paths::get().config.join("engines-catalogs.json")
}

fn subscription_cache_dir(id: &str) -> PathBuf {
    catalog::cache_dir().join(format!("sub-{id}"))
}

fn validate_catalog_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let parsed = url::Url::parse(trimmed).context("invalid catalog URL")?;
    ensure!(parsed.scheme() == "https", "catalog URL must use https://");
    ensure!(parsed.host_str().is_some(), "catalog URL has no host");
    ensure!(
        parsed.username().is_empty() && parsed.password().is_none(),
        "catalog URL cannot include credentials"
    );
    Ok(parsed.to_string())
}

fn slug_for_sub(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 28 {
            break;
        }
    }
    let base = slug.trim_end_matches('-');
    let base = if base.is_empty() { "catalog" } else { base };
    if !taken(base) {
        return base.to_string();
    }
    for n in 2..10_000 {
        let candidate = format!("{base}-{n}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    format!("catalog-{}", uuid::Uuid::new_v4().simple())
}

/// List saved catalog subscriptions.
pub fn load_subscriptions() -> Vec<CatalogSubscription> {
    let _guard = SUB_LOCK.lock();
    let doc: SubscriptionsFile = json_store::read_or_default(&subscriptions_file());
    doc.subscriptions
}

fn update_subscriptions<T>(change: impl FnOnce(&mut Vec<CatalogSubscription>) -> T) -> Result<T> {
    let _guard = SUB_LOCK.lock();
    let path = subscriptions_file();
    let mut doc: SubscriptionsFile = json_store::read_or_default(&path);
    let out = change(&mut doc.subscriptions);
    json_store::write(&path, &doc).context("saving engine catalog subscriptions")?;
    Ok(out)
}

/// Add a new HTTPS JSON catalog subscription.
pub fn add_subscription(name: &str, url: &str) -> Result<CatalogSubscription> {
    let url = validate_catalog_url(url)?;
    let name = name.trim();
    let display_name = if name.is_empty() {
        url::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_else(|| "Catalog".to_string())
    } else {
        name.chars().take(60).collect()
    };
    update_subscriptions(|subs| {
        if subs.iter().any(|s| s.url == url) {
            bail!("This catalog URL is already subscribed");
        }
        let id = slug_for_sub(&display_name, |cand| subs.iter().any(|s| s.id == cand));
        let sub = CatalogSubscription {
            id,
            name: display_name,
            url,
            enabled: true,
            last_synced_at: None,
            last_error: None,
            engine_count: 0,
        };
        subs.push(sub.clone());
        Ok(sub)
    })?
}

/// Enable or disable an existing subscription.
pub fn toggle_subscription(id: &str, enabled: bool) -> Result<()> {
    update_subscriptions(|subs| {
        if let Some(sub) = subs.iter_mut().find(|s| s.id == id) {
            sub.enabled = enabled;
        }
    })?;
    crate::reload();
    Ok(())
}

/// Remove a subscription and its cached copy.
pub fn remove_subscription(id: &str) -> Result<()> {
    update_subscriptions(|subs| {
        subs.retain(|s| s.id != id);
    })?;
    let cache = subscription_cache_dir(id);
    if cache.is_dir()
        && let Err(e) = irori_core_io::fs_guard::remove_dir_all(&cache)
    {
        tracing::debug!("removing subscription cache {}: {e}", cache.display());
    }
    crate::reload();
    Ok(())
}

/// Read the cached remote official `engines-catalog.v2.json` from disk without
/// touching the network.
pub fn cached_official_catalog() -> Vec<EngineManifest> {
    read_cached_catalog_file(&catalog::cache_dir().join(ENGINES_CATALOG_FILE))
}

/// Read cached manifests for a subscribed catalog from disk without network.
pub fn cached_subscription_manifests(id: &str) -> Vec<EngineManifest> {
    read_cached_catalog_file(&subscription_cache_dir(id).join("catalog.json"))
}

fn read_cached_catalog_file(path: &Path) -> Vec<EngineManifest> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() > MAX_CATALOG_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Vec::new();
    };
    parse_import_json(text).unwrap_or_default()
}

/// Sync one subscribed catalog URL into `cache_dir` using conditional HTTP.
pub async fn sync_subscription_to(
    sub: &CatalogSubscription,
    cache_dir: &Path,
    _force_refresh: bool,
) -> Result<Vec<EngineManifest>> {
    let data_path = cache_dir.join("catalog.json");
    let meta_path = cache_dir.join("catalog.meta.json");
    let cached = read_cached_catalog_file(&data_path);
    let (etag, lm) = read_meta(&meta_path, !cached.is_empty());

    match catalog::fetch_json::<Value>(
        &irori_core_io::http::client(),
        &sub.url,
        etag.as_deref(),
        lm.as_deref(),
    )
    .await?
    {
        catalog::FetchStatus::NotModified => Ok(cached),
        catalog::FetchStatus::Updated {
            raw_bytes,
            etag,
            last_modified,
            ..
        } => {
            let text =
                std::str::from_utf8(&raw_bytes).context("catalog response is not valid UTF-8")?;
            let manifests = parse_import_json(text)?;
            write_cache_and_meta(&data_path, &meta_path, &raw_bytes, etag, last_modified);
            Ok(manifests)
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SubCacheMeta {
    etag: Option<String>,
    last_modified: Option<String>,
    fetched_at: u64,
}

fn read_meta(path: &Path, has_cached: bool) -> (Option<String>, Option<String>) {
    if !has_cached {
        return (None, None);
    }
    let meta: SubCacheMeta = json_store::read_or_default(path);
    (meta.etag, meta.last_modified)
}

fn write_cache_and_meta(
    data_path: &Path,
    meta_path: &Path,
    raw_bytes: &[u8],
    etag: Option<String>,
    last_modified: Option<String>,
) {
    if let Err(e) = json_store::write_bytes(data_path, raw_bytes) {
        tracing::warn!("caching {}: {e:#}", data_path.display());
        return;
    }
    let meta = SubCacheMeta {
        etag,
        last_modified,
        fetched_at: util::unix_now(),
    };
    if let Err(e) = json_store::write(meta_path, &meta) {
        tracing::warn!("caching {}: {e:#}", meta_path.display());
    }
}

/// Sync the official remote catalog and every enabled user subscription,
/// persisting sync metadata and reloading the in-memory engine registry.
pub async fn sync_all(force_refresh: bool) -> CatalogSyncSummary {
    let mut summary = CatalogSyncSummary::default();
    let official = catalog::load_engines_catalog(None, &catalog::cache_dir(), force_refresh).await;
    summary.official_count = official.len();

    let subs = load_subscriptions();
    let mut updates: BTreeMap<String, (Option<usize>, Option<String>)> = BTreeMap::new();
    for sub in subs.into_iter().filter(|s| s.enabled) {
        let dir = subscription_cache_dir(&sub.id);
        match sync_subscription_to(&sub, &dir, force_refresh).await {
            Ok(list) => {
                summary.synced_subscriptions += 1;
                updates.insert(sub.id, (Some(list.len()), None));
            }
            Err(e) => {
                let msg = format!("{e:#}");
                summary
                    .failed_subscriptions
                    .push((sub.name.clone(), msg.clone()));
                updates.insert(sub.id, (None, Some(msg)));
            }
        }
    }
    let now = util::unix_now();
    if !updates.is_empty()
        && let Err(e) = update_subscriptions(|subs| {
            for sub in subs.iter_mut() {
                if let Some((count, err)) = updates.get(&sub.id) {
                    if let Some(c) = count {
                        sub.engine_count = *c;
                        sub.last_synced_at = Some(now);
                        sub.last_error = None;
                    } else {
                        sub.last_error = err.clone();
                    }
                }
            }
        })
    {
        tracing::warn!("updating catalog subscription status: {e:#}");
    }
    crate::reload();
    summary
}

/// Parse a JSON string representing either an [`EnginesCatalog`] v2 object
/// (`{ "engines": [...] }`), a JSON array of [`EngineManifest`], or a single
/// [`EngineManifest`]. Every manifest is validated before returning.
pub fn parse_import_json(raw: &str) -> Result<Vec<EngineManifest>> {
    ensure!(
        raw.len() <= MAX_CATALOG_BYTES,
        "catalog JSON exceeds the {} MiB safety limit",
        MAX_CATALOG_BYTES / (1024 * 1024)
    );
    let value: Value = json_store::from_str(raw).context("invalid catalog JSON")?;
    let raw_entries: Vec<Value> = match value {
        Value::Array(arr) => arr,
        Value::Object(ref map) if map.contains_key("engines") => {
            let cat: EnginesCatalog =
                serde_json::from_value(value).context("invalid engines catalog document")?;
            let mut valid = Vec::with_capacity(cat.engines.len());
            for m in cat.engines {
                validate_import(&m)?;
                valid.push(m);
            }
            ensure!(!valid.is_empty(), "catalog contains no emulators");
            return Ok(valid);
        }
        Value::Object(_) => vec![value],
        _ => bail!("expected a JSON object or array of emulator manifests"),
    };

    let mut out = Vec::with_capacity(raw_entries.len());
    for entry in raw_entries {
        let m: EngineManifest =
            serde_json::from_value(entry).context("invalid emulator manifest entry")?;
        validate_import(&m)?;
        out.push(m);
    }
    ensure!(!out.is_empty(), "catalog contains no emulators");
    Ok(out)
}

fn validate_import(m: &EngineManifest) -> Result<()> {
    m.validate()?;
    for id in &m.systems {
        ensure!(
            crate::systems::get(id).is_some(),
            "unknown emulator system {id}"
        );
    }
    Ok(())
}

/// Import validated manifests into `<config>/engines/<id>.json`, never
/// overwriting official IDs. Reloads the registry when at least one engine is
/// written. Blocking.
pub fn import_manifests(
    manifests: Vec<EngineManifest>,
    on_conflict: ConflictPolicy,
) -> Result<ImportReport> {
    let mut report = ImportReport::default();
    let official_ids: BTreeSet<String> = crate::BUILT_IN
        .iter()
        .map(|(id, _)| (*id).to_string())
        .chain(cached_official_catalog().into_iter().map(|m| m.id))
        .collect();
    let mut existing_ids: BTreeSet<String> =
        crate::engines().iter().map(|m| m.id.clone()).collect();

    // Callers may also pass an in-memory batch without parsing a file.
    manifests.iter().try_for_each(validate_import)?;
    for mut m in manifests {
        let orig_id = m.id.clone();
        if official_ids.contains(&orig_id) {
            match on_conflict {
                ConflictPolicy::Skip => {
                    report.skipped_official.push(orig_id);
                    continue;
                }
                ConflictPolicy::RenameCustom => {
                    let new_id = crate::custom::new_id(&m.name, |cand| {
                        official_ids.contains(cand) || existing_ids.contains(cand)
                    });
                    report.renamed.push((orig_id, new_id.clone()));
                    m.id = new_id;
                }
            }
        } else if existing_ids.contains(&orig_id) {
            match on_conflict {
                ConflictPolicy::Skip => {
                    report.skipped_existing.push(orig_id);
                    continue;
                }
                ConflictPolicy::RenameCustom => {
                    let new_id = crate::custom::new_id(&m.name, |cand| {
                        official_ids.contains(cand) || existing_ids.contains(cand)
                    });
                    report.renamed.push((orig_id, new_id.clone()));
                    m.id = new_id;
                }
            }
        }
        m.custom = true;
        let path = crate::dirs::overrides().join(format!("{}.json", m.id));
        json_store::write(&path, &m).with_context(|| format!("writing {}", path.display()))?;
        existing_ids.insert(m.id.clone());
        report.imported.push(m.id);
    }

    if !report.imported.is_empty() {
        crate::reload();
    }
    Ok(report)
}

/// Export user-added custom manifests (and optionally local overrides) as a
/// shareable schema-v2 [`EnginesCatalog`] JSON document.
pub fn export_user_catalog(include_all_installed: bool) -> EnginesCatalog {
    let state = crate::state::load();
    let engines: Vec<EngineManifest> = crate::engines()
        .iter()
        .filter(|m| {
            m.custom || (include_all_installed && !crate::discovery::find(m, &state).is_empty())
        })
        .map(|m| (**m).clone())
        .collect();
    EnginesCatalog {
        schema_version: 2,
        generated_at: util::now_rfc3339(),
        engines,
    }
}

/// Import from a path or exactly the bytes previously presented to the user.
/// Both sources still pass through the same parser and collision policy.
pub enum CatalogInput {
    File(PathBuf),
    Reviewed(String),
}
impl From<PathBuf> for CatalogInput {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}
impl CatalogInput {
    pub async fn read(self) -> Result<String> {
        match self {
            Self::File(path) => {
                tokio::task::spawn_blocking(move || {
                    read_catalog_json(&path).with_context(|| format!("reading {}", path.display()))
                })
                .await?
            }
            Self::Reviewed(raw) => Ok(raw),
        }
    }
}

/// Parse the local catalog without making any registry changes.
pub async fn review_import(path: PathBuf) -> Result<(String, Vec<EngineManifest>)> {
    tokio::task::spawn_blocking(move || {
        let raw = read_catalog_json(&path)?;
        let entries = parse_import_json(&raw)?;
        Ok((raw, entries))
    })
    .await?
}
fn read_catalog_json(path: &Path) -> Result<String> {
    let limit = MAX_CATALOG_BYTES;
    let metadata = std::fs::metadata(path)?;
    anyhow::ensure!(metadata.is_file(), "expected a catalog file");
    anyhow::ensure!(
        metadata.len() <= limit as u64,
        "catalog exceeds {limit} bytes"
    );
    let mut raw = String::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_string(&mut raw)?;
    anyhow::ensure!(raw.len() <= limit, "catalog exceeds {limit} bytes");
    Ok(raw)
}

#[test]
fn reviewed_catalog_rejects_oversize_files_and_invalid_json() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.json");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(MAX_CATALOG_BYTES as u64 + 1)
        .unwrap();
    assert!(read_catalog_json(&path).is_err());
    std::fs::write(&path, b"{").unwrap();
    assert!(parse_import_json(&read_catalog_json(&path).unwrap()).is_err());
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};

    fn sample_manifest(id: &str, name: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "name": name,
            "license": "MIT",
            "systems": ["nes"],
            "sources": [{
                "type": "github",
                "repo": "example/emu",
                "assets": { "linux-x86_64": "^emu\\.AppImage$" }
            }]
        })
    }

    #[test]
    fn parses_catalog_single_and_array_json_and_rejects_bad_urls() {
        let cat = serde_json::json!({
            "schemaVersion": 2,
            "engines": [sample_manifest("emu-a", "Emu A")]
        })
        .to_string();
        assert_eq!(parse_import_json(&cat).unwrap().len(), 1);

        let single = sample_manifest("emu-b", "Emu B").to_string();
        assert_eq!(parse_import_json(&single).unwrap()[0].id, "emu-b");

        let arr = serde_json::json!([sample_manifest("emu-c", "Emu C")]).to_string();
        assert_eq!(parse_import_json(&arr).unwrap()[0].id, "emu-c");

        assert!(validate_catalog_url("http://example.com/cat.json").is_err());
        assert!(validate_catalog_url("file:///etc/passwd").is_err());
        assert!(validate_catalog_url("https://user:pass@example.com/cat.json").is_err());
        assert!(validate_catalog_url("https://example.com/cat.json").is_ok());
    }

    #[test]
    fn import_never_overwrites_official_ids_and_supports_rename() {
        let _ = crate::test_root("catalog-import-guard");
        let list = vec![
            EngineManifest::parse(&sample_manifest("pcsx2", "Fake PCSX2").to_string()).unwrap(),
            EngineManifest::parse(&sample_manifest("custom-import-one", "Import One").to_string())
                .unwrap(),
        ];
        let skipped = import_manifests(list.clone(), ConflictPolicy::Skip).unwrap();
        assert_eq!(skipped.skipped_official, ["pcsx2"]);
        assert_eq!(skipped.imported, ["custom-import-one"]);
        assert_eq!(crate::engine("pcsx2").unwrap().name, "PCSX2");
        assert!(crate::engine("custom-import-one").is_some());

        // RenameCustom isolates colliding official IDs under `custom-*`.
        let renamed = import_manifests(
            vec![
                EngineManifest::parse(&sample_manifest("pcsx2", "My PCSX2 Fork").to_string())
                    .unwrap(),
            ],
            ConflictPolicy::RenameCustom,
        )
        .unwrap();
        assert_eq!(renamed.imported.len(), 1);
        assert!(renamed.imported[0].starts_with("custom-"));
        assert_eq!(crate::engine("pcsx2").unwrap().name, "PCSX2");

        // Cleanup custom imports so later tests see a clean registry.
        for id in skipped.imported.into_iter().chain(renamed.imported) {
            let _ = crate::custom::remove(&id);
        }
    }

    #[tokio::test]
    async fn sync_subscription_caches_with_etag_304() {
        let body = serde_json::json!({
            "schemaVersion": 2,
            "engines": [sample_manifest("community-emu", "Community Emu")]
        })
        .to_string();
        let server = TestServer::start(move |req| {
            let has_tag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"c1\"");
            if has_tag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![("ETag".into(), "\"c1\"".into())],
                    body: body.as_bytes().to_vec(),
                    ..Default::default()
                }
            }
        });
        let tmp = tempfile::tempdir().unwrap();
        let sub = CatalogSubscription {
            id: "test-sub".into(),
            name: "Test".into(),
            url: server.url("/catalog.json"),
            enabled: true,
            last_synced_at: None,
            last_error: None,
            engine_count: 0,
        };
        let first = sync_subscription_to(&sub, tmp.path(), false).await.unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].id, "community-emu");

        let second = sync_subscription_to(&sub, tmp.path(), true).await.unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].id, "community-emu");
    }
}
