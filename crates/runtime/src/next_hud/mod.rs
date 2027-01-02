//! Opt-in native Linux diagnostic. Only verified archives are persisted;
//! each launch gets a fresh private directory and D-Bus session.
mod package;
pub mod session;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const RELEASES: &str = "https://api.github.com/repos/flightlessmango/MangoHud/releases";
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Version {
    pub tag: String,
    digest: String,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub current: Option<Version>,
    pub previous: Option<Version>,
    pub available: Option<Version>,
    pub automatic: bool,
    pub checked: u64,
    rejected: Option<Version>,
}
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Inspect,
    Check,
    Install(bool),
    Automatic(bool),
    Daily,
    Rollback,
    Remove,
    Test,
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    size: u64,
}
fn newest(releases: Vec<Release>) -> Result<(Version, String)> {
    for release in releases {
        let tag = release.tag_name;
        if release.draft || !release.prerelease || !tag.starts_with('v') || !safe(&tag) {
            continue;
        }
        for asset in release.assets {
            let name = asset.name;
            if !safe(&name)
                || !name.starts_with("MangoHud-")
                || !name.ends_with(".tar.gz")
                || name.contains("Source")
                || asset.size > 64 << 20
            {
                continue;
            }
            if let Some(hash) = asset
                .digest
                .as_deref()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|s| valid_digest(s))
            {
                let url = format!(
                    "https://github.com/flightlessmango/MangoHud/releases/download/{tag}/{name}"
                );
                return Ok((
                    Version {
                        tag,
                        digest: hash.to_owned(),
                    },
                    url,
                ));
            }
        }
    }
    anyhow::bail!("MangoHud Next: GitHub · SHA-256")
}
fn safe(s: &str) -> bool {
    s.len() <= 120
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
// Unrecognized channels require an explicit installation. Never follow a
// republished tag or an older prerelease during an unattended update.
fn advances(current: &Version, candidate: &Version) -> bool {
    fn rc(tag: &str) -> Option<([u32; 3], u32)> {
        let (core, revision) = tag.strip_prefix('v')?.split_once("-rc")?;
        let mut fields = core.split('.');
        let numbers = [
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
            fields.next()?.parse().ok()?,
        ];
        if fields.next().is_some() {
            return None;
        }
        Some((numbers, revision.parse().ok()?))
    }
    matches!((rc(&current.tag),rc(&candidate.tag)),(Some(old),Some(new)) if new>old)
}
fn valid_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|x| x.is_ascii_hexdigit())
}
fn path(dir: &Path, v: &Version) -> Result<PathBuf> {
    ensure!(valid_digest(&v.digest), "SHA-256");
    Ok(dir.join(format!("{}.tgz", v.digest)))
}
fn read(dir: &Path) -> Result<State> {
    let file = dir.join("state.json");
    if !file.try_exists()? {
        return Ok(State::default());
    }
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}
fn commit(dir: &Path, file: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)?;
    Ok(())
}
fn save(dir: &Path, state: &State) -> Result<()> {
    commit(dir, &dir.join("state.json"), &serde_json::to_vec(state)?)
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
async fn fetch_releases_guarded(
    dir: &Path,
    check: irori_core_io::github_releases::CheckKind,
) -> Result<Vec<Release>> {
    let cache_path = dir.join("releases-cache.json");
    let state_path = crate::release_checks::state_file();
    let Some(body) =
        crate::release_checks::fetch_cached_json(crate::release_checks::CachedReleaseRequest {
            api_url: RELEASES,
            cache_key: "next-hud:mangohud",
            cache_path: &cache_path,
            state_path: &state_path,
            check,
            treat_as_github: crate::release_checks::is_github(RELEASES),
            fresh_secs: crate::release_checks::RELEASE_CACHE_FRESH_SECS,
        })
        .await?
    else {
        anyhow::bail!("MangoHud Next: GitHub · SHA-256");
    };
    irori_core_io::json_store::from_str(&body).context("MangoHud Next: GitHub JSON")
}

async fn fetch(url: &str, hash: &str, max: usize) -> Result<Vec<u8>> {
    let mut r = irori_core_io::http::client()
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = r.chunk().await? {
        ensure!(chunk.len() <= max - bytes.len(), "MangoHud: size");
        bytes.extend_from_slice(&chunk);
    }
    package::verify(&bytes, hash)?;
    Ok(bytes)
}
async fn validate(dir: &Path, version: &Version, profile: Option<String>) -> Result<()> {
    validate_live(dir, version, profile, None).await
}
mod cube;
pub enum CubeCommand {
    Profile(String, String),
    Toggle,
}
type Updates = std::sync::mpsc::Receiver<CubeCommand>;
pub async fn live_test(config: String, updates: Updates) -> Result<()> {
    ensure!(supported(), "Linux x86_64");
    let dir = crate::locations::tools_dir().join("mangohud-next-preview");
    ensure!(!dir.is_symlink(), "MangoHud: symlink");
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(dir.join("manager.lock"))?;
    lock.try_lock().context("MangoHud Next")?;
    let version = read(&dir)?.current.context("MangoHud Next")?;
    validate_live(&dir, &version, Some(config), Some(updates)).await
}
async fn validate_live(
    dir: &Path,
    version: &Version,
    profile: Option<String>,
    updates: Option<Updates>,
) -> Result<()> {
    let file = path(dir, version)?;
    let digest = version.digest.clone();
    let dir = dir.to_owned();
    irori_core::task::spawn_blocking(move || -> Result<()> {
        let data = fs::read(file)?;
        package::verify(&data, &digest)?;
        let yaml = fs::read(dir.join("yaml.deb"))?;
        let work = tempfile::tempdir_in(dir)?;
        package::stage(&data, &yaml, work.path())?;
        let Some(rx) = updates else {
            return package::probe(work.path(), profile.as_deref());
        };
        let config = work.path().join("MangoHud");
        fs::create_dir_all(&config)?;
        let file = config.join("MangoHud.yml");
        fs::write(&file, profile.as_deref().unwrap_or_default())?;
        package::interactive(work.path(), rx)
    })
    .await?
}
impl State {
    fn activate(&mut self, v: Version) {
        if self.current.as_ref() != Some(&v) {
            self.previous = self.current.replace(v);
        }
        self.rejected = None;
    }
    fn due(&self) -> bool {
        self.automatic && self.current.is_some() && now().saturating_sub(self.checked) >= 86400
    }
}
pub fn supported() -> bool {
    cfg!(target_arch = "x86_64") && !crate::locations::is_flatpak()
}
pub async fn run(action: Action, profile: Option<String>) -> Result<State> {
    ensure!(supported(), "Linux x86_64");
    let dir = crate::locations::tools_dir().join("mangohud-next-preview");
    run_in(dir, action, profile).await
}
async fn run_in(dir: std::path::PathBuf, action: Action, profile: Option<String>) -> Result<State> {
    if matches!(action, Action::Inspect) {
        return read(&dir);
    }
    if matches!(action, Action::Daily) && !read(&dir)?.due() {
        return read(&dir);
    }
    fs::create_dir_all(&dir)?;
    ensure!(!dir.is_symlink(), "MangoHud: symlink");
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("manager.lock"))?;
    lock.try_lock().context("MangoHud Next")?;
    let mut s = read(&dir)?;
    match action {
        Action::Inspect => {}
        Action::Automatic(on) => s.automatic = on && s.current.is_some(),
        Action::Test | Action::Rollback => {
            let rollback = matches!(action, Action::Rollback);
            let v = if rollback { &s.previous } else { &s.current }
                .clone()
                .context("MangoHud Next")?;
            validate(
                &dir,
                &v,
                if rollback {
                    None
                } else {
                    Some(profile.unwrap_or_default())
                },
            )
            .await?;
            if rollback {
                s.activate(v);
                s.automatic = false;
            }
        }
        Action::Remove => {
            for v in [&s.current, &s.previous, &s.rejected].into_iter().flatten() {
                let f = path(&dir, v)?;
                if f.try_exists()? {
                    fs::remove_file(f)?;
                }
            }
            let dep = dir.join("yaml.deb");
            if dep.try_exists()? {
                fs::remove_file(dep)?;
            }
            s = State::default();
        }
        Action::Daily | Action::Check | Action::Install(_) => {
            let daily = matches!(action, Action::Daily);
            if daily && !s.due() {
                return Ok(s);
            }
            s.checked = now();
            if daily {
                save(&dir, &s)?;
            }
            // A fresh installation can use the tested release even when GitHub
            // rate-limits discovery. Never use the fallback for an upgrade.
            let check_kind = if daily {
                irori_core_io::github_releases::CheckKind::Automatic
            } else {
                irori_core_io::github_releases::CheckKind::Manual
            };
            let (v, url) = match fetch_releases_guarded(&dir, check_kind).await {
                Ok(list)=>newest(list)?,
                Err(_) if matches!(action,Action::Install(_)) && s.current.is_none() =>
                 (Version{tag:"v0.8.5-rc2".into(),digest:"84824b820fcc7d286abb1423e56a13724dd2edf07b874c1845d13ba30c1bd3b5".into()},"https://github.com/flightlessmango/MangoHud/releases/download/v0.8.5-rc2/MangoHud-0.8.5.rc2.r0.gb8a1936.tar.gz".to_owned()),
                Err(err) => return Err(err),
            };
            if daily && !s.current.as_ref().is_some_and(|old| advances(old, &v)) {
                return Ok(s);
            }
            s.available = Some(v.clone());
            save(&dir, &s)?;
            if matches!(action, Action::Check)
                || daily && (s.current.as_ref() == Some(&v) || s.rejected.as_ref() == Some(&v))
            {
                return Ok(s);
            }
            let archive = fetch(&url, &v.digest, 64 << 20).await?;
            let dep = fetch(package::YAML_URL, package::YAML_HASH, 2 << 20).await?;
            commit(&dir, &dir.join("yaml.deb"), &dep)?;
            commit(&dir, &path(&dir, &v)?, &archive)?;
            if let Err(err) = validate(&dir, &v, None).await {
                s.rejected = Some(v);
                save(&dir, &s)?;
                return Err(err);
            }
            let old = s.previous.clone();
            s.activate(v);
            if let Action::Install(auto) = action {
                s.automatic = auto;
            }
            save(&dir, &s)?;
            if let Some(v) = old
                && Some(&v) != s.previous.as_ref()
                && Some(&v) != s.current.as_ref()
            {
                let file = path(&dir, &v)?;
                if file.try_exists()? {
                    fs::remove_file(file)?;
                }
            }
        }
    }
    save(&dir, &s)?;
    Ok(s)
}
#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

mod layout;
pub use layout::{
    bar_plan, config_with_theme, display_size, layout, metric_group, move_metric, preview_config,
    set_display_size,
};
