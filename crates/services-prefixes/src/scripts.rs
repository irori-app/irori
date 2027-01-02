//! Lutris install scripts run with Irori's runtime (`docs/design/engines.md`
//! section 8): lutris.net search and script lists on request, the Wine
//! build a script gets, the [`irori_scripts::ScriptHost`] that runs Wine, DOSBox and
//! programs for [`irori_scripts::run`], and what a finished install becomes
//! in the library.
//!
//! The UI drives an install through [`ScriptRun`]: progress to poll, the
//! script's questions to answer, a cancel token and the result. Applying the
//! result needs the sideload and ROM library stores, so services only
//! describe it ([`ScriptGame`]) and the caller adds it.

mod host;
mod plan;

#[cfg(test)]
use plan::reg_text;
pub use plan::{
    InstallFromStore, ScriptGame, ScriptLibraryEntry, adopt_install_home, autosetup_store_name,
    free_space, runner_supported, script_context, script_game,
};
use plan::{pick_wine, uses_wine};

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use futures::channel::{mpsc, oneshot};
use irori_core::{CancellationToken, Paths};
use irori_scripts::{
    Approvals, DiscRequest, FileRequest, GameResult, InstallerListing, LutrisClient, MenuRequest,
    Outcome, Progress, ProgressFn, Script, WineMatch,
};
use irori_settings_schema::{SandboxSettings, WineInstallation};
use once_cell::sync::OnceCell;
use parking_lot::Mutex;

use crate::Svc;
use host::{Host, append_file, push_log};
#[cfg(test)]
use plan::{find_any_case, wine_path};

/// Lines of the install log kept in memory for "Show details".
const LOG_LINES: usize = 400;

/// A script install the user approved.
#[derive(Debug, Clone)]
pub struct ScriptInstall {
    pub script: Arc<Script>,
    /// `$GAMEDIR`.
    pub game_dir: PathBuf,
    pub approvals: Approvals,
    /// Files the user chose before the install started, by file id.
    pub picked: BTreeMap<String, PathBuf>,
    /// The script's lutris.net page or local file.
    pub source_url: Option<String>,
    /// The desktop resolution, for `$RESOLUTION`.
    pub resolution: Option<(u32, u32)>,
    /// Run the script's programs in a sandbox, and the game after it. Its
    /// writable folders are the game folder, the cache, the prefix and the
    /// outside folders the user approved.
    pub sandbox: SandboxSettings,
}

/// A question the running script asks the user. Answering `None`, or
/// dropping the sender, cancels the install.
#[derive(Debug)]
pub enum ScriptPrompt {
    /// Choose a file the script needs (`N/A:<prompt>`).
    File {
        request: FileRequest,
        reply: oneshot::Sender<Option<PathBuf>>,
    },
    /// Choose one of the script's options (`input_menu`).
    Menu {
        request: MenuRequest,
        reply: oneshot::Sender<Option<String>>,
    },
    /// Insert a disc or choose the folder holding its files
    /// (`insert_disc`). `retry` is set when the last folder lacked
    /// `request.requires`.
    Disc {
        request: DiscRequest,
        retry: bool,
        reply: oneshot::Sender<Option<PathBuf>>,
    },
}

/// One step of the script, as it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptStep {
    pub number: usize,
    pub total: usize,
    pub command: &'static str,
    pub description: Option<String>,
}

/// A file being downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptDownload {
    pub file_id: String,
    pub done: u64,
    pub total: Option<u64>,
    pub per_sec: u64,
}

/// Where a running install is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptProgress {
    pub step: Option<ScriptStep>,
    pub download: Option<ScriptDownload>,
    /// The install failed or was cancelled and is being undone.
    pub rolling_back: bool,
    /// The newest lines of the install log.
    pub log: VecDeque<String>,
    /// The Wine build the install uses, when it uses one.
    pub wine: Option<WinePick>,
}

/// A running install.
pub struct ScriptRun {
    /// Read it to draw progress; the install updates it.
    pub progress: Arc<Mutex<ScriptProgress>>,
    /// The script's questions, in order.
    pub prompts: mpsc::UnboundedReceiver<ScriptPrompt>,
    /// Cancel the install: the game folder is rolled back, downloads kept.
    pub cancel: CancellationToken,
    /// The outcome, or why the install stopped. An
    /// [`irori_scripts::UnfinishedInstall`] keeps the files and carries the
    /// outcome so the user can choose the game's program.
    pub result: oneshot::Receiver<Result<Outcome>>,
    /// The full log, with the output of every program the script ran.
    pub log_file: PathBuf,
}

/// The Wine build a script install uses.
#[derive(Debug, Clone, PartialEq)]
pub struct WinePick {
    pub build: WineInstallation,
    /// How the script's own build mapped; `None` when it names none.
    pub matched: Option<WineMatch>,
}

static LUTRIS: OnceCell<Arc<LutrisClient>> = OnceCell::new();

/// The one lutris.net client, so its rate limit covers every request.
/// Call on the backend runtime.
fn lutris() -> Arc<LutrisClient> {
    LUTRIS
        .get_or_init(|| Arc::new(LutrisClient::new(Paths::get().cache.join("lutris"))))
        .clone()
}

impl Svc {
    /// Games on lutris.net matching `query` that have install scripts.
    /// Fetched only when the user searches; answers are cached for a day.
    pub(crate) async fn search_lutris(&self, query: String) -> Result<Vec<GameResult>> {
        lutris()
            .search(&query)
            .await
            .context("Could not search lutris.net")
    }

    /// The install scripts lutris.net has for the game `slug`.
    pub(crate) async fn lutris_installers(&self, slug: String) -> Result<Vec<InstallerListing>> {
        lutris()
            .installers(&slug)
            .await
            .context("Could not get the install scripts from lutris.net")
    }

    /// The Wine build an install of `script` would use, when it uses Wine.
    pub(crate) async fn script_wine(&self, script: &Script) -> Option<WinePick> {
        if cfg!(windows) || !uses_wine(script) {
            return None;
        }
        let app = self.settings.app();
        let available = irori_runtime::wine_installations(&app).await;
        let default = Some(&app.game.wine_version)
            .filter(|w| irori_runtime::discovery::is_usable(w))
            .cloned();
        pick_wine(script.wine_version(), &available, default.as_ref())
    }

    /// Start an approved install on the backend runtime.
    pub(crate) fn start_script_install(&self, install: ScriptInstall) -> ScriptRun {
        let (prompt_tx, prompts) = mpsc::unbounded();
        let (result_tx, result) = oneshot::channel();
        let cancel = CancellationToken::new();
        let progress = Arc::new(Mutex::new(ScriptProgress::default()));
        let log_file = Paths::get().logs_dir().join("lutris").join(format!(
            "{}.log",
            irori_core::paths::sanitize(&install.script.info.game_slug)
        ));
        let backend = self.clone();
        let (p, c, l) = (progress.clone(), cancel.clone(), log_file.clone());
        self.spawn(async move {
            let out = backend.run_script(install, prompt_tx, p, l, c).await;
            let _ = result_tx.send(out);
        });
        ScriptRun {
            progress,
            prompts,
            cancel,
            result,
            log_file,
        }
    }

    async fn run_script(
        &self,
        install: ScriptInstall,
        prompts: mpsc::UnboundedSender<ScriptPrompt>,
        progress: Arc<Mutex<ScriptProgress>>,
        log_file: PathBuf,
        cancel: CancellationToken,
    ) -> Result<Outcome> {
        let ScriptInstall {
            script,
            game_dir,
            approvals,
            picked,
            source_url,
            resolution,
            sandbox,
        } = install;
        if let Some(dir) = log_file.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .with_context(|| format!("Could not create {}", dir.display()))?;
        }
        let fallback_url;
        let source_display = match source_url.as_deref() {
            Some(url) => url,
            None => {
                fallback_url = script.info.page_url();
                fallback_url.as_str()
            }
        };
        tokio::fs::write(
            &log_file,
            format!(
                "Irori {} — Lutris script “{}” ({}) for {}\nSource: {}\nGame folder: {}\n\n",
                env!("CARGO_PKG_VERSION"),
                script.info.version,
                script.info.runner,
                script.info.name,
                source_display,
                game_dir.display(),
            ),
        )
        .await
        .with_context(|| format!("Could not write {}", log_file.display()))?;

        let app = self.settings.app();
        let wine = self.script_wine(&script).await;
        progress.lock().wine = wine.clone();
        let mut ctx = script_context(&app, &script, &game_dir);
        ctx.source_url = source_url;
        ctx.resolution = resolution;
        let cache_dir = ctx.cache_dir.clone();
        let handed = Mutex::new(picked.values().cloned().collect());

        let host = Host {
            backend: self.0.clone(),
            defaults: app.game.clone(),
            app,
            wine: wine.map(|w| w.build),
            picked,
            prompts,
            progress: progress.clone(),
            log_file: log_file.clone(),
            cache_dir,
            game_dir,
            sandbox,
            slug: script.info.game_slug.clone(),
            approved_writes: approvals.outside_writes.clone(),
            handed,
        };
        let report: ProgressFn = {
            let progress = progress.clone();
            let log_file = log_file.clone();
            Arc::new(move |event| {
                let line = match &event {
                    Progress::Step {
                        number,
                        total,
                        command,
                        description,
                    } => Some(format!(
                        "Step {number} of {total}: {}",
                        description.as_deref().unwrap_or(command)
                    )),
                    Progress::RollingBack => Some("Undoing the install".to_string()),
                    Progress::Download { .. } => None,
                };
                {
                    let mut p = progress.lock();
                    match event {
                        Progress::Download {
                            file_id,
                            bytes_done,
                            bytes_total,
                            bytes_per_sec,
                        } => {
                            p.download = Some(ScriptDownload {
                                file_id,
                                done: bytes_done,
                                total: bytes_total,
                                per_sec: bytes_per_sec,
                            })
                        }
                        Progress::Step {
                            number,
                            total,
                            command,
                            description,
                        } => {
                            p.download = None;
                            p.step = Some(ScriptStep {
                                number,
                                total,
                                command,
                                description,
                            });
                        }
                        Progress::RollingBack => {
                            p.download = None;
                            p.rolling_back = true;
                        }
                    }
                }
                if let Some(line) = line {
                    push_log(&progress, &line);
                    append_file(&log_file, &line);
                }
            })
        };
        let result = irori_scripts::run(&script, &ctx, &host, &approvals, &cancel, report).await;
        if let Err(e) = &result {
            let line = format!("The install stopped: {e:#}");
            push_log(&progress, &line);
            append_file(&log_file, &line);
        }
        result
    }
}

#[cfg(test)]
mod tests;
