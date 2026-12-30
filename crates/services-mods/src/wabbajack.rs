//! Wabbajack modlists behind [`Backend`](irori_services::Backend): the gallery for a game, fetching
//! the program ([`irori_mods::wabbajack::engine`]) and running an install. An
//! install takes hours, so it goes on when its window is closed.

mod installed;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::{GameId, Paths};
use irori_core_io::process::{CancellationToken, CommandSpec, RunOptions, run};
use irori_mods::wabbajack::{self, InstallPaths, engine};
use irori_runtime::download::{self, DigestKind};
use parking_lot::Mutex;

use crate::Svc;
use crate::mods::nexus_api_key;

pub use installed::InstalledList;
pub use irori_mods::wabbajack::{ListFile, Modlist};

/// Lines of output kept for the window.
const TAIL_LINES: usize = 6;
/// Largest list of a modlist's files read.
const MAX_CONTENTS_BYTES: usize = 32 << 20;
/// Largest repository index read.
const MAX_INDEX_BYTES: usize = 4 << 20;

/// The install that runs now, or ran last.
static CURRENT: Mutex<Option<Arc<WabbajackRun>>> = Mutex::new(None);

#[derive(Debug, Default)]
struct RunState {
    step: String,
    tail: VecDeque<String>,
    /// Set when the run is over.
    outcome: Option<Result<(), String>>,
    took: Duration,
}

/// One installation: what it installs, where, and how far it is.
#[derive(Debug)]
pub struct WabbajackRun {
    pub title: String,
    pub folder: PathBuf,
    pub log: PathBuf,
    pub cancel: CancellationToken,
    started: Instant,
    state: Mutex<RunState>,
}

/// What a window shows of a [`WabbajackRun`].
#[derive(Debug, Clone)]
pub struct WabbajackStatus {
    pub step: String,
    pub tail: Vec<String>,
    pub outcome: Option<Result<(), String>>,
    pub elapsed: Duration,
}

impl WabbajackRun {
    pub fn status(&self) -> WabbajackStatus {
        let s = self.state.lock();
        WabbajackStatus {
            step: s.step.clone(),
            tail: s.tail.iter().cloned().collect(),
            elapsed: match s.outcome {
                Some(_) => s.took,
                None => self.started.elapsed(),
            },
            outcome: s.outcome.clone(),
        }
    }

    fn line(&self, line: &str) {
        let message = wabbajack::message_of(line);
        if message.is_empty() {
            return;
        }
        let mut s = self.state.lock();
        if let Some(step) = wabbajack::step_of(line) {
            s.step = step.to_string();
        }
        if s.tail.len() >= TAIL_LINES {
            s.tail.pop_front();
        }
        s.tail.push_back(message.to_string());
    }

    fn finish(&self, outcome: Result<(), String>) {
        let mut s = self.state.lock();
        s.took = self.started.elapsed();
        s.outcome = Some(outcome);
    }
}

/// The install the window should show, when there is one.
pub fn current_run() -> Option<Arc<WabbajackRun>> {
    CURRENT.lock().clone()
}

/// Forget a finished install.
pub fn dismiss_run() {
    let mut current = CURRENT.lock();
    if current
        .as_ref()
        .is_some_and(|r| r.status().outcome.is_some())
    {
        *current = None;
    }
}

/// Whether Wabbajack's program exists for this system.
pub fn offered() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
}

/// The folder of one list inside `parent`.
fn list_folder(parent: &Path, list: &str) -> PathBuf {
    let name: String = list
        .rsplit('/')
        .next()
        .unwrap_or(list)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    parent.join(name)
}

/// The name of the saved `.wabbajack` file; each version has its own, so an
/// update never installs the file of the version before.
fn list_file_name(list: &str, version: &str) -> String {
    let version: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-.".contains(*c))
        .collect();
    format!("{}_{version}.wabbajack", list.replace('/', "_@@_"))
}

fn engine_dir() -> PathBuf {
    Paths::get().tools_dir().join("wabbajack")
}

async fn fetch(url: &str) -> Result<Vec<u8>> {
    let text = download::get_text(url).await?;
    if text.len() > MAX_INDEX_BYTES {
        bail!("the gallery answered with too much data");
    }
    Ok(text.into_bytes())
}

/// Wabbajack's program, downloaded and unpacked on first use.
pub(crate) async fn ensure_engine(cancel: &CancellationToken) -> Result<PathBuf> {
    let dir = engine_dir();
    let program = dir.join(engine::PROGRAM);
    // Written last, so a half unpacked release is fetched again.
    let marker = dir.join(".complete");
    let pinned = tokio::fs::read_to_string(&marker).await.ok();
    if pinned.as_deref() == Some(engine::SHA256) && program.is_file() {
        return Ok(program);
    }
    let archive = dir.join(".download.tar.gz");
    let got = download::download_hashed(
        engine::URL,
        &archive,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .with_context(|| format!("downloading {}", engine::LABEL))?;
    if !download::checksum_matches(engine::SHA256, &got.digest) {
        tokio::fs::remove_file(&archive).await?;
        bail!("the download of {} has the wrong checksum", engine::LABEL);
    }
    let (from, to, cancel_bg) = (archive.clone(), dir.clone(), cancel.clone());
    let outcome = irori_core::task::spawn_blocking(move || {
        use irori_depot::archive::{ArchiveFormat, Compression, ExtractOptions, extract};
        extract(
            &from,
            Some(ArchiveFormat::Tar(Compression::Gzip)),
            &to,
            ExtractOptions::default(),
            &cancel_bg,
        )
    })
    .await??;
    if !outcome.is_done() {
        bail!(download::Cancelled);
    }
    tokio::fs::remove_file(&archive).await?;
    if !program.is_file() {
        bail!("{} is not in its release", engine::PROGRAM);
    }
    tokio::fs::write(&marker, engine::SHA256).await?;
    Ok(program)
}

impl Svc<'_> {
    /// The gallery's lists for the game, by title.
    pub async fn wabbajack_lists(&self, id: &GameId) -> Result<Vec<Modlist>> {
        let domain = self.mod_nexus_domain(id).await?;
        let index = wabbajack::parse_repositories(&fetch(wabbajack::REPOSITORIES_URL).await?)?;
        let featured = wabbajack::parse_featured(&fetch(wabbajack::FEATURED_URL).await?)?;
        // One broken repository must not hide the others.
        let repositories = index.into_iter().map(|(name, url)| async move {
            match fetch(&url)
                .await
                .and_then(|b| wabbajack::parse_lists(&name, &b))
            {
                Ok(lists) => lists,
                Err(e) => {
                    tracing::debug!("wabbajack repository {name}: {e:#}");
                    Vec::new()
                }
            }
        });
        let mut lists: Vec<Modlist> = futures::future::join_all(repositories)
            .await
            .into_iter()
            .flatten()
            .filter(|l| wabbajack::is_for_game(&l.game, &domain))
            .collect();
        lists.sort_by_cached_key(|l| l.title.to_lowercase());
        wabbajack::mark_official(&mut lists, &featured);
        Ok(lists)
    }

    /// What the list downloads, from the gallery's status report.
    pub async fn wabbajack_contents(&self, list: &str) -> Result<Vec<ListFile>> {
        let url = wabbajack::contents_url(list).context("not a modlist of the gallery")?;
        let text = download::get_text(&url).await?;
        if text.len() > MAX_CONTENTS_BYTES {
            bail!("the gallery answered with too much data");
        }
        wabbajack::parse_contents(text.as_bytes())
    }

    /// Start installing `list` into a folder of its own inside `parent`.
    /// Async so that it runs on the backend's runtime: it spawns the install.
    pub async fn start_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        parent: PathBuf,
    ) -> Result<Arc<WabbajackRun>> {
        let folder = list_folder(&parent, &list.id);
        self.begin_wabbajack(game, list, folder, parent.join("downloads"))
    }

    /// Install `list` over the version of it in `folder`.
    pub async fn update_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        folder: PathBuf,
    ) -> Result<Arc<WabbajackRun>> {
        let known = self.wabbajack_installed(&game).await?;
        if !known
            .iter()
            .any(|l| l.folder == folder && l.outdated(&list))
        {
            bail!("{} has no update in {}", list.title, folder.display());
        }
        if self.is_running(&game) {
            bail!("mods can't change while the game runs");
        }
        let downloads = folder
            .parent()
            .context("the modlist's folder has no parent")?
            .join("downloads");
        self.begin_wabbajack(game, list, folder, downloads)
    }

    fn begin_wabbajack(
        &self,
        game: GameId,
        list: Modlist,
        folder: PathBuf,
        downloads: PathBuf,
    ) -> Result<Arc<WabbajackRun>> {
        let run = Arc::new(WabbajackRun {
            title: list.title.clone(),
            log: folder.with_extension("log"),
            folder,
            cancel: CancellationToken::new(),
            started: Instant::now(),
            state: Mutex::default(),
        });
        {
            let mut current = CURRENT.lock();
            if current
                .as_ref()
                .is_some_and(|r| r.status().outcome.is_none())
            {
                bail!("a modlist is being installed already");
            }
            *current = Some(run.clone());
        }
        let (backend, id) = (self.0.clone(), list.id.clone());
        let task_run = run.clone();
        let (title, version) = (list.title.clone(), list.version.clone());
        irori_core::task::spawn(async move {
            let backend = Svc(&backend);
            let mut outcome = backend
                .run_wabbajack(&id, &version, &downloads, &task_run)
                .await;
            if outcome.is_ok() {
                let folder = task_run.folder.clone();
                outcome = backend
                    .add_list(&game, Some((id.clone(), version)), Some(title), folder)
                    .await;
            }
            if let Err(e) = &outcome {
                tracing::warn!("installing the modlist {id} failed: {e:#}");
            }
            task_run.finish(outcome.map_err(|e| format!("{e:#}")));
        });
        Ok(run)
    }

    async fn run_wabbajack(
        &self,
        list: &str,
        version: &str,
        downloads: &Path,
        status: &Arc<WabbajackRun>,
    ) -> Result<()> {
        let key = self
            .spawn_blocking(nexus_api_key)
            .await??
            .context("add your Nexus Mods API key first")?;
        status.line(&format!("Next Step: {}", engine::LABEL));
        let program = ensure_engine(&status.cancel).await?;
        tokio::fs::create_dir_all(&status.folder).await?;
        tokio::fs::create_dir_all(downloads).await?;
        let list_file = downloads.join(list_file_name(list, version));
        let mut spec = CommandSpec {
            program,
            args: wabbajack::install_args(
                list,
                &InstallPaths {
                    list_file: &list_file,
                    output: &status.folder,
                    downloads,
                },
            ),
            // The program writes its own logs where it starts.
            cwd: Some(engine_dir()),
            ..CommandSpec::default()
        };
        spec.env
            .insert(engine::LOGIN_ENV.to_string(), engine::login(&key.0));
        let sink = status.clone();
        let options = RunOptions::default()
            .cancel(status.cancel.clone())
            .log_file(&status.log)
            .on_line(move |_, line| sink.line(line));
        let result = run(&spec, options).await?;
        if status.cancel.is_cancelled() {
            bail!(download::Cancelled);
        }
        if result.code != Some(0) {
            bail!("{} stopped with exit code {:?}", engine::LABEL, result.code);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_each_list_a_folder_of_its_own() {
        let parent = Path::new("/lists");
        assert_eq!(
            list_folder(parent, "repo/Gate To.Stars"),
            parent.join("Gate_To_Stars")
        );
        assert_eq!(list_folder(parent, "repo/.."), parent.join("__"));
    }

    /// Downloads the program and starts it. `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore = "downloads about 110 MB from GitHub"]
    async fn the_pinned_program_downloads_and_starts() {
        let root = std::env::temp_dir().join("irori-wabbajack-engine");
        Paths::init(Paths::under(&root));
        let program = ensure_engine(&CancellationToken::new()).await;
        let spec = CommandSpec {
            program: program.unwrap_or_default(),
            args: vec!["--help".into()],
            ..CommandSpec::default()
        };
        let result = run(&spec, RunOptions::default()).await;
        assert!(result.is_ok_and(|r| r.code == Some(0)));
    }

    #[test]
    fn shows_the_step_and_the_last_lines() {
        let run = WabbajackRun {
            title: "t".into(),
            folder: PathBuf::new(),
            log: PathBuf::new(),
            cancel: CancellationToken::new(),
            started: Instant::now(),
            state: Mutex::default(),
        };
        run.line("00:00:01.2 [INFO] Next Step: Downloading files");
        for n in 0..TAIL_LINES + 2 {
            run.line(&format!("line {n}"));
        }
        let status = run.status();
        assert_eq!(status.step, "Downloading files");
        assert_eq!(status.tail.len(), TAIL_LINES);
        assert_eq!(status.outcome, None);
    }
}
