//! In-app Nexus Mods companion window backed by `irori-sign-in --store`.
//!
//! Keeps free Nexus Mods downloads and 1-click API key setup inside Irori:
//! `irori-sign-in` intercepts `nxm://` clicks, "Slow / Manual download"
//! archives (streaming live byte progress), and Personal API Key auto-capture
//! on `nexusmods.com/settings/api-keys`.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, Global, WeakEntity, Window};
use irori_core::GameId;
use irori_core::paths::Paths;
use irori_services::{ModProgress, StoreInstallOutcome};
use irori_ui::hooks::{
    NexusEventCallback, NexusModJob, NexusWindowEvent, WebViewPointerCmd, WebViewPointerSink,
};
use irori_ui::i18n::{t, t_args};
use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use crate::common::{notify_error, notify_info, notify_success, notify_warning};
use crate::login::window::{Helper, helper};

use super::{ModStoreSection, ui};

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

/// Live download progress reported by the in-app Nexus window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NexusDownloadStatus {
    pub name: String,
    pub received: u64,
    pub total: u64,
    pub percent: u8,
}

#[derive(Debug)]
enum WindowCommand {
    Open {
        url: String,
        capture_nexus_key: bool,
    },
    Pointer(WebViewPointerCmd),
    Close,
}

#[derive(Debug, PartialEq, Eq)]
enum HelperEvent {
    External(String),
    Nxm(String),
    DownloadStarted(String),
    DownloadProgress(NexusDownloadStatus),
    Downloaded { path: Option<PathBuf>, ok: bool },
    NexusApiKey(String),
}

#[derive(Default)]
struct NexusModWindowState {
    commands: Option<mpsc::UnboundedSender<WindowCommand>>,
    active_job: Arc<Mutex<Option<PendingNexusJob>>>,
}

impl Global for NexusModWindowState {}

/// Open (or reuse) Irori's in-app Nexus Mods companion window at `url` for a
/// mod download (`job` attaches metadata so downloaded archives auto-install).
pub(super) fn open_nexus_mod_window(
    job: PendingNexusJob,
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(Some(job), url, false, Some(section), None, window, cx).is_some()
}

/// Open (or reuse) Irori's in-app Nexus Mods companion window at a Nexus web
/// page (such as a mod overview page), sharing the persistent Nexus session.
pub(super) fn open_nexus_page(
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(None, url, false, Some(section), None, window, cx).is_some()
}

/// Open (or reuse) Irori's in-app Nexus Mods window on the API keys settings
/// page with automatic scrolling & Personal API Key capture enabled.
pub(super) fn open_nexus_key_capture(
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(None, url, true, Some(section), None, window, cx).is_some()
}

/// Open (or reuse) Irori's in-app Nexus Mods companion window from Big Picture
/// or any non-`ModStoreSection` caller, returning a controller pointer sink.
pub fn open_nexus_companion(
    url: String,
    job: Option<NexusModJob>,
    on_event: Option<NexusEventCallback>,
    window: &mut Window,
    cx: &mut App,
) -> Option<WebViewPointerSink> {
    let job = job.map(|j| PendingNexusJob {
        game_id: j.game_id,
        domain: j.domain,
        mod_id: j.mod_id,
        mod_name: j.mod_name,
        version: j.version,
        author: j.author,
        summary: j.summary,
    });
    open_window_inner(job, url, false, None, on_event, window, cx)
}

fn make_pointer_sink(tx: mpsc::UnboundedSender<WindowCommand>) -> WebViewPointerSink {
    Arc::new(move |cmd| {
        let _ = tx.unbounded_send(WindowCommand::Pointer(cmd));
    })
}

fn open_window_inner(
    job: Option<PendingNexusJob>,
    url: String,
    capture_nexus_key: bool,
    section: Option<WeakEntity<ModStoreSection>>,
    on_event: Option<NexusEventCallback>,
    window: &mut Window,
    cx: &mut App,
) -> Option<WebViewPointerSink> {
    let url = irori_ui::web_url(&url)?;
    let active_job = {
        let state = cx.default_global::<NexusModWindowState>();
        if let Some(job) = job
            && let Ok(mut guard) = state.active_job.lock()
        {
            *guard = Some(job);
        }
        if let Some(tx) = &state.commands {
            if tx
                .unbounded_send(WindowCommand::Open {
                    url: url.clone(),
                    capture_nexus_key,
                })
                .is_ok()
            {
                return Some(make_pointer_sink(tx.clone()));
            }
            state.commands = None;
        }
        Arc::clone(&state.active_job)
    };

    let helper = helper()?;

    let (cmd_tx, cmd_rx) = mpsc::unbounded();
    let pointer_sink = make_pointer_sink(cmd_tx.clone());
    let cmd_tx_close = cmd_tx.clone();
    cx.global_mut::<NexusModWindowState>().commands = Some(cmd_tx);
    let (evt_tx, mut evt_rx) = mpsc::unbounded();
    let args = window_args(url, capture_nexus_key);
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
                            if let Some(sec) = &section {
                                let _ = sec.update(cx, |s, cx| {
                                    s.nexus_download_progress = Some(NexusDownloadStatus {
                                        name: file_name.clone(),
                                        received: 0,
                                        total: 0,
                                        percent: 0,
                                    });
                                    cx.notify();
                                });
                            }
                            if let Some(cb) = &on_event {
                                cb(
                                    NexusWindowEvent::Downloading {
                                        name: file_name.clone(),
                                        percent: 0,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            notify_info(
                                t_args(
                                    "manage.mod_store.nexus.downloading_in_app",
                                    &[("name", file_name.as_str())],
                                ),
                                window,
                                cx,
                            );
                        });
                    }
                    HelperEvent::DownloadProgress(progress) => {
                        let _ = cx.update(|window, cx| {
                            if let Some(cb) = &on_event {
                                cb(
                                    NexusWindowEvent::Downloading {
                                        name: progress.name.clone(),
                                        percent: progress.percent,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            if let Some(sec) = &section {
                                let _ = sec.update(cx, |s, cx| {
                                    s.nexus_download_progress = Some(progress);
                                    cx.notify();
                                });
                            }
                        });
                    }
                    HelperEvent::NexusApiKey(key) => {
                        let b_key = b.clone();
                        let save_task = cx
                            .update(|_, cx| {
                                irori_ui::run(cx, async move { b_key.set_nexus_key(key).await })
                            })
                            .ok();
                        let Some(save_task) = save_task else {
                            continue;
                        };
                        let res = save_task.await;
                        let _ = cx.update(|window, cx| match res {
                            Ok(user) => {
                                let _ = cmd_tx_close.unbounded_send(WindowCommand::Close);
                                window.close_dialog(cx);
                                notify_success(
                                    t_args(
                                        "manage.mod_store.nexus.saved",
                                        &[("user", user.name.as_str())],
                                    ),
                                    window,
                                    cx,
                                );
                                if let Some(sec) = &section {
                                    let _ = sec.update(cx, |s, cx| {
                                        s.nexus_user = Some(user);
                                        s.load_catalog(1, false, window, cx);
                                        s.reload_detail_page(window, cx);
                                        cx.notify();
                                    });
                                }
                            }
                            Err(e) => {
                                ui::push_error_toast(&e, window, cx);
                            }
                        });
                    }
                    HelperEvent::Downloaded { path, ok } => {
                        let _ = cx.update(|_, cx| {
                            if let Some(sec) = &section {
                                let _ = sec.update(cx, |s, cx| {
                                    s.nexus_download_progress = None;
                                    cx.notify();
                                });
                            }
                        });
                        if !ok {
                            let _ = cx.update(|window, cx| {
                                notify_warning(
                                    t("manage.mod_store.nexus.download_failed"),
                                    window,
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
                                section.as_ref(),
                                on_event.as_ref(),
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
                                notify_info(
                                    t("manage.mod_store.nexus.use_slow_download_hint"),
                                    window,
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
                                section.as_ref(),
                                on_event.as_ref(),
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
                if let Some(sec) = &section {
                    let _ = sec.update(cx, |s, cx| {
                        s.waiting_nxm = None;
                        s.nexus_download_progress = None;
                        cx.notify();
                    });
                }
                if let Some(cb) = &on_event {
                    cb(NexusWindowEvent::Closed, window, cx);
                }
                if let Err(e) = result {
                    notify_error(
                        t_args("manage.store_window.failed", &[("store", "Nexus Mods")]),
                        &e,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();

    Some(pointer_sink)
}

fn handle_install_result(
    res: Result<StoreInstallOutcome>,
    mod_name: &str,
    cmd_tx: &mpsc::UnboundedSender<WindowCommand>,
    section: Option<&WeakEntity<ModStoreSection>>,
    on_event: Option<&NexusEventCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    match res {
        Ok(StoreInstallOutcome::Installed { names }) => {
            let _ = cmd_tx.unbounded_send(WindowCommand::Close);
            let installed_name = names
                .first()
                .map(String::as_str)
                .unwrap_or(mod_name)
                .to_string();
            let summary = if names.len() <= 1 {
                t_args(
                    "manage.mod_store.installed_one",
                    &[("name", installed_name.as_str())],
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
            notify_success(summary, window, cx);
            if let Some(cb) = on_event {
                cb(
                    NexusWindowEvent::Installed {
                        name: installed_name,
                    },
                    window,
                    cx,
                );
            }
            if let Some(sec) = section {
                let _ = sec.update(cx, |s, cx| {
                    s.waiting_nxm = None;
                    s.load_installed(window, cx);
                    s.load_configs(window, cx);
                    cx.notify();
                });
            }
        }
        Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
            let _ = cmd_tx.unbounded_send(WindowCommand::Close);
            if let Some(sec) = section {
                super::fomod::open_fomod_dialog(prompt, sec.clone(), window, cx);
                let _ = sec.update(cx, |s, cx| {
                    s.waiting_nxm = None;
                    cx.notify();
                });
            }
        }
        Ok(StoreInstallOutcome::WaitingForNxm { .. }) => {}
        Err(e) => {
            ui::push_error_toast(&e, window, cx);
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

fn window_args(url: String, capture_nexus_key: bool) -> Vec<String> {
    let paths = Paths::get();
    let profile = paths.data.join("store-window").join("nexusmods");
    let dl_dir = paths.data.join("mods").join(".nexus-downloads");
    let mut args = vec![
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
    ];
    if capture_nexus_key {
        args.push("--capture-nexus-key".into());
    }
    args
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
    let last_error = irori_core::task::spawn(async move {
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
                Some(WindowCommand::Open { url, capture_nexus_key }) => {
                    let line = format!(
                        "{}\n",
                        serde_json::json!({ "open": url, "captureNexusKey": capture_nexus_key })
                    );
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
                Some(WindowCommand::Pointer(ptr)) => {
                    let payload = match ptr {
                        WebViewPointerCmd::Move { dx, dy } => {
                            serde_json::json!({ "pointer": { "dx": dx, "dy": dy } })
                        }
                        WebViewPointerCmd::Scroll { dy } => {
                            serde_json::json!({ "scroll": { "dy": dy } })
                        }
                        WebViewPointerCmd::Click => serde_json::json!({ "click": true }),
                        WebViewPointerCmd::Back => serde_json::json!({ "back": true }),
                        WebViewPointerCmd::Forward => serde_json::json!({ "forward": true }),
                        WebViewPointerCmd::Close => serde_json::json!({ "close": true }),
                    };
                    let line = format!("{payload}\n");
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
    let value: Value = irori_core::json_store::from_str(line).ok()?;
    if let Some(ext) = value.get("external").and_then(Value::as_str) {
        return irori_ui::web_url(ext).map(HelperEvent::External);
    }
    if let Some(nxm) = value.get("nxm").and_then(Value::as_str)
        && nxm.starts_with("nxm://")
    {
        return Some(HelperEvent::Nxm(nxm.to_string()));
    }
    if let Some(key) = value.get("nexusApiKey").and_then(Value::as_str)
        && !key.trim().is_empty()
    {
        return Some(HelperEvent::NexusApiKey(key.trim().to_string()));
    }
    if let Some(started) = value.get("downloadStarted").and_then(Value::as_str) {
        return Some(HelperEvent::DownloadStarted(started.to_string()));
    }
    if let Some(prog) = value.get("downloadProgress").and_then(Value::as_object) {
        let name = prog
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("mod archive")
            .to_string();
        let received = prog.get("received").and_then(Value::as_u64).unwrap_or(0);
        let total = prog.get("total").and_then(Value::as_u64).unwrap_or(0);
        let percent = prog
            .get("percent")
            .and_then(Value::as_u64)
            .map(|p| p.min(100) as u8)
            .unwrap_or(0);
        return Some(HelperEvent::DownloadProgress(NexusDownloadStatus {
            name,
            received,
            total,
            percent,
        }));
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
            parse_helper_event(
                r#"{"downloadProgress":{"name":"MyMod.zip","received":1024,"total":2048,"percent":50}}"#
            ),
            Some(HelperEvent::DownloadProgress(NexusDownloadStatus {
                name: "MyMod.zip".into(),
                received: 1024,
                total: 2048,
                percent: 50,
            }))
        );
        assert_eq!(
            parse_helper_event(r#"{"nexusApiKey":"secret_personal_key_1234567890"}"#),
            Some(HelperEvent::NexusApiKey(
                "secret_personal_key_1234567890".into()
            ))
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
