//! In-app Nexus Mods companion window backed by `irori-sign-in --store`.
//!
//! Keeps free Nexus Mods downloads completely inside Irori (no external browser
//! needed, persistent Nexus login cookies, and works even without a Personal
//! API key): `irori-sign-in` intercepts both `nxm://` clicks and "Slow / Manual
//! download" archives via `wry 0.53` download handlers and streams events back
//! to Irori over stdout JSON lines for automatic installation.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Global, WeakEntity, Window};
use irori_core::GameId;
use irori_core::paths::Paths;
use irori_services::{ModProgress, StoreInstallOutcome};
use irori_ui::i18n::{t, t_args};
use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use crate::login::window::{Helper, helper};

use super::ModStoreSection;

const STORE_FLAG: &str = "--store";

#[derive(Debug, Clone)]
pub(super) struct PendingNexusJob {
    pub game_id: GameId,
    pub domain: String,
    pub mod_id: u64,
    pub mod_name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug)]
enum WindowCommand {
    Open(String),
    Close,
}

#[derive(Debug, PartialEq, Eq)]
enum HelperEvent {
    External(String),
    Nxm(String),
    DownloadStarted(String),
    Downloaded { path: Option<PathBuf>, ok: bool },
}

#[derive(Default)]
struct NexusModWindowState {
    commands: Option<mpsc::UnboundedSender<WindowCommand>>,
    active_job: Arc<Mutex<Option<PendingNexusJob>>>,
}

impl Global for NexusModWindowState {}

/// Open (or reuse) Irori's in-app Nexus Mods companion window at `url` for a
/// mod download (`job` attaches metadata so downloaded archives auto-install).
/// Returns `false` when the `irori-sign-in` helper binary is not installed, so
/// the caller can degrade gracefully to the system browser.
pub(super) fn open_nexus_mod_window(
    job: PendingNexusJob,
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(Some(job), url, section, window, cx)
}

/// Open (or reuse) Irori's in-app Nexus Mods companion window at a Nexus web
/// page (such as API keys settings or a mod overview page), sharing the same
/// persistent Nexus login session without leaving Irori.
pub(super) fn open_nexus_page(
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(None, url, section, window, cx)
}

fn open_window_inner(
    job: Option<PendingNexusJob>,
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(url) = irori_ui::web_url(&url) else {
        return false;
    };
    let active_job = {
        let state = cx.default_global::<NexusModWindowState>();
        if let Some(job) = job
            && let Ok(mut guard) = state.active_job.lock()
        {
            *guard = Some(job);
        }
        if let Some(tx) = &state.commands {
            if tx.unbounded_send(WindowCommand::Open(url.clone())).is_ok() {
                return true;
            }
            state.commands = None;
        }
        Arc::clone(&state.active_job)
    };

    let Some(helper) = helper() else {
        return false;
    };

    let (cmd_tx, cmd_rx) = mpsc::unbounded();
    let cmd_tx_close = cmd_tx.clone();
    cx.global_mut::<NexusModWindowState>().commands = Some(cmd_tx);
    let (evt_tx, mut evt_rx) = mpsc::unbounded();
    let args = window_args(url);
    let b = irori_ui::backend(cx).clone();
    let task = irori_ui::run(
        cx,
        async move { run_helper(helper, args, cmd_rx, evt_tx).await },
    );

    window
        .spawn(cx, async move |cx| {
            while let Some(evt) = evt_rx.next().await {
                match evt {
                    HelperEvent::External(ext_url) => {
                        let _ = cx.update(|_, cx| cx.open_url(&ext_url));
                    }
                    HelperEvent::DownloadStarted(file_name) => {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                Notification::info(t_args(
                                    "manage.mod_store.nexus.downloading_in_app",
                                    &[("name", file_name.as_str())],
                                )),
                                cx,
                            );
                        });
                    }
                    HelperEvent::Downloaded { path, ok } => {
                        if !ok {
                            let _ = cx.update(|window, cx| {
                                window.push_notification(
                                    Notification::warning(t(
                                        "manage.mod_store.nexus.download_failed",
                                    )),
                                    cx,
                                );
                            });
                            continue;
                        }
                        let Some(path) = path else {
                            continue;
                        };
                        let maybe_job = active_job.lock().ok().and_then(|g| g.clone());
                        let Some(job) = maybe_job else {
                            let _ = std::fs::remove_file(&path);
                            continue;
                        };
                        let b_inst = b.clone();
                        let job_name = job.mod_name.clone();
                        let install_task = cx
                            .update(|_, cx| {
                                irori_ui::run(cx, async move {
                                    b_inst
                                        .install_nexus_downloaded_archive(
                                            &job.game_id,
                                            path,
                                            job.domain,
                                            job.mod_id,
                                            job.mod_name,
                                            job.version,
                                            job.author,
                                            job.summary,
                                        )
                                        .await
                                })
                            })
                            .ok();
                        let Some(install_task) = install_task else {
                            continue;
                        };
                        let res = install_task.await;
                        if res.is_ok()
                            && let Ok(mut g) = active_job.lock()
                        {
                            *g = None;
                        }
                        let _ = cx.update(|window, cx| {
                            handle_install_result(
                                res,
                                &job_name,
                                &cmd_tx_close,
                                &section,
                                window,
                                cx,
                            );
                        });
                    }
                    HelperEvent::Nxm(nxm_url) => {
                        let maybe_job = active_job.lock().ok().and_then(|g| g.clone());
                        let Some(job) = maybe_job else {
                            continue;
                        };
                        let b_chk = b.clone();
                        let has_key = cx
                            .update(|_, cx| {
                                irori_ui::state::run_infallible(cx, async move {
                                    b_chk.nexus_user().await.is_some()
                                })
                            })
                            .ok();
                        let signed_in = match has_key {
                            Some(t) => t.await.unwrap_or(false),
                            None => false,
                        };
                        if !signed_in {
                            let _ = cx.update(|window, cx| {
                                window.push_notification(
                                    Notification::info(t(
                                        "manage.mod_store.nexus.use_slow_download_hint",
                                    )),
                                    cx,
                                );
                            });
                            continue;
                        }
                        if let Ok(mut g) = active_job.lock() {
                            *g = None;
                        }
                        let b_inst = b.clone();
                        let job_name = job.mod_name.clone();
                        let install_task = cx
                            .update(|_, cx| {
                                irori_ui::run(cx, async move {
                                    b_inst
                                        .install_nexus_nxm_url(
                                            &job.game_id,
                                            &nxm_url,
                                            ModProgress::default(),
                                        )
                                        .await
                                })
                            })
                            .ok();
                        let Some(install_task) = install_task else {
                            continue;
                        };
                        let res = install_task.await;
                        let _ = cx.update(|window, cx| {
                            handle_install_result(
                                res,
                                &job_name,
                                &cmd_tx_close,
                                &section,
                                window,
                                cx,
                            );
                        });
                    }
                }
            }
            let result = task.await;
            let _ = cx.update(|window, cx| {
                let state = cx.global_mut::<NexusModWindowState>();
                state.commands = None;
                let _ = section.update(cx, |s, cx| {
                    s.waiting_nxm = None;
                    cx.notify();
                });
                if let Err(e) = result {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "manage.store_window.failed",
                            &[("store", "Nexus Mods")],
                        )),
                        cx,
                    );
                }
            });
        })
        .detach();

    true
}

fn handle_install_result(
    res: Result<StoreInstallOutcome>,
    mod_name: &str,
    cmd_tx: &mpsc::UnboundedSender<WindowCommand>,
    section: &WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) {
    match res {
        Ok(StoreInstallOutcome::Installed { names }) => {
            let _ = cmd_tx.unbounded_send(WindowCommand::Close);
            let summary = if names.len() <= 1 {
                t_args(
                    "manage.mod_store.installed_one",
                    &[(
                        "name",
                        names.first().map(String::as_str).unwrap_or(mod_name),
                    )],
                )
            } else {
                t_args(
                    "manage.mod_store.installed_many",
                    &[
                        ("name", mod_name),
                        ("count", &(names.len() - 1).to_string()),
                    ],
                )
            };
            window.push_notification(Notification::success(summary), cx);
            let _ = section.update(cx, |s, cx| {
                s.waiting_nxm = None;
                s.load_installed(window, cx);
                cx.notify();
            });
        }
        Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
            let _ = cmd_tx.unbounded_send(WindowCommand::Close);
            irori_ui::backend(cx).cancel_fomod(prompt.token);
            window.push_notification(Notification::info(t("manage.mod_store.fomod_hint")), cx);
            let _ = section.update(cx, |s, cx| {
                s.waiting_nxm = None;
                cx.notify();
            });
        }
        Ok(StoreInstallOutcome::WaitingForNxm { .. }) => {}
        Err(e) => {
            window.push_notification(Notification::error(format!("{e:#}")), cx);
        }
    }
}

fn labels() -> Map<String, Value> {
    [
        ("back", t("manage.store_window.back")),
        ("forward", t("manage.store_window.forward")),
        ("reload", t("manage.store_window.reload")),
        ("home", t("manage.store_window.home")),
        ("external", t("manage.store_window.open_in_browser")),
        ("insecure", t("manage.store_window.not_secure")),
        ("edit", t("manage.store_window.edit")),
        ("undo", t("manage.store_window.undo")),
        ("redo", t("manage.store_window.redo")),
        ("cut", t("manage.store_window.cut")),
        ("copy", t("manage.store_window.copy")),
        ("paste", t("manage.store_window.paste")),
        ("select_all", t("manage.store_window.select_all")),
        ("close_window", t("manage.store_window.close_window")),
        ("quit", t("manage.store_window.quit")),
    ]
    .into_iter()
    .map(|(name, text)| (name.to_string(), Value::String(text.to_string())))
    .collect()
}

fn window_args(url: String) -> Vec<String> {
    let paths = Paths::get();
    let profile = paths.data.join("store-window").join("nexusmods");
    let dl_dir = paths.data.join("mods").join(".nexus-downloads");
    vec![
        "--url".into(),
        url,
        "--title".into(),
        "Nexus Mods".into(),
        "--profile".into(),
        profile.to_string_lossy().into_owned(),
        "--download-dir".into(),
        dl_dir.to_string_lossy().into_owned(),
        "--labels".into(),
        Value::Object(labels()).to_string(),
    ]
}

async fn run_helper(
    helper: Helper,
    args: Vec<String>,
    mut commands: mpsc::UnboundedReceiver<WindowCommand>,
    events: mpsc::UnboundedSender<HelperEvent>,
) -> Result<()> {
    let mut command = tokio::process::Command::new(&helper.program);
    irori_core::process::hide_console(command.as_std_mut());
    let mut child = command
        .args(helper.args)
        .arg(STORE_FLAG)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("starting {}", helper.program.display()))?;
    let mut stdin = child
        .stdin
        .take()
        .context("no input to Nexus Mods window")?;
    let mut out = BufReader::new(
        child
            .stdout
            .take()
            .context("no output from Nexus Mods window")?,
    )
    .lines();
    let err = child
        .stderr
        .take()
        .context("no output from Nexus Mods window")?;
    let last_error = tokio::spawn(async move {
        let mut lines = BufReader::new(err).lines();
        let mut last = None;
        while let Ok(Some(line)) = lines.next_line().await {
            eprintln!("[nexus-window] {line}");
            last = Some(line);
        }
        last
    });

    let mut sending = true;
    loop {
        tokio::select! {
            line = out.next_line() => match line {
                Ok(Some(line)) => {
                    if let Some(evt) = parse_helper_event(&line) {
                        let _ = events.unbounded_send(evt);
                    }
                }
                _ => break,
            },
            cmd = commands.next(), if sending => match cmd {
                Some(WindowCommand::Open(url)) => {
                    let line = format!("{}\n", serde_json::json!({ "open": url }));
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
                Some(WindowCommand::Close) => {
                    let line = format!("{}\n", serde_json::json!({ "close": true }));
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
                None => sending = false,
            },
        }
    }

    let status = child.wait().await?;
    if status.success() {
        return Ok(());
    }
    let reason = last_error.await.ok().flatten();
    bail!(
        "the Nexus Mods window failed: {}",
        reason.as_deref().unwrap_or("it stopped unexpectedly")
    )
}

fn parse_helper_event(line: &str) -> Option<HelperEvent> {
    let value: Value = serde_json::from_str(line).ok()?;
    if let Some(ext) = value.get("external").and_then(Value::as_str) {
        return irori_ui::web_url(ext).map(HelperEvent::External);
    }
    if let Some(nxm) = value.get("nxm").and_then(Value::as_str)
        && nxm.starts_with("nxm://")
    {
        return Some(HelperEvent::Nxm(nxm.to_string()));
    }
    if let Some(started) = value.get("downloadStarted").and_then(Value::as_str) {
        return Some(HelperEvent::DownloadStarted(started.to_string()));
    }
    if value.get("downloaded").is_some() {
        let path = value
            .get("downloaded")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
        return Some(HelperEvent::Downloaded { path, ok });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nexus_helper_stdout_events() {
        assert_eq!(
            parse_helper_event(r#"{"nxm":"nxm://repo/mods/12/files/34?key=abc&expires=123"}"#),
            Some(HelperEvent::Nxm(
                "nxm://repo/mods/12/files/34?key=abc&expires=123".into()
            ))
        );
        assert_eq!(
            parse_helper_event(r#"{"downloadStarted":"MyMod.zip"}"#),
            Some(HelperEvent::DownloadStarted("MyMod.zip".into()))
        );
        assert_eq!(
            parse_helper_event(r#"{"downloaded":"/tmp/MyMod.zip","ok":true}"#),
            Some(HelperEvent::Downloaded {
                path: Some(PathBuf::from("/tmp/MyMod.zip")),
                ok: true
            })
        );
        assert_eq!(parse_helper_event(r#"{"nxm":"javascript:alert(1)"}"#), None);
        assert_eq!(parse_helper_event("not json"), None);
    }
}
