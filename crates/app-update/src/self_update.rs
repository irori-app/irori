//! Installing Irori's own update, only where nothing else does: the
//! AppImage, the Linux tarball, the macOS app, and the Windows zip, portable
//! zip and setup ([`crate::app_update::InstallKind::Manual`]). Package managers (Flatpak,
//! distribution packages, Homebrew, Scoop, winget) keep updating their own
//! installs; Irori never touches those.
//!
//! An update is only installed when it can be checked: the release's
//! `SHA256SUMS` must list the package, the download must match it, and when
//! GitHub states the asset's own digest that must agree too. On macOS the new
//! app's signature must verify, from the same team as the running one when
//! that is signed by a team.
//!
//! The running program is never replaced in place. The package is unpacked
//! beside the install (`.irori-update`, so moving it in is a rename on one
//! disk) and the swap waits for a restart: Irori starts a copy of itself
//! with [`HELPER_FLAG`], quits, and that helper, once Irori is gone, renames
//! each file aside (`<name>.irori-old`, kept until the next update) and the
//! new one in, then starts the new Irori. When that one fails to start, the
//! helper puts the old files back and starts the old Irori, which says so.
//! The Windows setup installs itself instead: the helper runs it silently.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::{cmd_spec::CancellationToken, install::ProgressSink};
use irori_runtime::download::{self, DigestKind};
use serde::{Deserialize, Serialize};

/// The argument that makes Irori swap in a staged update.
pub const HELPER_FLAG: &str = "--apply-update";
/// GitHub's release of one tag, with its assets.
pub const RELEASE_BY_TAG: &str = "https://api.github.com/repos/irori-app/irori/releases/tags/v";
/// Where release downloads come from.
pub const DOWNLOADS: &str = "https://github.com/irori-app/irori/releases/download/";
/// The checksums every release publishes (`.github/workflows/release.yml`).
const SUMS: &str = "SHA256SUMS";
/// The folder beside the install that holds an unpacked update.
const STAGE_DIR: &str = ".irori-update";
/// What a replaced file is renamed to, kept until the next update.
const OLD_SUFFIX: &str = ".irori-old";
/// How long the new Irori has to show it starts before the helper puts the
/// old one back.
const START_WITHIN: Duration = Duration::from_secs(15);

/// How this install is laid out, which decides what an update replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Layout {
    /// One AppImage file.
    AppImage { file: PathBuf },
    /// The Linux tarball's programs, wherever the user put them.
    Tarball { dir: PathBuf },
    /// `Irori.app`.
    MacApp { bundle: PathBuf },
    /// The Windows zip, unpacked or installed with its `install.ps1`.
    WindowsZip { dir: PathBuf },
    /// The portable Windows zip.
    WindowsPortable { dir: PathBuf },
    /// Installed by the Windows setup, which installs its updates itself.
    WindowsSetup { dir: PathBuf },
}

/// Which self-updatable package format this install uses, without exposing
/// filesystem paths to the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfUpdateChannel {
    AppImage,
    Tarball,
    MacApp,
    WindowsZip,
    WindowsPortable,
    WindowsSetup,
}

impl Layout {
    /// The package format corresponding to this layout.
    pub fn channel(&self) -> SelfUpdateChannel {
        match self {
            Layout::AppImage { .. } => SelfUpdateChannel::AppImage,
            Layout::Tarball { .. } => SelfUpdateChannel::Tarball,
            Layout::MacApp { .. } => SelfUpdateChannel::MacApp,
            Layout::WindowsZip { .. } => SelfUpdateChannel::WindowsZip,
            Layout::WindowsPortable { .. } => SelfUpdateChannel::WindowsPortable,
            Layout::WindowsSetup { .. } => SelfUpdateChannel::WindowsSetup,
        }
    }
}

/// The systems Irori is packaged for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::Mac)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else {
            None
        }
    }
}

/// What [`layout`] looks at.
#[derive(Debug, Clone)]
pub struct Probe<'a> {
    pub exe: &'a Path,
    pub os: Os,
    /// `$APPIMAGE`, which the AppImage runtime sets to the file it runs.
    pub appimage: Option<&'a Path>,
    /// `$APPDIR`, the mounted directory holding the AppImage's own binaries.
    pub appdir: Option<&'a Path>,
    /// `install.ini` beside the program says the Windows setup installed it.
    pub setup: bool,
    /// The `portable` marker beside the program.
    pub portable: bool,
}

/// The layout of an install, `None` where Irori can't update it.
pub fn layout(probe: &Probe) -> Option<Layout> {
    let dir = probe.exe.parent()?.to_path_buf();
    Some(match probe.os {
        Os::Linux => match (probe.appimage, probe.appdir) {
            (Some(file), Some(appdir))
                if file.is_absolute()
                    && appdir.is_absolute()
                    && appdir.parent().is_some()
                    && !appdir.components().any(|c| {
                        matches!(
                            c,
                            std::path::Component::ParentDir | std::path::Component::CurDir
                        )
                    })
                    && probe.exe.starts_with(appdir) =>
            {
                Layout::AppImage {
                    file: file.to_path_buf(),
                }
            }
            _ => Layout::Tarball { dir },
        },
        Os::Mac => {
            // `Irori.app/Contents/MacOS/irori`.
            let contents = dir.parent()?;
            let bundle = contents.parent()?;
            let is_app = dir.file_name()? == "MacOS"
                && contents.file_name()? == "Contents"
                && bundle.extension()? == "app";
            if !is_app {
                return None;
            }
            Layout::MacApp {
                bundle: bundle.to_path_buf(),
            }
        }
        Os::Windows if probe.setup => Layout::WindowsSetup { dir },
        Os::Windows if probe.portable => Layout::WindowsPortable { dir },
        Os::Windows => Layout::WindowsZip { dir },
    })
}

/// This install's layout.
pub fn detect() -> Option<Layout> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let dir = exe.parent()?;
    let setup = std::fs::read_to_string(dir.join("install.ini"))
        .is_ok_and(|ini| ini.to_ascii_lowercase().contains("channel=setup"));
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let appdir = std::env::var_os("APPDIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map(|d| std::fs::canonicalize(&d).unwrap_or(d));
    layout(&Probe {
        exe: &exe,
        os: Os::current()?,
        appimage: appimage.as_deref(),
        appdir: appdir.as_deref(),
        setup,
        portable: irori_core::paths::is_portable(),
    })
}

impl Layout {
    /// The release asset this layout installs from, as `package.py` names
    /// it; `None` for an architecture no package is built for.
    pub fn asset(&self, version: &str, arch: &str) -> Option<String> {
        let arm = match arch {
            "x86_64" => false,
            "aarch64" => true,
            _ => return None,
        };
        let suffix = if arm { "-arm64" } else { "" };
        Some(match self {
            Layout::AppImage { .. } => {
                format!(
                    "Irori-{version}-{}.AppImage",
                    if arm { "aarch64" } else { "x86_64" }
                )
            }
            Layout::Tarball { .. } => format!("Irori-{version}-linux{suffix}.tar.gz"),
            Layout::MacApp { .. } => {
                format!(
                    "Irori-{version}-macos-{}.zip",
                    if arm { "arm64" } else { "x86_64" }
                )
            }
            Layout::WindowsZip { .. } => format!("Irori-{version}-windows{suffix}.zip"),
            Layout::WindowsPortable { .. } => {
                format!("Irori-{version}-windows{suffix}-portable.zip")
            }
            Layout::WindowsSetup { .. } => format!("Irori-{version}-windows{suffix}-setup.exe"),
        })
    }

    /// Where the update is unpacked: beside what it replaces, on one disk.
    fn stage_dir(&self) -> Option<PathBuf> {
        let parent = match self {
            Layout::AppImage { file } => file.parent()?.to_path_buf(),
            Layout::MacApp { bundle } => bundle.parent()?.to_path_buf(),
            Layout::Tarball { dir }
            | Layout::WindowsZip { dir }
            | Layout::WindowsPortable { dir }
            | Layout::WindowsSetup { dir } => dir.clone(),
        };
        Some(parent.join(STAGE_DIR))
    }

    /// The program that starts Irori once the update is in.
    pub fn program(&self) -> PathBuf {
        match self {
            Layout::AppImage { file } => file.clone(),
            Layout::Tarball { dir } => dir.join("irori"),
            Layout::MacApp { bundle } => bundle.join("Contents/MacOS/irori"),
            Layout::WindowsZip { dir }
            | Layout::WindowsPortable { dir }
            | Layout::WindowsSetup { dir } => dir.join("irori.exe"),
        }
    }
}

/// The SHA-256 `SHA256SUMS` lists for `name`, by name only.
pub fn expected_digest(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (digest, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        (file == name && digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| digest.to_ascii_lowercase())
    })
}

#[derive(Debug, Clone, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>`, which GitHub computes when the asset is uploaded.
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

/// What to download for one release.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Picked {
    package: String,
    package_url: String,
    sums_url: String,
    /// GitHub's own digest of the package, when it states one.
    github_digest: Option<String>,
}

/// The package and checksums of `release`, refusing anything that can't be
/// checked or doesn't come from `downloads`.
fn pick(release: &GhRelease, version: &str, asset: &str, downloads: &str) -> Result<Picked> {
    if release.draft || release.prerelease || release.tag_name != format!("v{version}") {
        bail!("GitHub didn't answer with the release of Irori {version}");
    }
    let find = |name: &str| release.assets.iter().find(|a| a.name == name);
    let Some(sums) = find(SUMS) else {
        bail!(
            "Irori {version} publishes no checksums, so it can't be checked and isn't installed. \
             Download it from the release page instead."
        );
    };
    let Some(package) = find(asset) else {
        bail!("Irori {version} has no {asset} for this computer");
    };
    for url in [&sums.browser_download_url, &package.browser_download_url] {
        if !url.starts_with(downloads) {
            bail!("The release's download isn't on GitHub");
        }
    }
    Ok(Picked {
        package: package.name.clone(),
        package_url: package.browser_download_url.clone(),
        sums_url: sums.browser_download_url.clone(),
        github_digest: package
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_ascii_lowercase),
    })
}

/// One file (or the app bundle) the update replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Swap {
    /// The new one, in the stage folder.
    pub new: PathBuf,
    /// Where it goes.
    pub target: PathBuf,
}

/// An update ready to go in at the next restart: `state/app-update-staged.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    pub version: String,
    /// The version it replaces, which comes back on a rollback.
    #[serde(default)]
    pub from: String,
    pub layout: Layout,
    #[serde(default)]
    pub swaps: Vec<Swap>,
    /// The Windows setup to run silently instead of swapping files.
    #[serde(default)]
    pub installer: Option<PathBuf>,
    pub stage: PathBuf,
    /// Written by the helper when the new version didn't start and the old
    /// one came back.
    #[serde(default)]
    pub rolled_back: bool,
}

/// Where downloads and the release's details come from; tests point both at
/// a local server.
#[derive(Debug, Clone)]
pub struct Source {
    pub release_by_tag: String,
    pub downloads: String,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            release_by_tag: RELEASE_BY_TAG.into(),
            downloads: DOWNLOADS.into(),
        }
    }
}

async fn github_response_error(resp: reqwest::Response, not_found: Option<&str>) -> anyhow::Error {
    let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
    let body = (status == 403).then(|| resp.text());
    let body = match body {
        Some(f) => f.await.ok(),
        None => None,
    };
    let now = irori_core::util::unix_now();
    crate::app_update::github_http_error(status, &headers, body.as_deref(), not_found, now)
}

/// Download `version` for `layout`, check it and unpack it beside the
/// install. Nothing of the install changes; the stage folder goes when any
/// step fails.
pub async fn stage(
    source: &Source,
    layout: &Layout,
    current: &str,
    version: &str,
    arch: &str,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<Staged> {
    let asset = layout
        .asset(version, arch)
        .context("No package of Irori is built for this computer")?;
    let release_url = format!("{}{version}", source.release_by_tag);
    let resp = irori_core_io::github_releases::attach_github_auth(
        irori_core_io::http::client()
            .get(&release_url)
            .header("Accept", "application/vnd.github+json"),
        &release_url,
    )
    .send()
    .await
    .map_err(|e| {
        tracing::debug!("reaching GitHub for v{version}: {e:#}");
        anyhow::anyhow!("Could not reach GitHub")
    })?;
    if !resp.status().is_success() {
        let not_found = format!("Release v{version} was not found on GitHub");
        return Err(github_response_error(resp, Some(&not_found)).await);
    }
    let body = resp.text().await.map_err(|e| {
        tracing::debug!("reading GitHub release v{version}: {e:#}");
        anyhow::anyhow!("Unexpected answer from GitHub")
    })?;
    let release: GhRelease = irori_core_io::json_store::from_str(&body).map_err(|e| {
        tracing::debug!("parsing GitHub release v{version} JSON: {e:#}");
        anyhow::anyhow!("Unexpected answer from GitHub")
    })?;
    let picked = pick(&release, version, &asset, &source.downloads)?;
    let sums_resp = irori_core_io::http::client()
        .get(&picked.sums_url)
        .timeout(irori_core_io::net::timeout_or(Duration::from_secs(20)))
        .send()
        .await
        .map_err(|e| {
            tracing::debug!("fetching checksums for v{version}: {e:#}");
            anyhow::anyhow!("Could not reach GitHub")
        })?;
    if !sums_resp.status().is_success() {
        return Err(github_response_error(
            sums_resp,
            Some("Couldn't find the release's checksums on GitHub"),
        )
        .await);
    }
    let sums = sums_resp.text().await.map_err(|e| {
        tracing::debug!("reading checksums for v{version}: {e:#}");
        anyhow::anyhow!("Couldn't read the release's checksums")
    })?;
    let Some(expected) = expected_digest(&sums, &picked.package) else {
        bail!("The release's checksums don't list {}", picked.package);
    };
    if picked
        .github_digest
        .as_deref()
        .is_some_and(|d| !download::checksum_matches(&expected, d))
    {
        bail!("The release's checksums disagree with GitHub's, so the update wasn't downloaded");
    }
    let root = layout
        .stage_dir()
        .context("Irori's folder couldn't be found")?;
    let stage = root.join(version);
    clear_stage(&root).await;
    tokio::fs::create_dir_all(&stage).await.with_context(|| {
        format!(
            "Irori can't write beside itself in {}; download the update from the release page",
            root.parent().unwrap_or(&root).display()
        )
    })?;
    let result = async {
        let archive = stage.join(&picked.package);
        let got = download::download_hashed(
            &picked.package_url,
            &archive,
            progress,
            cancel,
            DigestKind::Sha256,
        )
        .await
        .map_err(|e| {
            if let Some(req_err) = e.chain().find_map(|c| c.downcast_ref::<reqwest::Error>()) {
                tracing::debug!("downloading {}: {e:#}", picked.package);
                if let Some(status) = req_err.status() {
                    return crate::app_update::github_http_error(
                        status.as_u16(),
                        &reqwest::header::HeaderMap::new(),
                        None,
                        Some("The update package wasn't found on GitHub"),
                        irori_core::util::unix_now(),
                    );
                }
                return anyhow::anyhow!("Couldn't download the update");
            }
            e.context("Couldn't download the update")
        })?;
        if !download::checksum_matches(&expected, &got.digest) {
            bail!("The download doesn't match the release's checksum, so it wasn't used");
        }
        let (layout, stage) = (layout.clone(), stage.clone());
        let (swaps, installer) =
            irori_core::task::spawn_blocking(move || unpack(&layout, &archive, &stage)).await??;
        Ok((swaps, installer))
    }
    .await;
    match result {
        Ok((swaps, installer)) => Ok(Staged {
            version: version.to_string(),
            from: current.to_string(),
            layout: layout.clone(),
            swaps,
            installer,
            stage,
            rolled_back: false,
        }),
        Err(e) => {
            clear_stage(&root).await;
            Err(e)
        }
    }
}

/// Remove the stage folder: only ever Irori's own `.irori-update`.
async fn clear_stage(root: &Path) {
    if root.file_name().is_some_and(|n| n == STAGE_DIR) {
        let _ = irori_core_io::fs_guard::remove_dir_all_async(root).await;
    }
}

/// Remove a staged update's folder, once it went in or was given up.
/// Blocking.
pub fn discard_stage(stage: &Path) {
    let root = if stage.file_name().is_some_and(|n| n == STAGE_DIR) {
        stage
    } else {
        match stage.parent() {
            Some(p) if p.file_name().is_some_and(|n| n == STAGE_DIR) => p,
            _ => return,
        }
    };
    let _ = irori_core_io::fs_guard::remove_dir_all(root);
}

const BNET_GAMELOGIN_HELPER: &str = "irori-bnet-gamelogin.exe";

/// Take what `layout` replaces out of the downloaded `archive` into `stage`.
fn unpack(layout: &Layout, archive: &Path, stage: &Path) -> Result<(Vec<Swap>, Option<PathBuf>)> {
    match layout {
        Layout::AppImage { file } => {
            make_executable(archive)?;
            Ok((
                vec![Swap {
                    new: archive.to_path_buf(),
                    target: file.clone(),
                }],
                None,
            ))
        }
        Layout::WindowsSetup { .. } => Ok((Vec::new(), Some(archive.to_path_buf()))),
        Layout::Tarball { dir } => {
            let names = [
                "irori",
                "irori-sign-in",
                "irori-ext-host",
                BNET_GAMELOGIN_HELPER,
            ];
            let out = stage.join("files");
            extract_tar_programs(archive, &out, &names)?;
            Ok((program_swaps(&out, dir, &names, "irori")?, None))
        }
        Layout::WindowsZip { dir } | Layout::WindowsPortable { dir } => {
            let out = stage.join("files");
            let names = extract_zip_programs(archive, &out)?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Ok((program_swaps(&out, dir, &names, "irori.exe")?, None))
        }
        Layout::MacApp { bundle } => {
            let out = stage.join("app");
            let app = unpack_mac_app(archive, &out)?;
            verify_mac_app(&app, bundle)?;
            Ok((
                vec![Swap {
                    new: app,
                    target: bundle.clone(),
                }],
                None,
            ))
        }
    }
}

/// The swaps of the unpacked `names` into `dir`: the main program and
/// dependency-free bundled helpers (`irori-ext-host`, `irori-bnet-gamelogin.exe`)
/// always (even when missing from an older installation), and other optional
/// binaries only where the install has them already.
fn program_swaps(out: &Path, dir: &Path, names: &[&str], main: &str) -> Result<Vec<Swap>> {
    if !out.join(main).is_file() {
        bail!("The update holds no {main}");
    }
    Ok(names
        .iter()
        .filter(|name| {
            out.join(name).is_file()
                && (**name == main || is_always_installed_helper(name) || dir.join(name).exists())
        })
        .map(|name| Swap {
            new: out.join(name),
            target: dir.join(name),
        })
        .collect())
}

fn is_always_installed_helper(name: &str) -> bool {
    name.eq_ignore_ascii_case("irori-ext-host")
        || name.eq_ignore_ascii_case("irori-ext-host.exe")
        || name.eq_ignore_ascii_case(BNET_GAMELOGIN_HELPER)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .context("Couldn't make the update runnable")
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

/// `Irori/<name>` of the tarball, for each of `names`, into `out`. Entries
/// are matched by their exact path and written under fixed names, so the
/// archive can't put anything anywhere else.
fn extract_tar_programs(archive: &Path, out: &Path, names: &[&str]) -> Result<()> {
    let _ = irori_depot::archive::extract_tar_entries_filtered(
        archive,
        irori_depot::archive::Compression::Gzip,
        out,
        true,
        |path| {
            let mut parts = path.components();
            let (Some(root), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
                return None;
            };
            let name = name.as_os_str().to_string_lossy();
            (root.as_os_str() == "Irori" && names.contains(&name.as_ref()))
                .then(|| name.into_owned())
        },
    )
    .context("The update is damaged")?;
    Ok(())
}

/// The programs and libraries at the top of the Windows zip's folder
/// (`Irori/` or `Irori-portable/`) into `out`; returns their names.
fn extract_zip_programs(archive: &Path, out: &Path) -> Result<Vec<String>> {
    irori_depot::archive::extract_zip_entries_filtered(archive, out, |path| {
        let mut parts = path.split('/');
        let (Some(root), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
            return None;
        };
        let lower = name.to_ascii_lowercase();
        let wanted = (root == "Irori" || root == "Irori-portable")
            && !name.is_empty()
            && !name.starts_with('.')
            && (lower.ends_with(".exe") || lower.ends_with(".dll"));
        wanted.then(|| name.to_string())
    })
    .context("The update is damaged")
}

/// `Irori.app` out of the macOS zip into `out`, through `ditto`, which keeps
/// what the signature covers exactly as packed.
fn unpack_mac_app(archive: &Path, out: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(out)?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .arg("-x")
        .arg("-k")
        .arg(archive)
        .arg(out)
        .status()
        .context("Couldn't unpack the update")?;
    if !status.success() {
        bail!("Couldn't unpack the update ({status})");
    }
    let app = out.join("Irori.app");
    if !app.join("Contents/MacOS/irori").is_file() {
        bail!("The update holds no Irori.app");
    }
    Ok(app)
}

/// The `TeamIdentifier=` line `codesign -dv` prints; `None` for an ad-hoc
/// signature ("not set").
pub fn team_identifier(codesign_output: &str) -> Option<String> {
    codesign_output.lines().find_map(|line| {
        let team = line.trim().strip_prefix("TeamIdentifier=")?.trim();
        (!team.is_empty() && team != "not set").then(|| team.to_string())
    })
}

/// The new app's signature verifies, and comes from the team that signed
/// the running one when a team did.
fn verify_mac_app(app: &Path, running: &Path) -> Result<()> {
    let codesign = |args: &[&str], path: &Path| {
        std::process::Command::new("/usr/bin/codesign")
            .args(args)
            .arg(path)
            .output()
            .context("Couldn't check the update's signature")
    };
    let verified = codesign(&["--verify", "--deep", "--strict"], app)?;
    if !verified.status.success() {
        bail!("The update's signature doesn't verify, so it wasn't installed");
    }
    let team = |path: &Path| -> Result<Option<String>> {
        let out = codesign(&["-dv", "--verbose=2"], path)?;
        Ok(team_identifier(&String::from_utf8_lossy(&out.stderr)))
    };
    if let Some(ours) = team(running)?
        && team(app)?.as_deref() != Some(ours.as_str())
    {
        bail!("The update isn't signed by the team that signed this Irori, so it wasn't installed");
    }
    Ok(())
}

fn old_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(OLD_SUFFIX);
    PathBuf::from(name)
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => irori_core_io::fs_guard::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Move each new file in, the replaced one aside to `<name>.irori-old`.
/// Every step is a rename on one disk; when one fails, what was done is put
/// back and the install is as it was.
pub fn apply(swaps: &[Swap]) -> Result<()> {
    for (done, swap) in swaps.iter().enumerate() {
        let old = old_path(&swap.target);
        let step = (|| -> Result<()> {
            remove_any(&old).with_context(|| format!("removing {}", old.display()))?;
            if swap.target.exists() {
                std::fs::rename(&swap.target, &old)
                    .with_context(|| format!("moving {} aside", swap.target.display()))?;
            }
            if let Err(e) = std::fs::rename(&swap.new, &swap.target) {
                let _ = std::fs::rename(&old, &swap.target);
                return Err(e).with_context(|| format!("moving in {}", swap.target.display()));
            }
            Ok(())
        })();
        if let Err(e) = step {
            roll_back(&swaps[..done]);
            return Err(e);
        }
    }
    Ok(())
}

/// Put the replaced files back, newest swap first. Newly added helper files
/// with no `.irori-old` backup are removed cleanly.
pub fn roll_back(swaps: &[Swap]) {
    for swap in swaps.iter().rev() {
        let old = old_path(&swap.target);
        if !old.exists() {
            // Newly introduced helper (e.g. `irori-ext-host` on upgrade from an
            // older install): remove it if `apply` already moved it into place.
            if !swap.new.exists()
                && let Err(e) = remove_any(&swap.target)
            {
                tracing::warn!("removing newly added {}: {e}", swap.target.display());
            }
            continue;
        }
        let _ = remove_any(&swap.target);
        if let Err(e) = std::fs::rename(&old, &swap.target) {
            tracing::warn!("putting back {}: {e}", swap.target.display());
        }
    }
}

/// Start the helper that puts `staged` in once this Irori has quit. The
/// caller quits right after.
pub fn start_helper(staged: &Staged, record: &Path) -> Result<()> {
    let program = helper_program(staged)?;
    let mut command = detached(&program);
    command
        .arg(HELPER_FLAG)
        .arg(std::process::id().to_string())
        .arg(record);
    command.spawn().context("Couldn't start the update")?;
    Ok(())
}

/// What runs the helper: this program, except where the update replaces
/// what it runs from in a way a running program can't take.
fn helper_program(staged: &Staged) -> Result<PathBuf> {
    match &staged.layout {
        // The program runs from the AppImage's mount, which goes with this
        // Irori: the AppImage itself starts the helper.
        Layout::AppImage { file } => Ok(file.clone()),
        // The setup overwrites the install folder, so the helper runs from a
        // copy of the program and its libraries in the stage folder.
        Layout::WindowsSetup { dir } => {
            let copy = staged.stage.join("helper");
            std::fs::create_dir_all(&copy).context("Couldn't prepare the update")?;
            for entry in std::fs::read_dir(dir).context("Couldn't prepare the update")? {
                let path = entry?.path();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if name == "irori.exe" || name.ends_with(".dll") {
                    std::fs::copy(&path, copy.join(path.file_name().unwrap_or_default()))
                        .context("Couldn't prepare the update")?;
                }
            }
            Ok(copy.join("irori.exe"))
        }
        _ => std::env::current_exe().context("Couldn't find Irori's program"),
    }
}

/// `irori --apply-update <pid> <record>`: wait for Irori (`pid`) to quit,
/// put the update in and start it, or put the old one back. Returns the exit
/// code.
pub fn helper_main(args: impl Iterator<Item = String>) -> i32 {
    let args: Vec<String> = args.collect();
    let [pid, record] = &args[..] else {
        return 2;
    };
    let (Ok(pid), record) = (pid.parse::<u32>(), PathBuf::from(record)) else {
        return 2;
    };
    let Some(mut staged) = std::fs::read(&record)
        .ok()
        .and_then(|b| serde_json::from_slice::<Staged>(&b).ok())
    else {
        return 2;
    };
    if !wait_until_gone(pid, Duration::from_secs(120)) {
        return 3;
    }
    let program = staged.layout.program();
    if let Some(installer) = &staged.installer {
        // The setup closes nothing of ours (Irori is gone) and keeps the
        // channel it was installed from.
        let ok = std::process::Command::new(installer)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .status()
            .is_ok_and(|s| s.success());
        let _ = start(&program);
        discard_stage(&staged.stage);
        if !ok {
            staged.rolled_back = true;
            let _ = write_record(&record, &staged);
        }
        return if ok { 0 } else { 1 };
    }
    if apply(&staged.swaps).is_err() {
        staged.rolled_back = true;
        let _ = write_record(&record, &staged);
        let _ = start(&program);
        discard_stage(&staged.stage);
        return 1;
    }
    let started = start(&program).map(|child| starts_well(child, START_WITHIN));
    if !matches!(started, Ok(true)) {
        roll_back(&staged.swaps);
        staged.rolled_back = true;
        let _ = write_record(&record, &staged);
        let _ = start(&program);
        discard_stage(&staged.stage);
        return 1;
    }
    discard_stage(&staged.stage);
    0
}

fn write_record(path: &Path, staged: &Staged) -> Result<()> {
    irori_core_io::json_store::write(path, staged)
}

/// Whether process `pid` ended within `limit`.
///
/// Uses Linux `pidfd_open(2)` + `poll(2)` when available for zero-polling
/// kernel exit notification, falling back to `sysinfo` polling on non-Linux
/// platforms or kernels without `pidfd_open`.
fn wait_until_gone(pid: u32, limit: Duration) -> bool {
    if let Some(exited) = irori_core_io::process::wait_pid_exit(pid, limit) {
        return exited;
    }
    wait_until_gone_poll(pid, limit)
}

fn wait_until_gone_poll(pid: u32, limit: Duration) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};
    let pid = Pid::from_u32(pid);
    let deadline = Instant::now() + limit;
    loop {
        // Fresh `System` per poll: on macOS `sysinfo` caches `process_status`
        // for existing entries and misses the transition to `SZOMB`, so a fresh
        // lookup ensures zombie processes are recognized as exited.
        match System::new() {
            Ok(mut sys) => {
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[pid]),
                    true,
                    ProcessRefreshKind::nothing(),
                );
                if sys.process(pid).is_none_or(|p| {
                    matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead)
                }) {
                    return true;
                }
            }
            Err(e) => {
                tracing::warn!("polling process exit: {e}");
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200).min(remaining));
    }
}

/// Start Irori on its own, outliving this helper.
fn start(program: &Path) -> std::io::Result<std::process::Child> {
    detached(program).spawn()
}

/// `program` in a process group of its own, without our standard streams, so
/// it outlives whoever starts it. Irori starting itself is no game or tool,
/// so it goes as GPUI restarts itself, without `CommandSpec`.
fn detached(program: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command
}

/// Whether a freshly started Irori is still running after `within`, or
/// ended well before it (a second instance hands over and exits 0).
fn starts_well(mut child: std::process::Child, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match irori_core_io::process::wait_pid_exit(child.id(), remaining) {
                    Some(true) => {
                        if let Ok(Some(status)) = child.try_wait() {
                            return status.success();
                        }
                        // Yield briefly in case wait status lags pidfd readiness.
                        std::thread::sleep(Duration::from_millis(5).min(remaining));
                    }
                    Some(false) => break,
                    None => std::thread::sleep(Duration::from_millis(200).min(remaining)),
                }
            }
            Err(_) => return false,
        }
    }
    match child.try_wait() {
        Ok(Some(status)) => status.success(),
        Ok(None) => true,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "self_update_bnet_tests.rs"]
mod bnet_tests;
