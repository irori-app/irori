//! Typed `--json` CLI wrapper around the external `aurelia` executable.
//!
//! Security and efficiency invariants:
//! - Uses `irori_core::process::CommandSpec` with explicit timeouts, bounded
//!   output capture, and cancellation via `CancellationToken`.
//! - Never passes Steam tokens, passwords, or cookies in CLI arguments or env.
//! - Streams intermediate stderr NDJSON `progress` events into `ProgressSink`.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::install::{InstallProgress, ProgressSink, SyncDirection};
use irori_core::process::{self, CancellationToken, CommandSpec, RunOptions, Stream};
use irori_core::{OpContext, host};
use serde::Deserialize;
use serde_json::Value;

use super::download::LocatedAurelia;

/// Timeout for fast metadata and query commands (`capabilities`, `list`, `info`,
/// `workshop browse/info/list/status/unsubscribe`).
const QUERY_TIMEOUT: Duration = Duration::from_secs(45);

/// Timeout for heavier non-streaming commands (`uninstall`, `cloud sync`).
const OP_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Cap per-stream output captured in memory (4 MiB for large `list` JSON).
const CAPTURE_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Wrapper for executing `aurelia --json ...` commands.
#[derive(Debug, Clone)]
pub struct AureliaClient {
    program: PathBuf,
    on_host: bool,
}

impl AureliaClient {
    pub fn from_located(located: &LocatedAurelia) -> Self {
        Self {
            program: located.path.clone(),
            on_host: located.on_host,
        }
    }

    pub fn from_path(program: PathBuf) -> Self {
        Self {
            program,
            on_host: false,
        }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    fn base_spec(&self, args: impl IntoIterator<Item = OsString>) -> CommandSpec {
        let spec = CommandSpec::new(&self.program).arg("--json").args(args);
        if self.on_host {
            host::flatpak_spawn(spec, true)
        } else {
            spec
        }
    }

    /// Build a `CommandSpec` for launching a game via `aurelia play`.
    /// Never includes credentials in arguments.
    pub fn play_command(
        &self,
        app_id: u32,
        proton: Option<&str>,
        use_steam_bridge: bool,
    ) -> CommandSpec {
        let mut spec = CommandSpec::new(&self.program)
            .arg("play")
            .arg(app_id.to_string());
        if let Some(runner) = proton.filter(|s| !s.trim().is_empty()) {
            spec = spec.arg("--proton").arg(runner);
        }
        if use_steam_bridge {
            spec = spec.arg("--steam");
        }
        if self.on_host {
            host::flatpak_spawn(spec, true)
        } else {
            spec
        }
    }

    async fn run_json_query<T: serde::de::DeserializeOwned>(
        &self,
        args: Vec<OsString>,
        cancel: Option<CancellationToken>,
        what: &str,
    ) -> Result<T> {
        let spec = self.base_spec(args);
        let mut opts = RunOptions {
            capture_limit: Some(CAPTURE_LIMIT_BYTES),
            ..Default::default()
        };
        if let Some(token) = cancel {
            opts = opts.cancel(token);
        }
        let (output, timed_out) = process::run_with_timeout(&spec, opts, QUERY_TIMEOUT)
            .await
            .with_context(|| format!("Running Aurelia ({what}) failed"))?;
        if timed_out {
            bail!("Aurelia ({what}) timed out");
        }
        if output.aborted {
            bail!("Aurelia ({what}) cancelled");
        }
        parse_command_json(&output.stdout, &output.stderr, output.code, what)
    }

    async fn run_streaming_op(
        &self,
        args: Vec<OsString>,
        ctx: &OpContext,
        what: &str,
    ) -> Result<String> {
        let spec = self.base_spec(args);
        let progress = ctx.progress.clone();
        let step = ctx.step.clone();
        let opts = RunOptions {
            capture_limit: Some(CAPTURE_LIMIT_BYTES),
            cancel: Some(ctx.cancel.clone()),
            log_file: ctx.log_file.clone(),
            ..Default::default()
        }
        .on_line(move |stream, line| {
            if stream == Stream::Stderr {
                handle_progress_line(line, &progress, step.as_ref());
            }
        });
        // `run` respects `ctx.cancel` and kills the process group on cancellation.
        let output = process::run(&spec, opts)
            .await
            .with_context(|| format!("Running Aurelia ({what}) failed"))?;
        if output.aborted {
            bail!("Operation cancelled");
        }
        if output.code != Some(0) {
            let msg = extract_error_message(&output.stdout, &output.stderr, output.code);
            bail!("{msg}");
        }
        Ok(output.stdout)
    }

    /// `aurelia --json capabilities`
    pub async fn capabilities(&self) -> Result<AureliaCapabilities> {
        self.run_json_query(vec![OsString::from("capabilities")], None, "capabilities")
            .await
    }

    /// `aurelia --json list [--installed] [--check-updates]`
    pub async fn list(&self, installed: bool, check_updates: bool) -> Result<Vec<AureliaGame>> {
        let mut args = vec![OsString::from("list")];
        if installed {
            args.push(OsString::from("--installed"));
        }
        if check_updates {
            args.push(OsString::from("--check-updates"));
        }
        self.run_json_query(args, None, "list").await
    }

    /// `aurelia --json info <app_id> [--extended]`
    pub async fn info(&self, app_id: u32, extended: bool) -> Result<AureliaGameInfo> {
        let mut args = vec![OsString::from("info"), OsString::from(app_id.to_string())];
        if extended {
            args.push(OsString::from("--extended"));
        }
        self.run_json_query(args, None, "info").await
    }

    /// `aurelia --json install --dry-run <app_id> [--platform <platform>]`
    pub async fn install_dry_run(
        &self,
        app_id: u32,
        platform: Option<&str>,
    ) -> Result<AureliaInstallEstimate> {
        let mut args = vec![
            OsString::from("install"),
            OsString::from("--dry-run"),
            OsString::from(app_id.to_string()),
        ];
        if let Some(p) = platform {
            args.push(OsString::from("--platform"));
            args.push(OsString::from(p));
        }
        self.run_json_query(args, None, "install --dry-run").await
    }

    /// `aurelia --json install <app_id> [--library <path>] [--platform <p>] [--language <l>]`
    pub async fn install(
        &self,
        app_id: u32,
        library: Option<&Path>,
        platform: Option<&str>,
        language: Option<&str>,
        ctx: &OpContext,
    ) -> Result<()> {
        let mut args = vec![
            OsString::from("install"),
            OsString::from(app_id.to_string()),
        ];
        if let Some(lib) = library
            && !lib.as_os_str().is_empty()
        {
            args.push(OsString::from("--library"));
            args.push(lib.as_os_str().to_os_string());
        }
        if let Some(p) = platform {
            args.push(OsString::from("--platform"));
            args.push(OsString::from(p));
        }
        if let Some(lang) = language.filter(|l| !l.trim().is_empty()) {
            args.push(OsString::from("--language"));
            args.push(OsString::from(lang));
        }
        self.run_streaming_op(args, ctx, "install").await?;
        Ok(())
    }

    /// `aurelia --json update` (list installed games with updates available)
    pub async fn updatable_games(&self) -> Result<Vec<AureliaUpdateEntry>> {
        let resp: AureliaUpdateCheckResponse = self
            .run_json_query(vec![OsString::from("update")], None, "update check")
            .await?;
        Ok(resp.updates)
    }

    /// `aurelia --json update <app_id>`
    pub async fn update(&self, app_id: u32, ctx: &OpContext) -> Result<()> {
        let args = vec![OsString::from("update"), OsString::from(app_id.to_string())];
        self.run_streaming_op(args, ctx, "update").await?;
        Ok(())
    }

    /// `aurelia --json verify <app_id>`
    pub async fn verify(&self, app_id: u32, ctx: &OpContext) -> Result<()> {
        let args = vec![OsString::from("verify"), OsString::from(app_id.to_string())];
        self.run_streaming_op(args, ctx, "verify").await?;
        Ok(())
    }

    /// `aurelia --json uninstall <app_id> [--delete-prefix]`
    pub async fn uninstall(&self, app_id: u32, delete_prefix: bool) -> Result<()> {
        let mut args = vec![
            OsString::from("uninstall"),
            OsString::from(app_id.to_string()),
        ];
        if delete_prefix {
            args.push(OsString::from("--delete-prefix"));
        }
        let spec = self.base_spec(args);
        let opts = RunOptions {
            capture_limit: Some(CAPTURE_LIMIT_BYTES),
            ..Default::default()
        };
        let (output, timed_out) = process::run_with_timeout(&spec, opts, OP_TIMEOUT)
            .await
            .context("Running Aurelia (uninstall) failed")?;
        if timed_out {
            bail!("Aurelia (uninstall) timed out");
        }
        if output.code != Some(0) {
            bail!(extract_error_message(
                &output.stdout,
                &output.stderr,
                output.code
            ));
        }
        Ok(())
    }

    /// `aurelia --json cloud sync <app_id> [--down|--up] [--resolve cloud|local] [--path <p>]`
    pub async fn cloud_sync(
        &self,
        app_id: u32,
        direction: SyncDirection,
        save_path: Option<&Path>,
        ctx: &OpContext,
    ) -> Result<AureliaCloudSyncResult> {
        let mut args = vec![
            OsString::from("cloud"),
            OsString::from("sync"),
            OsString::from(app_id.to_string()),
        ];
        match direction {
            SyncDirection::Auto => {}
            SyncDirection::Download => args.push(OsString::from("--down")),
            SyncDirection::Upload => args.push(OsString::from("--up")),
            SyncDirection::ForceDownload => {
                args.push(OsString::from("--down"));
                args.push(OsString::from("--resolve"));
                args.push(OsString::from("cloud"));
            }
            SyncDirection::ForceUpload => {
                args.push(OsString::from("--up"));
                args.push(OsString::from("--resolve"));
                args.push(OsString::from("local"));
            }
        }
        if let Some(p) = save_path
            && !p.as_os_str().is_empty()
        {
            args.push(OsString::from("--path"));
            args.push(p.as_os_str().to_os_string());
        }
        let spec = self.base_spec(args);
        let opts = RunOptions {
            capture_limit: Some(CAPTURE_LIMIT_BYTES),
            cancel: Some(ctx.cancel.clone()),
            log_file: ctx.log_file.clone(),
            ..Default::default()
        };
        let (output, timed_out) = process::run_with_timeout(&spec, opts, OP_TIMEOUT)
            .await
            .context("Running Aurelia (cloud sync) failed")?;
        if timed_out {
            bail!("Cloud sync timed out");
        }
        if output.aborted {
            bail!("Cloud sync cancelled");
        }
        parse_command_json(&output.stdout, &output.stderr, output.code, "cloud sync")
    }

    /// `aurelia --json workshop browse <app_id> [--search <q>] [--sort <sort>] [--count <n>] [--cursor <c>]`
    pub async fn workshop_browse(
        &self,
        app_id: u32,
        search: Option<&str>,
        sort: Option<&str>,
        count: u32,
        cursor: &str,
    ) -> Result<AureliaWorkshopBrowsePage> {
        let mut args = vec![
            OsString::from("workshop"),
            OsString::from("browse"),
            OsString::from(app_id.to_string()),
            OsString::from("--count"),
            OsString::from(count.clamp(1, 100).to_string()),
            OsString::from("--cursor"),
            OsString::from(if cursor.is_empty() { "*" } else { cursor }),
        ];
        if let Some(q) = search.map(str::trim).filter(|q| !q.is_empty()) {
            args.push(OsString::from("--search"));
            args.push(OsString::from(q));
        }
        if let Some(s) = sort.filter(|s| !s.is_empty()) {
            args.push(OsString::from("--sort"));
            args.push(OsString::from(s));
        }
        self.run_json_query(args, None, "workshop browse").await
    }

    /// `aurelia --json workshop info <id...>`
    pub async fn workshop_info(&self, ids: &[u64]) -> Result<Vec<AureliaWorkshopItem>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![OsString::from("workshop"), OsString::from("info")];
        for id in ids {
            args.push(OsString::from(id.to_string()));
        }
        self.run_json_query(args, None, "workshop info").await
    }

    /// `aurelia --json workshop list <app_id>`
    pub async fn workshop_list(&self, app_id: u32) -> Result<Vec<AureliaWorkshopItem>> {
        let args = vec![
            OsString::from("workshop"),
            OsString::from("list"),
            OsString::from(app_id.to_string()),
        ];
        self.run_json_query(args, None, "workshop list").await
    }

    /// `aurelia --json workshop install <id...>`
    pub async fn workshop_install(&self, ids: &[u64], ctx: &OpContext) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut args = vec![OsString::from("workshop"), OsString::from("install")];
        for id in ids {
            args.push(OsString::from(id.to_string()));
        }
        self.run_streaming_op(args, ctx, "workshop install").await?;
        Ok(())
    }

    /// `aurelia --json workshop uninstall <id...>`
    pub async fn workshop_uninstall(&self, ids: &[u64]) -> Result<Vec<u64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![OsString::from("workshop"), OsString::from("uninstall")];
        for id in ids {
            args.push(OsString::from(id.to_string()));
        }
        let resp: WorkshopUninstalledResponse = self
            .run_json_query(args, None, "workshop uninstall")
            .await?;
        Ok(resp.uninstalled)
    }

    /// `aurelia --json workshop subscribe [--install] <id...>`
    pub async fn workshop_subscribe(
        &self,
        ids: &[u64],
        install: bool,
        ctx: &OpContext,
    ) -> Result<Vec<u64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![OsString::from("workshop"), OsString::from("subscribe")];
        if install {
            args.push(OsString::from("--install"));
        }
        for id in ids {
            args.push(OsString::from(id.to_string()));
        }
        let stdout = self
            .run_streaming_op(args, ctx, "workshop subscribe")
            .await?;
        let resp: WorkshopSubscribedResponse = irori_core::json_store::from_str(stdout.trim())
            .context("Couldn't parse Aurelia workshop subscribe response")?;
        Ok(resp.subscribed)
    }

    /// `aurelia --json workshop unsubscribe <id...>`
    pub async fn workshop_unsubscribe(&self, ids: &[u64]) -> Result<Vec<u64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![OsString::from("workshop"), OsString::from("unsubscribe")];
        for id in ids {
            args.push(OsString::from(id.to_string()));
        }
        let resp: WorkshopUnsubscribedResponse = self
            .run_json_query(args, None, "workshop unsubscribe")
            .await?;
        Ok(resp.unsubscribed)
    }

    /// `aurelia --json workshop status <app_id>`
    pub async fn workshop_status(&self, app_id: u32) -> Result<Vec<AureliaWorkshopStatusItem>> {
        let args = vec![
            OsString::from("workshop"),
            OsString::from("status"),
            OsString::from(app_id.to_string()),
        ];
        let resp: WorkshopStatusResponse =
            self.run_json_query(args, None, "workshop status").await?;
        Ok(resp.items)
    }
}

fn handle_progress_line(line: &str, progress: &ProgressSink, step: &(dyn Fn(&str) + Send + Sync)) {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return;
    }
    let Ok(val) = irori_core::json_store::from_str::<Value>(trimmed) else {
        return;
    };
    if val.get("event").and_then(Value::as_str) != Some("progress") {
        return;
    }
    if let Some(state) = val.get("state").and_then(Value::as_str) {
        let label = match state {
            "queued" => "Queued",
            "verifying" => "Verifying files",
            "moving" => "Finalizing",
            _ => "Downloading",
        };
        step(label);
    }
    let done = val.get("bytes_downloaded").and_then(Value::as_u64);
    let total = val.get("total_bytes").and_then(Value::as_u64);
    let percent = val
        .get("percent")
        .and_then(Value::as_f64)
        .map(|p| (p as f32).clamp(0.0, 100.0))
        .or_else(|| match (done, total) {
            (Some(d), Some(t)) if t > 0 => {
                Some(((d as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32)
            }
            _ => None,
        });
    let speed = val
        .get("speed_bps")
        .or_else(|| val.get("bytes_per_sec"))
        .and_then(Value::as_f64)
        .map(|v| v.max(0.0) as u64);
    let eta = val.get("eta_seconds").and_then(Value::as_u64);
    progress(InstallProgress {
        percent,
        bytes_done: done,
        bytes_total: total,
        eta_secs: eta,
        download_speed: speed,
        ..Default::default()
    });
}

fn parse_command_json<T: serde::de::DeserializeOwned>(
    stdout: &str,
    stderr: &str,
    code: Option<i32>,
    what: &str,
) -> Result<T> {
    if code != Some(0) {
        bail!(extract_error_message(stdout, stderr, code));
    }
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        bail!("Aurelia returned empty output for {what}");
    }
    irori_core::json_store::from_str(trimmed)
        .with_context(|| format!("Couldn't parse Aurelia JSON output for {what}"))
}

fn extract_error_message(stdout: &str, stderr: &str, code: Option<i32>) -> String {
    for stream in [stderr, stdout] {
        for line in stream.lines().rev() {
            let trimmed = line.trim();
            if trimmed.starts_with('{')
                && let Ok(v) = irori_core::json_store::from_str::<Value>(trimmed)
                && let Some(msg) = v
                    .get("error")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
            {
                return format!("Aurelia: {msg}");
            }
        }
    }
    let code_label = code.map_or_else(|| "signal".to_string(), |c| c.to_string());
    let plain = stderr.trim();
    if !plain.is_empty() {
        return format!("Aurelia failed (exit {code_label}): {plain}");
    }
    format!("Aurelia exited with status {code_label}")
}

/// Output of `aurelia --json capabilities`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCapabilities {
    pub version: String,
    pub schema: u32,
    pub features: Vec<String>,
    pub events: Vec<String>,
}

/// Entry returned by `aurelia --json list`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaGame {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_minutes: Option<u32>,
    pub is_installed: bool,
    pub install_path: Option<String>,
    pub update_available: bool,
    pub active_branch: String,
    pub is_owned: bool,
    pub is_family_shared: bool,
    pub platform: Option<String>,
}

/// Output of `aurelia --json info <app_id> [--extended]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaGameInfo {
    pub app_id: u32,
    pub name: String,
    pub categories: Vec<String>,
    pub genres: Vec<String>,
    pub drm_notice: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// Output of `aurelia --json install --dry-run <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaInstallEstimate {
    pub app_id: u32,
    pub platform: String,
    pub download_size: u64,
    pub disk_size: u64,
    pub depot_count: usize,
    pub languages: Vec<String>,
    pub default_language: Option<String>,
    pub installed_language: Option<String>,
}

/// Entry inside `aurelia --json update` response.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaUpdateEntry {
    pub app_id: u32,
    pub name: String,
    pub active_branch: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AureliaUpdateCheckResponse {
    updates: Vec<AureliaUpdateEntry>,
}

/// One conflict entry reported by `aurelia --json cloud sync`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCloudConflict {
    pub filename: String,
    pub local_path: String,
    pub local_size: u64,
    pub local_timestamp: u64,
    pub cloud_size: u64,
    pub cloud_timestamp: u64,
}

/// Output of `aurelia --json cloud sync <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCloudSyncResult {
    pub app_id: u32,
    pub direction: String,
    pub remote_root: String,
    pub status: String,
    pub downloaded: Vec<String>,
    pub uploaded: Vec<String>,
    pub conflicts: Vec<AureliaCloudConflict>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

/// One Steam Workshop item returned by `aurelia --json workshop {browse,info,list}`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopItem {
    pub id: u64,
    pub app_id: u32,
    pub creator: u64,
    pub title: String,
    pub hcontent_file: u64,
    pub file_url: String,
    pub file_size: u64,
    pub time_created: i64,
    pub time_updated: i64,
    pub children: Vec<u64>,
    pub preview_url: String,
    pub previews: Vec<String>,
    pub short_description: String,
    pub tags: Vec<String>,
    pub creator_id: String,
    pub creator_name: String,
    pub subscriptions: u32,
    pub lifetime_subscriptions: u32,
    pub favorited: u32,
    pub views: u32,
    pub votes_up: u32,
    pub votes_down: u32,
    pub vote_score: f32,
}

/// Output of `aurelia --json workshop browse <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopBrowsePage {
    pub app_id: u32,
    pub total: u32,
    pub next_cursor: String,
    pub items: Vec<AureliaWorkshopItem>,
}

/// Entry inside `aurelia --json workshop status <app_id>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopStatusItem {
    pub id: u64,
    pub title: String,
    pub installed: bool,
    pub subscribed: bool,
    pub update_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkshopStatusResponse {
    items: Vec<AureliaWorkshopStatusItem>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkshopSubscribedResponse {
    subscribed: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkshopUnsubscribedResponse {
    unsubscribed: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WorkshopUninstalledResponse {
    uninstalled: Vec<u64>,
}
