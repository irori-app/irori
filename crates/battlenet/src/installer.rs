// SPDX-License-Identifier: GPL-3.0-or-later
//! Async TACT/BLTE/CASC installer, updater, verifier/repairer, and size estimator.
//!
//! Features:
//! - platform (`TargetPlatform::Windows` vs `TargetPlatform::MacOs`) and locale manifest filtering;
//! - MD5/BLTE verification of every downloaded config, manifest, BLTE object, and file before disk commit;
//! - retry with exponential backoff + `Retry-After` honoring and automatic CDN mirror failover;
//! - upfront free disk space checks before starting downloads;
//! - periodic + on-cancel/on-error CASC `store.flush()` so large downloads resume without losing progress;
//! - chunked streaming for large BLTE objects/files (> 16 MiB) and bounded concurrency;
//! - writes `.build.info` and preserves official Battle.net `.product.db` records;
//! - guards all manifest and archive paths against path traversal.

mod cdn;
mod commit;
pub(crate) mod disk;
pub(crate) mod retry;
mod stream;
mod worker;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use irori_tact::Key;
use irori_tact::config::{BuildConfig, CdnConfig};
use irori_tact::tags::TagQuery;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result, TargetPlatform};
use crate::installer::cdn::{CdnClient, check_cancel};
use crate::installer::commit::{
    finalize_install, find_missing_objects, is_file_intact, open_store_recovering,
};
use crate::installer::worker::{
    DownloadCtx, ProgressTracker, download_missing_files, download_missing_objects,
    find_missing_files_async, take_recorded_damaged_keys, verify_casc_objects,
    verify_store_blocking,
};
use crate::product_config::{ProductConfig, find_case_insensitive};
use crate::ribbit::{CdnRecord, Region, RibbitClient, VersionRecord};

/// Default concurrent CDN download tasks.
pub const DEFAULT_MAX_CONCURRENCY: usize = 6;

/// Configuration for [`estimate_size`], [`install_or_update`], and [`verify_install`].
#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// Ribbit/TACT product code (e.g. `"wow"`, `"s2"`, `"d3"`).
    pub product: String,
    /// Battle.net region (`us`, `eu`, `kr`, `tw`).
    pub region: Region,
    /// Target platform (`Windows` or `MacOs`).
    pub platform: TargetPlatform,
    /// Preferred game locale (e.g. `"enUS"`, `"ptBR"`).
    pub locale: String,
    /// Root installation directory on disk.
    pub install_dir: PathBuf,
    /// Maximum concurrent HTTP object downloads (clamped to `1..=32`).
    pub max_concurrency: usize,
    /// Optional Ribbit base URL override for offline tests.
    pub ribbit_base_url: Option<String>,
    /// Optional CDN base URL override for offline tests.
    pub cdn_base_override: Option<String>,
    /// Optional explicit selection of optional pack tags (e.g. `Some(vec!["hd".into()])`
    /// or `Some(vec![])` to opt out of default packs). `None` uses product defaults.
    pub selected_pack_tags: Option<Vec<String>>,
    /// When `true`, [`install_or_update`] also runs full CASC `Store::verify`
    /// and re-downloads any damaged stored objects.
    pub verify_casc: bool,
}

impl InstallOptions {
    /// Create install options with sensible defaults for `product` into `install_dir`.
    pub fn new(
        product: impl Into<String>,
        region: Region,
        platform: TargetPlatform,
        locale: impl Into<String>,
        install_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            product: product.into(),
            region,
            platform,
            locale: locale.into(),
            install_dir: install_dir.into(),
            max_concurrency: DEFAULT_MAX_CONCURRENCY,
            ribbit_base_url: None,
            cdn_base_override: None,
            selected_pack_tags: None,
            verify_casc: false,
        }
    }

    fn concurrency(&self) -> usize {
        self.max_concurrency.clamp(1, 32)
    }
}

/// Phase reported in [`InstallProgress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallPhase {
    Resolving,
    Downloading,
    Verifying,
    Finalizing,
}

/// Incremental progress update emitted by [`install_or_update`] and [`verify_install`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallProgress {
    pub phase: InstallPhase,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
}

/// Optional content pack offered by a product config (e.g. High-Resolution Assets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackInfo {
    pub id: String,
    pub title: String,
    pub tags: Vec<String>,
    pub default_selected: bool,
    pub mandatory: bool,
}

/// Download and disk-space estimate returned by [`estimate_size`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeEstimate {
    pub product: String,
    pub version: String,
    pub build_key: String,
    pub platform: TargetPlatform,
    pub locale: String,
    pub supported_locales: Vec<String>,
    pub packs: Vec<PackInfo>,
    pub download_bytes: u64,
    pub install_bytes: u64,
    pub file_count: usize,
    pub object_count: usize,
}

/// Summary returned after [`install_or_update`] completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallResult {
    pub product: String,
    pub version: String,
    pub build_key: String,
    pub cdn_key: String,
    pub platform: TargetPlatform,
    pub locale: String,
    pub tags: String,
    pub files_written: usize,
    pub objects_written: usize,
    pub bytes_downloaded: u64,
    pub product_config: ProductConfig,
}

/// Integrity verification summary returned by [`verify_install`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub product: String,
    pub version: String,
    pub total_files: usize,
    pub intact_files: usize,
    pub corrupt_or_missing_files: Vec<PathBuf>,
    pub total_objects: usize,
    pub missing_objects: usize,
}

impl VerifyReport {
    /// Returns `true` when every manifest file and CASC object is intact on disk.
    pub fn is_ok(&self) -> bool {
        self.corrupt_or_missing_files.is_empty() && self.missing_objects == 0
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PlannedFile {
    /// Safe relative path beneath `install_dir` (including `shared_subfolder`).
    pub relative_path: PathBuf,
    pub size: u64,
    pub content_key: Key,
    pub encoding_key: Key,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PlannedObject {
    pub encoding_key: Key,
    pub size: u64,
}

pub(crate) struct ResolvedBuild {
    pub version: VersionRecord,
    pub cdn_record: CdnRecord,
    pub product_config: ProductConfig,
    pub build_key: Key,
    pub cdn_key: Key,
    pub build_bytes: Vec<u8>,
    pub cdn_bytes: Vec<u8>,
    pub cdn_config: CdnConfig,
    pub cdn: CdnClient,
    pub locale: String,
    pub tags: String,
    pub files: Vec<PlannedFile>,
    pub objects: Vec<PlannedObject>,
}

/// Estimate download and installed byte sizes for `opts` without writing files.
pub async fn estimate_size(
    client: &reqwest::Client,
    opts: &InstallOptions,
) -> Result<SizeEstimate> {
    let plan = resolve_build(client, opts, None).await?;
    let file_bytes: u64 = plan.files.iter().map(|f| f.size).sum();
    let object_bytes: u64 = plan.objects.iter().map(|o| o.size).sum();
    let install_bytes = file_bytes.saturating_add(object_bytes);
    let download_bytes = install_bytes;
    let packs: Vec<PackInfo> = plan
        .product_config
        .packs
        .iter()
        .filter_map(|pack| {
            let tags: Vec<String> = pack
                .tags
                .iter()
                .map(|tag| tag.trim())
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
                .collect();
            if tags.is_empty() {
                return None;
            }
            let id = pack.id();
            if id.is_empty() {
                return None;
            }
            Some(PackInfo {
                id,
                title: pack.display_title(&plan.locale),
                tags,
                default_selected: pack.is_default,
                mandatory: false,
            })
        })
        .collect();
    Ok(SizeEstimate {
        product: opts.product.clone(),
        version: plan.version.versions_name,
        build_key: plan.version.build_config,
        platform: opts.platform,
        locale: plan.locale,
        supported_locales: plan.product_config.supported_locales,
        packs,
        download_bytes,
        install_bytes,
        file_count: plan.files.len(),
        object_count: plan.objects.len(),
    })
}

/// Install, update, or repair `opts.product` into `opts.install_dir`.
///
/// Intact files and CASC objects already on disk are skipped so interrupted
/// downloads resume cleanly and repair only re-fetches missing or corrupt data.
pub async fn install_or_update<F>(
    client: &reqwest::Client,
    opts: &InstallOptions,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<InstallResult>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    check_cancel(Some(cancel))?;
    on_progress(InstallProgress {
        phase: InstallPhase::Resolving,
        bytes_done: 0,
        bytes_total: 0,
        files_done: 0,
        files_total: 0,
    });

    let plan = resolve_build(client, opts, Some(cancel)).await?;
    check_cancel(Some(cancel))?;

    let data_dir = opts.install_dir.join(&plan.product_config.data_dir);
    let store_dir = data_dir.join("data");
    let casc_store = if !plan.product_config.containerless && !plan.objects.is_empty() {
        let dir = store_dir.clone();
        let store = tokio::task::spawn_blocking(move || open_store_recovering(&dir))
            .await
            .map_err(|e| Error::format("CASC store", format!("open task failed: {e}")))??;
        Some(Arc::new(store))
    } else {
        None
    };

    if let Some(store) = &casc_store {
        let mut damaged = take_recorded_damaged_keys(&store_dir);
        if opts.verify_casc && store.used_bytes() > 0 {
            let verified = verify_store_blocking(Arc::clone(store), cancel, |_, _| {}).await?;
            damaged.extend(verified);
        }
        if !damaged.is_empty() {
            let store_clone = Arc::clone(store);
            tokio::task::spawn_blocking(move || -> Result<()> {
                if store_clone.retain(&|key| !damaged.contains(key)) > 0 {
                    store_clone.flush()?;
                }
                Ok(())
            })
            .await
            .map_err(|e| Error::format("CASC repair", format!("retain task failed: {e}")))??;
        }
    }

    let missing_files = find_missing_files_async(&opts.install_dir, &plan.files, cancel).await?;
    let missing_objects = find_missing_objects(&plan.objects, casc_store.as_deref());

    let mut wanted_keys: HashSet<Key> =
        HashSet::with_capacity(missing_files.len().saturating_add(missing_objects.len()));
    for f in &missing_files {
        wanted_keys.insert(f.encoding_key);
    }
    for o in &missing_objects {
        wanted_keys.insert(o.encoding_key);
    }

    let indices_dir = data_dir.join("indices");
    let cache_dir = (!plan.product_config.containerless).then_some(indices_dir.as_path());
    let on_progress = Arc::new(on_progress);
    let index_progress = Arc::clone(&on_progress);
    let places = Arc::new(
        plan.cdn
            .locate_objects(
                &plan.cdn_config,
                &wanted_keys,
                cache_dir,
                opts.concurrency(),
                Some(cancel),
                move |done, total| {
                    index_progress(InstallProgress {
                        phase: InstallPhase::Resolving,
                        bytes_done: 0,
                        bytes_total: 0,
                        files_done: done,
                        files_total: total,
                    });
                },
            )
            .await?,
    );
    let archives = Arc::new(plan.cdn_config.archives()?);

    let total_bytes: u64 = missing_files
        .iter()
        .map(|f| f.size)
        .chain(
            missing_objects
                .iter()
                .map(|o| places.get(&o.encoding_key).map_or(o.size, |p| p.size)),
        )
        .sum();
    disk::ensure_free_space(&opts.install_dir, total_bytes, disk::TACT_SPACE_RESERVE)?;

    let total_items = missing_files.len().saturating_add(missing_objects.len());
    let progress = Arc::new(ProgressTracker {
        bytes_done: AtomicU64::new(0),
        bytes_total: total_bytes,
        items_done: AtomicUsize::new(0),
        items_total: total_items,
    });
    on_progress(progress.snapshot(InstallPhase::Downloading));

    let ctx = DownloadCtx {
        root: opts.install_dir.clone(),
        cdn: plan.cdn.clone(),
        places: Arc::clone(&places),
        archives: Arc::clone(&archives),
        platform: opts.platform,
        concurrency: opts.concurrency(),
        progress: Arc::clone(&progress),
    };
    let files_written = download_missing_files(&ctx, &missing_files, cancel, &on_progress).await?;

    let objects_written = if let Some(store) = &casc_store {
        let download_res =
            download_missing_objects(&ctx, store, &missing_objects, cancel, &on_progress).await;
        // Always flush so interrupted or failed downloads preserve every object written so far.
        let flush_store = Arc::clone(store);
        let flush_res = tokio::task::spawn_blocking(move || flush_store.flush())
            .await
            .map_err(|e| Error::format("CASC flush", format!("flush task failed: {e}")))
            .and_then(|res| res.map_err(Error::from));
        let count = download_res?;
        flush_res?;
        count
    } else {
        0
    };

    check_cancel(Some(cancel))?;
    on_progress(progress.snapshot(InstallPhase::Finalizing));
    finalize_install(opts, &plan, casc_store.is_some())?;

    Ok(InstallResult {
        product: opts.product.clone(),
        version: plan.version.versions_name,
        build_key: plan.version.build_config,
        cdn_key: plan.version.cdn_config,
        platform: opts.platform,
        locale: plan.locale,
        tags: plan.tags,
        files_written,
        objects_written,
        bytes_downloaded: progress.bytes_done.load(Ordering::Relaxed),
        product_config: plan.product_config,
    })
}

/// Verify an existing installation against the current build manifests without
/// modifying any files on disk.
pub async fn verify_install<F>(
    client: &reqwest::Client,
    opts: &InstallOptions,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<VerifyReport>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    check_cancel(Some(cancel))?;
    let on_progress = Arc::new(on_progress);
    on_progress(InstallProgress {
        phase: InstallPhase::Resolving,
        bytes_done: 0,
        bytes_total: 0,
        files_done: 0,
        files_total: 0,
    });

    let plan = resolve_build(client, opts, Some(cancel)).await?;
    let total_files = plan.files.len();
    let total_bytes: u64 = plan.files.iter().map(|f| f.size).sum();
    let mut bytes_done = 0u64;
    let mut intact_files = 0usize;
    let mut corrupt_or_missing_files = Vec::new();

    for (idx, file) in plan.files.iter().enumerate() {
        check_cancel(Some(cancel))?;
        let root = opts.install_dir.clone();
        let file_clone = file.clone();
        let intact = tokio::task::spawn_blocking(move || {
            let full_path = find_case_insensitive(&root, &file_clone.relative_path);
            is_file_intact(&full_path, &file_clone)
        })
        .await
        .map_err(|e| Error::format("verify worker", format!("file check failed: {e}")))?;
        if intact {
            intact_files += 1;
        } else {
            corrupt_or_missing_files.push(file.relative_path.clone());
        }
        bytes_done = bytes_done.saturating_add(file.size);
        on_progress(InstallProgress {
            phase: InstallPhase::Verifying,
            bytes_done,
            bytes_total: total_bytes,
            files_done: idx + 1,
            files_total: total_files,
        });
    }

    let total_objects = plan.objects.len();
    let missing_objects = if !plan.product_config.containerless && !plan.objects.is_empty() {
        let store_dir = opts
            .install_dir
            .join(&plan.product_config.data_dir)
            .join("data");
        if store_dir.is_dir() {
            verify_casc_objects(&store_dir, &plan.objects, cancel, &on_progress).await?
        } else {
            total_objects
        }
    } else {
        0
    };

    Ok(VerifyReport {
        product: opts.product.clone(),
        version: plan.version.versions_name,
        total_files,
        intact_files,
        corrupt_or_missing_files,
        total_objects,
        missing_objects,
    })
}

/// Fetch only the CDN [`ProductConfig`] for `opts.product` without downloading
/// CASC encoding tables or install manifests (used to hydrate launch arguments
/// and executables for locally adopted/imported installs).
pub async fn fetch_product_config(
    client: &reqwest::Client,
    opts: &InstallOptions,
) -> Result<ProductConfig> {
    let ribbit = match &opts.ribbit_base_url {
        Some(base) => RibbitClient::with_base(client.clone(), opts.region, base.clone()),
        None => RibbitClient::new(client.clone(), opts.region),
    };
    let version = ribbit.version(&opts.product).await?;
    let cdn_record = ribbit.cdn(&opts.product).await?;
    let config_bases = match &opts.cdn_base_override {
        Some(base) => vec![base.trim_end_matches('/').to_owned()],
        None => cdn_record.server_bases(),
    };
    ProductConfig::fetch(
        client,
        &config_bases,
        &cdn_record.config_path,
        &version.product_config,
    )
    .await
}

async fn resolve_build(
    client: &reqwest::Client,
    opts: &InstallOptions,
    cancel: Option<&AtomicBool>,
) -> Result<ResolvedBuild> {
    check_cancel(cancel)?;
    let ribbit = match &opts.ribbit_base_url {
        Some(base) => RibbitClient::with_base(client.clone(), opts.region, base.clone()),
        None => RibbitClient::new(client.clone(), opts.region),
    };
    let version = ribbit.version(&opts.product).await?;
    let cdn_record = ribbit.cdn(&opts.product).await?;

    let config_bases = match &opts.cdn_base_override {
        Some(base) => vec![base.trim_end_matches('/').to_owned()],
        None => cdn_record.server_bases(),
    };
    let product_config = ProductConfig::fetch(
        client,
        &config_bases,
        &cdn_record.config_path,
        &version.product_config,
    )
    .await?;

    let has_any_platform =
        product_config.windows.is_available() || product_config.macos.is_available();
    if has_any_platform && !product_config.supports_platform(opts.platform) {
        return Err(Error::UnsupportedPlatform {
            product: opts.product.clone(),
            platform: opts.platform,
        });
    }

    let mut cdn = CdnClient::new(
        client.clone(),
        &cdn_record,
        opts.cdn_base_override.as_deref(),
    )?;
    let build_key = Key::parse(&version.build_config, "BuildConfig")?;
    let cdn_key = Key::parse(&version.cdn_config, "CDNConfig")?;
    let build_bytes = cdn.fetch_config(&build_key, cancel).await?;
    let cdn_bytes = cdn.fetch_config(&cdn_key, cancel).await?;
    let build_config = BuildConfig::parse(&build_bytes)?;
    let cdn_config = CdnConfig::parse(&cdn_bytes)?;

    if let Some(ring_hex) = &version.key_ring {
        let ring_key = Key::parse(ring_hex, "KeyRing")?;
        let ring_bytes = cdn.fetch_config(&ring_key, cancel).await?;
        cdn.add_key_ring_text(&String::from_utf8_lossy(&ring_bytes));
    }

    let locale = product_config.resolve_locale(&opts.locale);
    let tags = product_config.tags_for_packs(
        opts.platform,
        opts.region.code(),
        &locale,
        opts.selected_pack_tags.as_deref(),
    );
    let query = TagQuery::parse(&tags);

    let encoding = cdn.fetch_encoding_table(&build_config, cancel).await?;
    let install_manifest = cdn
        .fetch_install_manifest(&build_config, &encoding, cancel)
        .await?;

    let subfolder = product_config.shared_subfolder.clone().unwrap_or_default();
    let mut file_map: BTreeMap<PathBuf, PlannedFile> = BTreeMap::new();
    for entry in install_manifest.wanted(&query) {
        let rel = subfolder.join(entry.relative_path()?);
        let enc_entry = encoding.lookup(&entry.content_key).ok_or_else(|| {
            Error::format(
                "encoding table",
                format!("missing encoding key for {}", rel.display()),
            )
        })?;
        let ekey = enc_entry.encoding_keys.first().copied().ok_or_else(|| {
            Error::format(
                "encoding table",
                format!("empty encoding key list for {}", rel.display()),
            )
        })?;
        file_map.insert(
            rel.clone(),
            PlannedFile {
                relative_path: rel,
                size: u64::from(entry.size),
                content_key: entry.content_key,
                encoding_key: ekey,
            },
        );
    }
    let files: Vec<PlannedFile> = file_map.into_values().collect();

    let mut objects = Vec::new();
    if !product_config.containerless {
        let mut seen: HashSet<Key> = files.iter().map(|f| f.encoding_key).collect();
        // Queue build tables (`encoding`, `install`, `download`, `vfs-*`) into CASC storage
        // so games can mount their local CASC filesystem on startup.
        for table in build_table_entries(&build_config) {
            if seen.insert(table.encoding_key) {
                objects.push(table);
            }
        }
        if let Some(download_manifest) = cdn
            .fetch_download_manifest(&build_config, &encoding, cancel)
            .await?
        {
            for entry in download_manifest.wanted(&query) {
                if seen.insert(entry.key) {
                    objects.push(PlannedObject {
                        encoding_key: entry.key,
                        size: entry.size,
                    });
                }
            }
        }
    }

    Ok(ResolvedBuild {
        version,
        cdn_record,
        product_config,
        build_key,
        cdn_key,
        build_bytes,
        cdn_bytes,
        cdn_config,
        cdn,
        locale,
        tags,
        files,
        objects,
    })
}

fn build_table_entries(build: &BuildConfig) -> Vec<PlannedObject> {
    let config = build.config();
    let mut tables = Vec::new();
    for name in config.keys() {
        let is_table = matches!(name, "encoding" | "install" | "download")
            || (name.starts_with("vfs-") && !name.ends_with("-size") && !name.ends_with("-espec"));
        if !is_table {
            continue;
        }
        let Ok(pair) = config.key_pair(name) else {
            continue;
        };
        let Some(ekey) = pair.encoding else {
            continue;
        };
        let size_key = format!("{name}-size");
        let size = config
            .size_pair(&size_key)
            .ok()
            .and_then(|s| s.encoded.or(Some(s.content)))
            .unwrap_or(0);
        tables.push(PlannedObject {
            encoding_key: ekey,
            size,
        });
    }
    tables
}

#[cfg(test)]
mod tests;
