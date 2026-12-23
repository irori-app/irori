//! In-app Nexus Mods companion window backed by `irori-sign-in --store`.

use irori_services_mods::ModsServiceExt as _;
use std::ffi::OsString;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, AsyncWindowContext, Global, WeakEntity, Window};
use irori_core::GameId;
use irori_core::paths::Paths;
use irori_services_mods::{ModProgress, StoreInstallOutcome};
use irori_ui::hooks::{
    NexusEventCallback, NexusModJob, NexusWindowEvent, WebViewPointerCmd, WebViewPointerSink,
};
use irori_ui::i18n::{t, t_args};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use crate::common::{notify_error, notify_info, notify_success, notify_warning};
use irori_ui::sign_in_helper::{Helper, helper};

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

impl PendingNexusJob {
    fn into_archive_import(self, archive: PathBuf) -> irori_services_mods::NexusArchiveImport {
        irori_services_mods::NexusArchiveImport {
            game_id: self.game_id,
            archive,
            domain: self.domain,
            mod_id: self.mod_id,
            mod_name: self.mod_name,
            version: self.version,
            author: self.author,
            summary: self.summary,
        }
    }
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

pub(super) fn open_nexus_mod_window(
    job: PendingNexusJob,
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(Some(job), url, false, Some(section), None, window, cx).is_some()
}

pub(super) fn open_nexus_page(
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(None, url, false, Some(section), None, window, cx).is_some()
}

pub(super) fn open_nexus_key_capture(
    url: String,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    open_window_inner(None, url, true, Some(section), None, window, cx).is_some()
}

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

fn set_section_progress(
    section: &Option<WeakEntity<ModStoreSection>>,
    progress: Option<NexusDownloadStatus>,
    cx: &mut App,
) {
    if let Some(sec) = section {
        let _ = sec.update(cx, |s, cx| {
            s.nexus_download_progress = progress;
            cx.notify();
        });
    }
}

fn emit_download_progress(
    section: &Option<WeakEntity<ModStoreSection>>,
    on_event: &Option<NexusEventCallback>,
    progress: NexusDownloadStatus,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(cb) = on_event {
        cb(
            NexusWindowEvent::Downloading {
                name: progress.name.clone(),
                percent: progress.percent,
            },
            window,
            cx,
        );
    }
    set_section_progress(section, Some(progress), cx);
}

struct InstallCtx<'a> {
    cmd_tx: &'a mpsc::UnboundedSender<WindowCommand>,
    section: Option<&'a WeakEntity<ModStoreSection>>,
    on_event: Option<&'a NexusEventCallback>,
}

async fn run_install_and_handle(
    fut: impl Future<Output = Result<StoreInstallOutcome>> + Send + 'static,
    job_name: &str,
    clear_on_ok: Option<&Arc<Mutex<Option<PendingNexusJob>>>>,
    ctx: &InstallCtx<'_>,
    cx: &mut AsyncWindowContext,
) {
    let Ok(install_task) = cx.update(|_, cx| irori_ui::run(cx, fut)) else {
        return;
    };
    let res = install_task.await;
    if res.is_ok()
        && let Some(slot) = clear_on_ok
        && let Ok(mut g) = slot.lock()
    {
        *g = None;
    }
    let _ = cx.update(|w, cx| handle_install_result(res, job_name, ctx, w, cx));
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
    let b = irori_ui::backend(cx);
    let task = irori_ui::run(
        cx,
        async move { run_helper(helper, args, cmd_rx, evt_tx).await },
    );

    window
        .spawn(cx, async move |cx| {
            let install_ctx = InstallCtx {
                cmd_tx: &cmd_tx_close,
                section: section.as_ref(),
                on_event: on_event.as_ref(),
            };
            while let Some(evt) = evt_rx.next().await {
                match evt {
                    HelperEvent::External(ext_url) => {
                        let _ = cx.update(|_, cx| cx.open_url(&ext_url));
                    }
                    HelperEvent::DownloadStarted(name) => {
                        let _ = cx.update(|w, cx| {
                            let status = NexusDownloadStatus {
                                name: name.clone(),
                                received: 0,
                                total: 0,
                                percent: 0,
                            };
                            emit_download_progress(&section, &on_event, status, w, cx);
                            notify_info(
                                t_args(
                                    "manage.mod_store.nexus.downloading_in_app",
                                    &[("name", name.as_str())],
                                ),
                                w,
                                cx,
                            );
                        });
                    }
                    HelperEvent::DownloadProgress(progress) => {
                        let _ = cx.update(|w, cx| {
                            emit_download_progress(&section, &on_event, progress, w, cx);
                        });
                    }
                    HelperEvent::NexusApiKey(key) => {
                        let b_key = b.clone();
                        let Ok(save_task) = cx.update(|_, cx| {
                            irori_ui::run(cx, async move { b_key.set_nexus_key(key).await })
                        }) else {
                            continue;
                        };
                        let res = save_task.await;
                        let _ = cx.update(|w, cx| match res {
                            Ok(user) => {
                                let _ = cmd_tx_close.unbounded_send(WindowCommand::Close);
                                w.close_dialog(cx);
                                notify_success(
                                    t_args(
                                        "manage.mod_store.nexus.saved",
                                        &[("user", user.name.as_str())],
                                    ),
                                    w,
                                    cx,
                                );
                                if let Some(sec) = &section {
                                    let _ = sec.update(cx, |s, cx| {
                                        s.set_nexus_user_and_reload(Some(user), w, cx);
                                    });
                                }
                            }
                            Err(e) => ui::push_error_toast(&e, w, cx),
                        });
                    }
                    HelperEvent::Downloaded { path, ok } => {
                        let _ = cx.update(|_, cx| set_section_progress(&section, None, cx));
                        if !ok {
                            let _ = cx.update(|w, cx| {
                                notify_warning(t("manage.mod_store.nexus.download_failed"), w, cx);
                            });
                            continue;
                        }
                        let Some(path) = path else {
                            continue;
                        };
                        let Some(job) = active_job.lock().ok().and_then(|g| g.clone()) else {
                            b.spawn(async move {
                                if let Err(e) = tokio::fs::remove_file(&path).await
                                    && e.kind() != std::io::ErrorKind::NotFound
                                {
                                    tracing::debug!(
                                        "removing unowned nexus download {}: {e}",
                                        path.display()
                                    );
                                }
                            });
                            continue;
                        };
                        let (b_inst, job_name) = (b.clone(), job.mod_name.clone());
                        run_install_and_handle(
                            async move {
                                b_inst
                                    .install_nexus_downloaded_archive(job.into_archive_import(path))
                                    .await
                            },
                            &job_name,
                            Some(&active_job),
                            &install_ctx,
                            cx,
                        )
                        .await;
                    }
                    HelperEvent::Nxm(nxm_url) => {
                        let Some(job) = active_job.lock().ok().and_then(|g| g.clone()) else {
                            continue;
                        };
                        let b_chk = b.clone();
                        let signed_in = match cx.update(|_, cx| {
                            irori_ui::state::run_infallible(cx, async move {
                                b_chk.nexus_user().await.is_some()
                            })
                        }) {
                            Ok(t) => t.await.unwrap_or(false),
                            Err(_) => false,
                        };
                        if !signed_in {
                            let _ = cx.update(|w, cx| {
                                notify_info(
                                    t("manage.mod_store.nexus.use_slow_download_hint"),
                                    w,
                                    cx,
                                );
                            });
                            continue;
                        }
                        if let Ok(mut g) = active_job.lock() {
                            *g = None;
                        }
                        let (b_inst, job_name) = (b.clone(), job.mod_name.clone());
                        run_install_and_handle(
                            async move {
                                b_inst
                                    .install_nexus_nxm_url(
                                        &job.game_id,
                                        &nxm_url,
                                        ModProgress::default(),
                                    )
                                    .await
                            },
                            &job_name,
                            None,
                            &install_ctx,
                            cx,
                        )
                        .await;
                    }
                }
            }
            let result = task.await;
            let _ = cx.update(|w, cx| {
                cx.global_mut::<NexusModWindowState>().commands = None;
                if let Some(sec) = &section {
                    let _ = sec.update(cx, |s, cx| {
                        s.waiting_nxm = None;
                        s.nexus_download_progress = None;
                        cx.notify();
                    });
                }
                if let Some(cb) = &on_event {
                    cb(NexusWindowEvent::Closed, w, cx);
                }
                if let Err(e) = result {
                    notify_error(
                        t_args("manage.store_window.failed", &[("store", "Nexus Mods")]),
                        &e,
                        w,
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
    ctx: &InstallCtx<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    match res {
        Ok(StoreInstallOutcome::Installed { names }) => {
            let _ = ctx.cmd_tx.unbounded_send(WindowCommand::Close);
            let name = names.first().map(String::as_str).unwrap_or(mod_name).into();
            notify_success(ui::install_outcome_summary(&names, mod_name), window, cx);
            if let Some(cb) = ctx.on_event {
                cb(NexusWindowEvent::Installed { name }, window, cx);
            }
            if let Some(sec) = ctx.section {
                let _ = sec.update(cx, |s, cx| {
                    s.waiting_nxm = None;
                    s.load_installed(window, cx);
                    s.load_configs(window, cx);
                    cx.notify();
                });
            }
        }
        Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
            let _ = ctx.cmd_tx.unbounded_send(WindowCommand::Close);
            if let Some(sec) = ctx.section {
                super::fomod::open_fomod_dialog(prompt, sec.clone(), window, cx);
                let _ = sec.update(cx, |s, cx| {
                    s.waiting_nxm = None;
                    cx.notify();
                });
            }
        }
        Ok(StoreInstallOutcome::WaitingForNxm { .. }) => {}
        Err(e) => ui::push_error_toast(&e, window, cx),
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
    .map(|(k, v)| (k.into(), Value::String(v.into())))
    .collect()
}

fn window_args(url: String, capture_nexus_key: bool) -> Vec<String> {
    let data = &Paths::get().data;
    let p = |a, b| data.join(a).join(b).to_string_lossy().into_owned();
    let mut args = vec![
        "--url".into(),
        url,
        "--title".into(),
        "Nexus Mods".into(),
        "--profile".into(),
        p("store-window", "nexusmods"),
        "--download-dir".into(),
        p("mods", ".nexus-downloads"),
        "--labels".into(),
        Value::Object(labels()).to_string(),
    ];
    if capture_nexus_key {
        args.push("--capture-nexus-key".into());
    }
    args
}

fn cmd_payload(cmd: WindowCommand) -> Value {
    match cmd {
        WindowCommand::Open {
            url,
            capture_nexus_key,
        } => json!({ "open": url, "captureNexusKey": capture_nexus_key }),
        WindowCommand::Pointer(WebViewPointerCmd::Move { dx, dy }) => {
            json!({ "pointer": { "dx": dx, "dy": dy } })
        }
        WindowCommand::Pointer(WebViewPointerCmd::Scroll { dy }) => {
            json!({ "scroll": { "dy": dy } })
        }
        WindowCommand::Pointer(WebViewPointerCmd::Click) => json!({ "click": true }),
        WindowCommand::Pointer(WebViewPointerCmd::Back) => json!({ "back": true }),
        WindowCommand::Pointer(WebViewPointerCmd::Forward) => json!({ "forward": true }),
        WindowCommand::Pointer(WebViewPointerCmd::Close) | WindowCommand::Close => {
            json!({ "close": true })
        }
    }
}

async fn run_helper(
    helper: Helper,
    args: Vec<String>,
    mut commands: mpsc::UnboundedReceiver<WindowCommand>,
    events: mpsc::UnboundedSender<HelperEvent>,
) -> Result<()> {
    let all_args: Vec<OsString> = helper
        .args
        .iter()
        .map(OsString::from)
        .chain(std::iter::once(OsString::from(STORE_FLAG)))
        .chain(args.iter().map(OsString::from))
        .collect();
    let mut child =
        irori_ui::platform::process_util::spawn_helper_process(&helper.program, &all_args, true)?;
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
        let (mut lines, mut last) = (BufReader::new(err).lines(), None);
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
                Some(cmd) => {
                    let line = format!("{}\n", cmd_payload(cmd));
                    let _ = stdin.write_all(line.as_bytes()).await;
                    let _ = stdin.flush().await;
                }
                None => sending = false,
            },
        }
    }

    if child.wait().await?.success() {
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
    let get_str = |k: &str| value.get(k).and_then(Value::as_str);
    if let Some(ext) = get_str("external") {
        return irori_ui::web_url(ext).map(HelperEvent::External);
    }
    if let Some(nxm) = get_str("nxm").filter(|s| s.starts_with("nxm://")) {
        return Some(HelperEvent::Nxm(nxm.into()));
    }
    if let Some(key) = get_str("nexusApiKey")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(HelperEvent::NexusApiKey(key.into()));
    }
    if let Some(started) = get_str("downloadStarted") {
        return Some(HelperEvent::DownloadStarted(started.into()));
    }
    if let Some(prog) = value.get("downloadProgress").and_then(Value::as_object) {
        let u = |k: &str| prog.get(k).and_then(Value::as_u64).unwrap_or(0);
        return Some(HelperEvent::DownloadProgress(NexusDownloadStatus {
            name: prog
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("mod archive")
                .into(),
            received: u("received"),
            total: u("total"),
            percent: u("percent").min(100) as u8,
        }));
    }
    value.get("downloaded").map(|_| HelperEvent::Downloaded {
        path: get_str("downloaded")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from),
        ok: value.get("ok").and_then(Value::as_bool).unwrap_or(false),
    })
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
