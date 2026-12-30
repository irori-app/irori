// SPDX-License-Identifier: GPL-3.0-or-later
//! Install, update, repair, size estimation, and local adoption helpers for
//! [`crate::BattleNetStore`].
//!
//! Bridges `irori-battlenet-api::installer` with Irori's [`OpContext`]
//! (`progress`, `cancel`, `step`), chooses native macOS (`OSX`) builds on
//! macOS when available (falling back to Windows builds otherwise), and guards
//! all destructive removals via `store_helpers::remove_dir_protected_async`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::compat;
use irori_battlenet_api::error::Error as ApiError;
use irori_battlenet_api::installer::{
    self, InstallOptions, InstallPhase, InstallProgress as ApiProgress, InstallResult,
};
use irori_battlenet_api::{Region, TargetPlatform};
use irori_core::{
    DetectOptions, ExecutableSource, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallProgress, Outcome, PrepareStage, Preparing, SdlOption,
};
use irori_core_io::store_helpers;
use irori_settings_schema::{AppSettings, OpContext};
use parking_lot::Mutex;

use crate::Endpoints;
use crate::records::InstalledRecord;

/// Map Irori's [`InstallPlatform`] to Battle.net's [`TargetPlatform`].
pub(crate) fn target_platform_for(
    requested: InstallPlatform,
    host: HostPlatform,
    has_mac_build: bool,
) -> Result<(InstallPlatform, TargetPlatform)> {
    match requested {
        InstallPlatform::Browser => {
            bail!("Battle.net games are desktop installs, not browser games")
        }
        InstallPlatform::Mac => {
            if has_mac_build {
                Ok((InstallPlatform::Mac, TargetPlatform::MacOs))
            } else {
                Ok((InstallPlatform::Windows, TargetPlatform::Windows))
            }
        }
        InstallPlatform::Windows => Ok((InstallPlatform::Windows, TargetPlatform::Windows)),
        InstallPlatform::Linux => {
            if host == HostPlatform::Mac && has_mac_build {
                Ok((InstallPlatform::Mac, TargetPlatform::MacOs))
            } else {
                Ok((InstallPlatform::Windows, TargetPlatform::Windows))
            }
        }
    }
}

/// Choose the default install platform for `host` when the caller does not
/// force a different one: `Mac` on macOS when a native OSX build exists,
/// otherwise `Windows`.
pub(crate) fn default_platform_for_host(
    host: HostPlatform,
    has_mac_build: bool,
) -> InstallPlatform {
    if host == HostPlatform::Mac && has_mac_build {
        InstallPlatform::Mac
    } else {
        InstallPlatform::Windows
    }
}

/// Map a [`TargetPlatform`] back to Irori's [`InstallPlatform`].
pub(crate) fn install_platform_of(platform: TargetPlatform) -> InstallPlatform {
    match platform {
        TargetPlatform::Windows => InstallPlatform::Windows,
        TargetPlatform::MacOs => InstallPlatform::Mac,
    }
}

/// Map Irori's UI/game language code (e.g. `"en"`, `"pt-BR"`, `"de_DE"`) to a
/// Battle.net 4-char locale (e.g. `"enUS"`, `"ptBR"`, `"deDE"`).
pub(crate) fn bnet_locale(raw: Option<&str>, fallback: &str) -> String {
    let input = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.trim());
    if input.len() == 4 && input.bytes().all(|b| b.is_ascii_alphabetic()) {
        return input.to_string();
    }
    let lower = input.replace('-', "_").to_ascii_lowercase();
    match lower.as_str() {
        "en_gb" => "enGB".to_string(),
        "de" | "de_de" => "deDE".to_string(),
        "es" | "es_es" => "esES".to_string(),
        "es_mx" | "es_419" => "esMX".to_string(),
        "fr" | "fr_fr" => "frFR".to_string(),
        "it" | "it_it" => "itIT".to_string(),
        "ja" | "ja_jp" => "jaJP".to_string(),
        "ko" | "ko_kr" => "koKR".to_string(),
        "pl" | "pl_pl" => "plPL".to_string(),
        "pt" | "pt_br" | "pt_pt" => "ptBR".to_string(),
        "ru" | "ru_ru" => "ruRU".to_string(),
        "zh_cn" | "zh_hans" => "zhCN".to_string(),
        "zh_tw" | "zh_hant" => "zhTW".to_string(),
        _ => "enUS".to_string(),
    }
}

/// Order supported locales with `resolved_locale` first, preserving relative
/// order, deduplicating entries, and falling back to `vec![resolved_locale]`.
pub(crate) fn ordered_languages(resolved_locale: &str, supported: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    };
    push_unique(resolved_locale);
    for locale in supported {
        push_unique(locale);
    }
    if out.is_empty() {
        out.push(resolved_locale.to_owned());
    }
    out
}

/// Normalize optional pack tags (trimmed, trailing `?` stripped, invalid tokens
/// dropped, deduplicated while preserving order).
pub(crate) fn normalize_pack_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in tags {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains([' ', ':', '|', '\n', '\r', '\t']) {
            continue;
        }
        let base = trimmed.trim_end_matches('?');
        if !base.is_empty() && !out.iter().any(|existing| existing == base) {
            out.push(base.to_owned());
        }
    }
    out
}

/// Reject Linux installation of Ricochet Anti-Cheat titles unless the user
/// explicitly enabled `allow_installation_broken_anticheat`.
pub(crate) fn check_install_anticheat(
    product_code: &str,
    title: &str,
    host: HostPlatform,
    settings: &AppSettings,
) -> Result<()> {
    if host == HostPlatform::Linux
        && compat::is_linux_blocked(product_code)
        && !settings.allow_installation_broken_anticheat
    {
        bail!(
            "{title} uses Ricochet Anti-Cheat and is incompatible with Linux/Proton. \
             Install it on Windows instead."
        );
    }
    Ok(())
}

/// Build [`InstallOptions`] with settings-derived concurrency and optional
/// offline test endpoint overrides.
pub(crate) fn build_install_options(
    product: &str,
    region: Region,
    platform: TargetPlatform,
    locale: String,
    install_dir: PathBuf,
    settings: &AppSettings,
    endpoints: &Endpoints,
) -> InstallOptions {
    let mut opts = InstallOptions::new(product, region, platform, locale, install_dir);
    if settings.max_workers > 0 {
        opts.max_concurrency = (settings.max_workers as usize).clamp(1, 32);
    }
    opts.ribbit_base_url = endpoints.ribbit_base.clone();
    opts.cdn_base_override = endpoints.cdn_base.clone();
    opts
}

/// Parameters for [`fetch_install_info`].
pub(crate) struct InstallInfoParams<'a> {
    pub app_name: &'a str,
    pub title: String,
    pub requested_platform: InstallPlatform,
    pub host: HostPlatform,
    pub has_mac_hint: bool,
    pub region: Region,
    pub query: &'a InstallInfoQuery,
    pub settings: &'a AppSettings,
    pub endpoints: &'a Endpoints,
}

/// Query Ribbit and TACT manifests to populate Irori's [`InstallInfo`].
///
/// If a macOS build was requested (or chosen as host default) and the CDN
/// product config reports no OSX build, transparently falls back to Windows.
pub(crate) async fn fetch_install_info(
    client: &reqwest::Client,
    params: InstallInfoParams<'_>,
) -> Result<InstallInfo> {
    let locale = bnet_locale(
        params.query.language.as_deref(),
        &params.settings.ui_language,
    );
    let (mut chosen_platform, mut target) =
        target_platform_for(params.requested_platform, params.host, params.has_mac_hint)?;
    let dummy_dir = PathBuf::new();

    let opts = build_install_options(
        params.app_name,
        params.region,
        target,
        locale.clone(),
        dummy_dir.clone(),
        params.settings,
        params.endpoints,
    );

    let title = params.title;
    let estimate = match installer::estimate_size(client, &opts).await {
        Ok(est) => est,
        Err(ApiError::UnsupportedPlatform { .. }) if target == TargetPlatform::MacOs => {
            chosen_platform = InstallPlatform::Windows;
            target = TargetPlatform::Windows;
            let fallback_opts = build_install_options(
                params.app_name,
                params.region,
                target,
                locale,
                dummy_dir,
                params.settings,
                params.endpoints,
            );
            installer::estimate_size(client, &fallback_opts)
                .await
                .with_context(|| format!("Could not fetch install info for {title}"))?
        }
        Err(err) => {
            return Err(anyhow::Error::new(err))
                .with_context(|| format!("Could not fetch install info for {title}"));
        }
    };

    let is_native = matches!(
        (params.host, chosen_platform),
        (HostPlatform::Windows, InstallPlatform::Windows)
            | (HostPlatform::Mac, InstallPlatform::Mac)
    );
    let languages = ordered_languages(&estimate.locale, &estimate.supported_locales);
    let sdl: Vec<SdlOption> = estimate
        .packs
        .into_iter()
        .map(|pack| SdlOption {
            id: pack.id,
            name: pack.title,
            tags: pack.tags,
            mandatory: pack.mandatory,
            default_selected: pack.default_selected,
        })
        .collect();

    Ok(InstallInfo {
        app_name: params.app_name.to_string(),
        title,
        platform: chosen_platform,
        download_size: estimate.download_bytes,
        disk_size: estimate.install_bytes,
        version: Some(estimate.version),
        languages,
        sdl,
        is_native,
        ..Default::default()
    })
}

/// Run `install_or_update` (optionally preceded by `verify_install` in repair
/// mode) while forwarding progress and cancellation to `ctx`.
pub(crate) async fn run_install_pipeline(
    client: &reqwest::Client,
    opts: &InstallOptions,
    repair_first: bool,
    ctx: &OpContext,
) -> Result<PipelineOutcome> {
    if ctx.cancel.is_cancelled() {
        return Ok(PipelineOutcome::Aborted);
    }

    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_token = ctx.cancel.clone();
    let cancel_flag_task = Arc::clone(&cancel_flag);
    let watcher = tokio::spawn(async move {
        cancel_token.cancelled().await;
        cancel_flag_task.store(true, Ordering::SeqCst);
    });

    if repair_first {
        (ctx.step)("Verifying installed files");
        let verify_progress = Arc::clone(&ctx.progress);
        let verify_step = Arc::clone(&ctx.step);
        let verify_meter = Arc::new(ProgressMeter::new());
        match installer::verify_install(client, opts, &cancel_flag, move |p| {
            forward_progress(p, &verify_meter, &verify_progress, &verify_step);
        })
        .await
        {
            Ok(report) if report.is_ok() => {
                watcher.abort();
                (ctx.progress)(InstallProgress {
                    percent: Some(100.0),
                    ..Default::default()
                });
                return Ok(PipelineOutcome::AlreadyIntact);
            }
            Ok(_) => {
                (ctx.step)("Repairing damaged or missing files");
            }
            Err(ApiError::Cancelled) => {
                watcher.abort();
                return Ok(PipelineOutcome::Aborted);
            }
            Err(err) => {
                tracing::warn!(
                    "Battle.net verify_install for {} failed ({err}); proceeding with repair pass",
                    opts.product
                );
            }
        }
    }

    let progress_sink = Arc::clone(&ctx.progress);
    let step_sink = Arc::clone(&ctx.step);
    let meter = Arc::new(ProgressMeter::new());
    let res = installer::install_or_update(client, opts, &cancel_flag, move |p| {
        forward_progress(p, &meter, &progress_sink, &step_sink);
    })
    .await;

    watcher.abort();

    match res {
        Ok(result) => Ok(PipelineOutcome::Installed(Box::new(result))),
        Err(ApiError::Cancelled) => Ok(PipelineOutcome::Aborted),
        Err(_) if ctx.cancel.is_cancelled() => Ok(PipelineOutcome::Aborted),
        Err(err) => Err(anyhow::Error::new(err)),
    }
}

pub(crate) enum PipelineOutcome {
    Installed(Box<InstallResult>),
    AlreadyIntact,
    Aborted,
}

struct MeterState {
    started_at: Option<Instant>,
    last_at: Option<Instant>,
    last_bytes: u64,
    ema_bps: f64,
}

pub(crate) struct ProgressMeter {
    inner: Mutex<MeterState>,
}

impl ProgressMeter {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(MeterState {
                started_at: None,
                last_at: None,
                last_bytes: 0,
                ema_bps: 0.0,
            }),
        }
    }

    fn sample(&self, bytes_done: u64, bytes_total: u64) -> (Option<u64>, Option<u64>) {
        let now = Instant::now();
        let mut st = self.inner.lock();
        let started = *st.started_at.get_or_insert(now);
        let last_at = st.last_at.unwrap_or(started);
        let dt = now.duration_since(last_at).as_secs_f64();
        let delta = bytes_done.saturating_sub(st.last_bytes);

        if dt >= 0.25 && delta > 0 {
            let instant_bps = delta as f64 / dt;
            st.ema_bps = if st.ema_bps <= 0.0 {
                instant_bps
            } else {
                st.ema_bps * 0.65 + instant_bps * 0.35
            };
            st.last_at = Some(now);
            st.last_bytes = bytes_done;
        } else if st.ema_bps <= 0.0 && bytes_done > 0 {
            let total_dt = now.duration_since(started).as_secs_f64();
            if total_dt >= 0.1 {
                st.ema_bps = bytes_done as f64 / total_dt;
            }
        }

        let speed = (st.ema_bps > 1.0).then_some(st.ema_bps.round() as u64);
        let eta = speed.and_then(|bps| {
            let remaining = bytes_total.saturating_sub(bytes_done);
            (bps > 0).then_some(remaining / bps)
        });
        (speed, eta)
    }
}

pub(crate) fn forward_progress(
    p: ApiProgress,
    meter: &ProgressMeter,
    progress_sink: &irori_core::ProgressSink,
    step_sink: &Arc<dyn Fn(&str) + Send + Sync>,
) {
    match p.phase {
        InstallPhase::Resolving => {
            (step_sink)("Resolving Battle.net build");
            (progress_sink)(InstallProgress {
                preparing: Some(Preparing {
                    stage: PrepareStage::FileLists,
                    done: p.files_done as u64,
                    total: p.files_total.max(1) as u64,
                }),
                ..Default::default()
            });
        }
        InstallPhase::Verifying => {
            (step_sink)("Verifying files");
            (progress_sink)(InstallProgress {
                preparing: Some(Preparing {
                    stage: PrepareStage::CheckingFiles,
                    done: p.files_done as u64,
                    total: p.files_total.max(1) as u64,
                }),
                ..Default::default()
            });
        }
        InstallPhase::Downloading => {
            (step_sink)("Downloading");
            let percent = if p.bytes_total > 0 {
                Some(
                    ((p.bytes_done as f64 / p.bytes_total as f64) * 100.0).clamp(0.0, 100.0) as f32,
                )
            } else {
                None
            };
            let (speed, eta_secs) = meter.sample(p.bytes_done, p.bytes_total);
            (progress_sink)(InstallProgress {
                percent,
                bytes_done: Some(p.bytes_done),
                bytes_total: Some(p.bytes_total),
                download_speed: speed,
                disk_speed: speed,
                eta_secs,
                ..Default::default()
            });
        }
        InstallPhase::Finalizing => {
            (step_sink)("Finalizing installation");
            (progress_sink)(InstallProgress {
                percent: Some(100.0),
                bytes_done: Some(p.bytes_total),
                bytes_total: Some(p.bytes_total),
                ..Default::default()
            });
        }
    }
}

/// Convert an [`InstallResult`] into a persisted [`InstalledRecord`], resolving
/// the launch executable from `product_config` (preserving any user-chosen
/// executable across updates when it still exists).
pub(crate) fn record_from_install_result(
    opts: &InstallOptions,
    title: String,
    result: &InstallResult,
    size: u64,
    previous: Option<&InstalledRecord>,
) -> InstalledRecord {
    let app_name = opts.product.as_str();
    let install_dir = opts.install_dir.as_path();
    let region = opts.region;
    let platform = install_platform_of(result.platform);
    let resolved = result
        .product_config
        .resolve_launch(install_dir, result.platform);
    let launch_arguments = resolved
        .as_ref()
        .map(|r| r.launch_arguments.clone())
        .unwrap_or_default();
    let (selected_packs, custom_packs) = match &opts.selected_pack_tags {
        Some(tags) => (normalize_pack_tags(tags), true),
        None => (
            previous
                .map(|p| p.selected_packs.clone())
                .unwrap_or_default(),
            previous.is_some_and(|p| p.custom_packs),
        ),
    };

    let mut rec = InstalledRecord {
        product_code: app_name.to_string(),
        uid: compat::install_uid(app_name),
        title: title.clone(),
        install_path: install_dir.to_string_lossy().into_owned(),
        platform,
        version: result.version.clone(),
        build_key: result.build_key.clone(),
        cdn_key: result.cdn_key.clone(),
        region: region.code().to_string(),
        locale: result.locale.clone(),
        executable: String::new(),
        launch_arguments,
        sso_arguments: result.product_config.sso_arguments.clone(),
        executable_source: ExecutableSource::Unknown,
        executable_ambiguous: false,
        executable_user_chosen: false,
        size,
        pinned_version: previous.is_some_and(|p| p.pinned_version),
        adopted: false,
        store_prefix: previous.and_then(|p| p.store_prefix.clone()),
        selected_packs,
        custom_packs,
    };

    if let Some(prev) = previous
        && prev.executable_user_chosen
        && let Some(prev_path) =
            store_helpers::resolve_in_install(&rec.install_path, &prev.executable)
        && prev_path.exists()
    {
        rec.executable = prev.executable.clone();
        rec.executable_source = ExecutableSource::UserChosen;
        rec.executable_user_chosen = true;
        return rec;
    }

    if let Some(r) = resolved {
        // For macOS bundles, keep the resolved Mach-O path (or .app bundle) relative to install_dir.
        let chosen = r.executable;
        rec.executable = relativize(install_dir, &chosen);
        rec.executable_source = ExecutableSource::Manifest;
        return rec;
    }

    let detected = irori_core_io::exe_detect::detect(
        install_dir,
        &DetectOptions::for_platform(platform).with_title(&title),
    );
    let prev_tuple = previous.map(|p| {
        (
            p.executable.as_str(),
            p.executable_source,
            p.executable_ambiguous,
            p.executable_user_chosen,
        )
    });
    let chosen = store_helpers::pick_updated_executable(install_dir, prev_tuple, &detected, true);
    rec.executable = chosen.path;
    rec.executable_source = chosen.source;
    rec.executable_ambiguous = chosen.ambiguous;
    rec.executable_user_chosen = chosen.user_chosen;
    rec
}

pub(crate) fn relativize(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

pub(crate) fn outcome_from_pipeline(p: PipelineOutcome) -> Outcome {
    match p {
        PipelineOutcome::Installed(_) | PipelineOutcome::AlreadyIntact => Outcome::Done,
        PipelineOutcome::Aborted => Outcome::Abort,
    }
}

#[cfg(test)]
mod tests;
