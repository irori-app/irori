//! Self-hosted ROM downloads (confined `read-write` handle, 60s chunk stall
//! timeout, `fs4` free-space precheck, `.part` atomic rename + cleanup guard,
//! SHA-256 verification), authenticated cover fetch, and `Emulator`/`Steam` checks.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::host_api::http_ext::{
    build_local_http_client, canonical_origin, validate_local_url,
};
use irori_extensions::host_api::media_sys::image_magic_ext;
use irori_extensions::host_api::validate_mediated_url;
use irori_extensions::{FileAccess, FileHandleStore, SecretsStore, TlsPolicy, WorkerKey};
use sha2::{Digest as _, Sha256};
use url::Url;

use crate::records::{ExtensionCoverFetch, ExtensionDownloadAuth, ExtensionRomDownload};

pub const ROM_STALL_TIMEOUT: Duration = Duration::from_secs(60);
pub const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
pub const COVER_TIMEOUT: Duration = Duration::from_secs(30);

struct PartCleanupGuard(PathBuf, bool);
impl Drop for PartCleanupGuard {
    fn drop(&mut self) {
        if self.1
            && self.0.exists()
            && let Err(e) = std::fs::remove_file(&self.0)
        {
            tracing::warn!("cleanup partial ROM {}: {e}", self.0.display());
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedRom {
    pub path: PathBuf,
    pub rel_path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmulatorLaunchCheck {
    Ready(PathBuf),
    MissingRom(String),
    NotPlayable(String),
}

pub struct RomDownloadCtx<'a> {
    pub wk: &'a WorkerKey,
    pub allowed_hosts: &'a [String],
    pub local_origins: &'a [String],
    pub tls_policy: TlsPolicy,
    pub tls_pins_path: Option<&'a Path>,
    pub files: &'a FileHandleStore,
    pub secrets: &'a SecretsStore,
}

async fn send_authed_get(
    raw_url: &str,
    auth: Option<&ExtensionDownloadAuth>,
    ctx: &RomDownloadCtx<'_>,
    client_timeout: Duration,
    connect_timeout: Duration,
    label: &str,
) -> Result<reqwest::Response> {
    let (url, client) = if !ctx.local_origins.is_empty()
        && let Ok(u) = validate_local_url(ctx.local_origins, raw_url)
    {
        let origin = canonical_origin(&u);
        let pin_ctx = ctx.tls_pins_path.map(|p| (p, origin.as_str()));
        (
            u,
            build_local_http_client(client_timeout, ctx.tls_policy, pin_ctx)?,
        )
    } else {
        (
            validate_mediated_url(ctx.allowed_hosts, false, raw_url)?,
            irori_extensions::build_mediated_http_client(client_timeout)?,
        )
    };
    let mut rb = client.get(url.clone());
    if let Some(a) = auth {
        let declared = Url::parse(a.origin.trim()).context("invalid auth origin")?;
        ensure!(
            canonical_origin(&declared) == canonical_origin(&url),
            "auth origin mismatch"
        );
        let secret = ctx
            .secrets
            .get(ctx.wk, &a.secret)?
            .with_context(|| format!("missing secret '{}'", a.secret))?;
        let val = match a.scheme.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => format!("{s} {secret}"),
            None => secret,
        };
        let name = reqwest::header::HeaderName::from_bytes(a.header.trim().as_bytes())
            .context("invalid header")?;
        rb = rb.header(
            name,
            reqwest::header::HeaderValue::from_str(&val).context("invalid header value")?,
        );
    }
    let resp = tokio::time::timeout(connect_timeout, rb.send())
        .await
        .map_err(|_| anyhow::anyhow!("{label} stalled"))?
        .map_err(|_| anyhow::anyhow!("{label} transport failed"))?;
    ensure!(
        resp.status().is_success(),
        "{label} returned HTTP {}",
        resp.status().as_u16()
    );
    Ok(resp)
}

pub async fn download_rom(
    spec: &ExtensionRomDownload,
    ctx: &RomDownloadCtx<'_>,
    cancel: CancellationToken,
    stall_timeout: Option<Duration>,
) -> Result<DownloadedRom> {
    let fname = spec.filename.trim();
    ensure!(
        !fname.is_empty()
            && fname != "."
            && fname != ".."
            && !fname.contains(['/', '\\', '\0'])
            && !fname.chars().any(char::is_control),
        "invalid ROM filename"
    );
    let rel_path = match spec
        .rel_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(d) => format!("{d}/{fname}"),
        None => fname.to_owned(),
    };
    let (grant, dest) =
        ctx.files
            .resolve_confined(&ctx.wk.ext_id, &spec.handle_id, Some(&rel_path), true)?;
    ensure!(
        grant.access == FileAccess::ReadWrite,
        "ROM handle lacks read-write access"
    );
    let parent = dest.parent().context("ROM destination has no parent")?;
    if let Some(need) = spec.size_bytes {
        ensure!(
            fs4::available_space(parent).context("check free space")? >= need,
            "insufficient disk space"
        );
    }
    let stall = stall_timeout.unwrap_or(ROM_STALL_TIMEOUT);
    let mut resp = send_authed_get(
        &spec.url,
        spec.auth.as_ref(),
        ctx,
        Duration::from_secs(3600),
        stall,
        "ROM download",
    )
    .await?;

    let part = parent.join(format!(".{fname}.{}.part", std::process::id()));
    let mut guard = PartCleanupGuard(part.clone(), true);
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .context("create .part")?;
    let (mut hasher, mut total) = (Sha256::new(), 0u64);
    loop {
        if cancel.is_cancelled() {
            bail!("ROM download cancelled");
        }
        let chunk = tokio::time::timeout(stall, resp.chunk())
            .await
            .map_err(|_| anyhow::anyhow!("ROM download stalled after {}s", stall.as_secs()))?
            .map_err(|_| anyhow::anyhow!("ROM stream failed"))?;
        let Some(bytes) = chunk else { break };
        hasher.update(&bytes);
        out.write_all(&bytes).context("write ROM chunk")?;
        total = total.saturating_add(bytes.len() as u64);
    }
    out.sync_all().context("flush ROM .part")?;
    drop(out);
    let actual = hex::encode(hasher.finalize());
    if let Some(exp) = spec
        .sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ensure!(actual.eq_ignore_ascii_case(exp), "ROM SHA-256 mismatch");
    }
    std::fs::rename(&part, &dest).context("finalize ROM file")?;
    guard.1 = false;
    Ok(DownloadedRom {
        path: dest,
        rel_path,
        bytes: total,
        sha256: actual,
    })
}

pub fn uninstall_rom_file(
    files: &FileHandleStore,
    ext_id: &str,
    handle_id: &str,
    rom_rel: &str,
) -> Result<bool> {
    let (grant, path) = files.resolve_confined(ext_id, handle_id, Some(rom_rel), false)?;
    ensure!(
        grant.access == FileAccess::ReadWrite && path != grant.path,
        "invalid ROM uninstall target"
    );
    let m = std::fs::symlink_metadata(&path)?;
    ensure!(
        !m.file_type().is_symlink() && m.is_file(),
        "ROM target must be a regular file"
    );
    std::fs::remove_file(&path)?;
    Ok(true)
}

pub async fn fetch_authenticated_cover(
    spec: &ExtensionCoverFetch,
    ctx: &RomDownloadCtx<'_>,
) -> Result<(Vec<u8>, &'static str)> {
    let mut resp = send_authed_get(
        &spec.url,
        spec.auth.as_ref(),
        ctx,
        COVER_TIMEOUT,
        COVER_TIMEOUT,
        "cover fetch",
    )
    .await?;
    let mut buf = Vec::new();
    while let Some(c) = resp
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("cover stream failed"))?
    {
        ensure!(
            buf.len().saturating_add(c.len()) <= MAX_COVER_BYTES,
            "cover exceeds 4 MiB"
        );
        buf.extend_from_slice(&c);
    }
    let ext = image_magic_ext(&buf).context("unsupported cover image format")?;
    Ok((buf, ext))
}

pub fn validate_emulator_launch(
    files: &FileHandleStore,
    ext_id: &str,
    emulator_id: &str,
    handle_id: &str,
    rom_path: &str,
) -> EmulatorLaunchCheck {
    if emulator_id.trim().is_empty() {
        return EmulatorLaunchCheck::NotPlayable("missing emulator_id".into());
    }
    match files.resolve_confined(ext_id, handle_id, Some(rom_path), false) {
        Ok((_, path)) => match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && !m.file_type().is_symlink() => EmulatorLaunchCheck::Ready(path),
            _ => EmulatorLaunchCheck::MissingRom(format!("ROM file not found: {rom_path}")),
        },
        Err(e) => {
            let not_found = e.chain().any(|c| {
                c.downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
            });
            let msg = format!("{e:#}");
            if not_found || msg.contains("No such file") || msg.contains("not found") {
                EmulatorLaunchCheck::MissingRom(msg)
            } else {
                EmulatorLaunchCheck::NotPlayable(msg)
            }
        }
    }
}

pub fn validate_steam_launch(app_id: &str) -> Result<String> {
    let t = app_id.trim();
    ensure!(
        (1..=12).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit()),
        "invalid Steam app_id '{app_id}'"
    );
    Ok(format!("steam://rungameid/{t}"))
}
