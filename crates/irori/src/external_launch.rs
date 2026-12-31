//! Game launch, install, and third-party launcher requests arriving from
//! outside the main window (URLs, shortcuts, CLI flags, quick launcher, and
//! system tray), including Viewer mode guards.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::App;
use gpui_kit::component::WindowExt as _;
use irori_core::GameId;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, nav};
use parking_lot::Mutex;

#[cfg(feature = "store-launchers")]
use crate::stores;
use crate::{AppHandles, open_main_window, shell};

const STORE_INIT_TIMEOUT: Duration = Duration::from_secs(30);

fn after_stores_ready(cx: &mut App, run: impl FnOnce(&mut App) + 'static) {
    let b = irori_ui::backend(cx);
    if b.stores_ready() {
        run(cx);
        return;
    }
    let ready = irori_ui::state::run_infallible(cx, async move {
        b.wait_until_stores_ready(STORE_INIT_TIMEOUT).await
    });
    cx.spawn(async move |cx| {
        if ready.await != Some(true) {
            tracing::warn!("timed out waiting for stores to initialize before external launch");
        }
        cx.update(run);
    })
    .detach();
}

fn open_window_deferred(
    app: &Arc<Mutex<AppHandles>>,
    cx: &mut App,
    f: impl FnOnce(&mut gpui_kit::Window, &mut App) + 'static,
) {
    open_main_window(app, cx);
    if let Some(handle) = app.lock().window {
        let _ = handle.update(cx, |_, window, cx| window.defer(cx, f));
    }
}

pub(crate) fn blocked_by_viewer_mode(app: &Arc<Mutex<AppHandles>>, cx: &mut App) -> bool {
    if !irori_ui::models::viewer_mode(cx) {
        return false;
    }
    open_window_deferred(app, cx, shell::notify_viewer_mode_blocked);
    true
}

/// Open a third-party launcher Irori set up (its shortcut, `--open-launcher`,
/// `irori://launcher/<id>`). A failure becomes a notice.
#[cfg(feature = "store-launchers")]
pub(crate) fn open_launcher(id: &str, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    let backend = irori_ui::backend(cx);
    let Some(launcher) = irori_launchers::LauncherKind::from_id(id) else {
        tracing::warn!("no launcher is called {id}");
        return;
    };
    let Some(store) = stores::LAUNCHERS.get().cloned() else {
        return;
    };
    let b = backend.clone();
    backend.spawn(async move {
        if let Err(e) = store.open(launcher).await {
            let name = launcher.display_name();
            b.bus.notice(
                irori_core::Notice::new(
                    irori_core::NoticeLevel::Error,
                    format!("{name} didn't open"),
                )
                .message(format!("{e:#}"))
                .keys(
                    "shell.notice.launcher_open_failed",
                    None,
                    &[("launcher", name)],
                ),
            );
        }
    });
}

/// Stub when `store-launchers` is compiled out.
#[cfg(not(feature = "store-launchers"))]
pub(crate) fn open_launcher(id: &str, _app: &Arc<Mutex<AppHandles>>, _cx: &mut App) {
    tracing::warn!("third-party launchers are disabled in this build (requested {id})");
}

/// A link can come from any web page or program, and playing runs the game's
/// before-launch script: an installed game starts only when the user agrees.
pub(crate) fn confirm_link_launch(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    let app = app.clone();
    after_stores_ready(cx, move |cx| confirm_link_launch_ready(id, &app, cx));
}

fn confirm_link_launch_ready(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    let Some(game) = irori_ui::backend(cx).game(&id).filter(|g| g.is_installed) else {
        launch_from_outside(id, false, app, cx);
        return;
    };
    let app_clone = app.clone();
    let heading = t_args("shell.link_launch.title", &[("title", &game.title)]);
    open_window_deferred(app, cx, move |window, cx| {
        // Avoid piling up prompts or covering an active dialog from a looping page.
        if window.has_active_dialog(cx) {
            return;
        }
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (id, app) = (id.clone(), app_clone.clone());
            alert
                .title(heading.clone())
                .description(t("shell.link_launch.body"))
                .confirm()
                .ok_text(t("shell.link_launch.confirm"))
                .on_ok(move |_, _, cx| {
                    // Runs inside the window update, which `launch_from_outside` needs.
                    let (id, app) = (id.clone(), app.clone());
                    cx.defer(move |cx| launch_from_outside(id, false, &app, cx));
                    true
                })
        });
    });
}

/// Launch requested by a URL, shortcut or the tray. When `silent` is true
/// (or `hideWindowOnProtocolLaunch` is enabled), launches directly via the
/// backend without opening, focusing, or running pre-launch UI hooks on the
/// main window.
pub(crate) fn launch_from_outside(
    id: GameId,
    silent: bool,
    app: &Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    let app = app.clone();
    after_stores_ready(cx, move |cx| {
        launch_from_outside_ready(id, silent, &app, cx);
    });
}

fn launch_from_outside_ready(id: GameId, silent: bool, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    // Steam shortcuts may name a game that isn't installed yet: offer the
    // install instead of failing to launch.
    if irori_ui::backend(cx)
        .game(&id)
        .is_some_and(|g| !g.is_installed && g.installable)
    {
        offer_install(id, app, cx);
        return;
    }
    let hide = silent
        || irori_ui::backend(cx)
            .settings
            .app()
            .hide_window_on_protocol_launch;
    let window = app.lock().window;
    match window {
        Some(handle) if !hide => {
            let _ = handle.update(cx, |_, window, cx| shell::launch_game(id, window, cx));
        }
        _ => {
            let b = irori_ui::backend(cx);
            let launch_id = id.clone();
            let task = irori_ui::run(
                cx,
                async move { b.launch(&launch_id, None, Vec::new()).await },
            );
            let app = app.clone();
            cx.spawn(async move |cx| {
                if let Err(e) = task.await {
                    tracing::error!("launch failed: {e:#}");
                    // Nothing else would tell the user: no window shows.
                    cx.update(|cx| show_launch_error(id, e, &app, cx));
                }
            })
            .detach();
        }
    }
}

/// Bring the window up to explain a launch that failed while it was hidden,
/// with the same fixes the game page offers.
fn show_launch_error(id: GameId, e: anyhow::Error, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    open_window_deferred(app, cx, move |window, cx| {
        shell::report_launch_error(&id, &e, window, cx);
    });
}

/// Show a game that isn't installed with its install options: its commands
/// in Big Picture, else its page with the install sheet.
fn offer_install(id: GameId, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    open_main_window(app, cx);
    if nav::navigator(cx).read(cx).current() == &Route::BigPicture {
        irori_bigpicture::show_game(id, cx);
        return;
    }
    nav::navigate(Route::Game(id.clone()), cx);
    let window = app.lock().window;
    if let Some(handle) = window {
        let _ = handle.update(cx, |_, window, cx| {
            irori_game::open_install_sheet(id, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};

    use anyhow::{Result, bail};
    use futures::channel::mpsc;
    use irori_core::{
        CommandSpec, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner,
        Store, UpdateRequest, UserInfo, async_trait,
    };
    use irori_settings_schema::{LaunchRequest, OpContext};
    use parking_lot::Mutex;

    use super::*;

    struct DelayedLaunchStore {
        gate: Arc<tokio::sync::Notify>,
        ready: AtomicBool,
        launched: Arc<AtomicBool>,
        game: Arc<GameInfo>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for DelayedLaunchStore {
        fn runner(&self) -> Runner {
            Runner::Sideload
        }
        async fn init(&self) -> Result<()> {
            self.gate.notified().await;
            self.ready.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("not supported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            if self.ready.load(Ordering::SeqCst) {
                vec![self.game.clone()]
            } else {
                Vec::new()
            }
        }
        fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
            (self.ready.load(Ordering::SeqCst) && app == self.game.app_name)
                .then(|| self.game.clone())
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            bail!("not supported")
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("not supported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
            bail!("not supported")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            bail!("not supported")
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            self.launched.store(true, Ordering::SeqCst);
            let command = if cfg!(windows) {
                CommandSpec::new("cmd").args(["/C", "exit 0"])
            } else {
                CommandSpec::new("sh").args(["-c", "exit 0"])
            };
            Ok(LaunchPlan {
                command,
                track_wineserver: false,
                watch: None,
            })
        }
    }

    #[gpui_kit::test]
    fn silent_cold_launch_waits_for_stores_ready_and_quits_when_trayless(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let root = ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });
        let install_dir = root.path().join("cold-silent-game");
        std::fs::create_dir_all(&install_dir).expect("create install dir");

        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: "cold-silent-42".into(),
                title: "Cold Silent Game".into(),
                is_installed: true,
                install: Some(InstalledInfo {
                    install_path: install_dir.display().to_string(),
                    platform: if cfg!(windows) {
                        InstallPlatform::Windows
                    } else if cfg!(target_os = "macos") {
                        InstallPlatform::Mac
                    } else {
                        InstallPlatform::Linux
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        );
        let id = game.id();
        let gate = Arc::new(tokio::sync::Notify::new());
        let launched = Arc::new(AtomicBool::new(false));
        let store: irori_settings_schema::DynStore = Arc::new(DelayedLaunchStore {
            gate: gate.clone(),
            ready: AtomicBool::new(false),
            launched: launched.clone(),
            game,
        });

        cx.executor().allow_parking();
        let backend = irori_services::Backend::start_for_tests(move |_, _| vec![store])
            .expect("test backend");
        // Pin sandbox off so offline launch does not depend on host bwrap/sandbox defaults.
        backend.settings.set_game_value(
            &id,
            "iroriSandbox",
            Some(serde_json::Value::String("off".into())),
        );
        assert!(
            !backend.stores_ready(),
            "store init must remain gated until notified"
        );

        let app = Arc::new(Mutex::new(AppHandles {
            silent_launch_started: true,
            tray_settled: true,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded();

        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend.clone(), cx);
            crate::tray_hide::install(app.clone(), tx, cx);
            launch_from_outside(id.clone(), true, &app, cx);
        });
        cx.run_until_parked();
        assert!(
            !launched.load(Ordering::SeqCst),
            "launch must wait until stores_ready instead of racing"
        );
        assert!(
            app.lock().window.is_none(),
            "cold silent launch must not open the main window while waiting"
        );

        // Release store initialization: launch must proceed silently without
        // opening a window, and once the game exits with no tray, Quit fires.
        gate.notify_one();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut quit_received = false;
        while Instant::now() < deadline {
            cx.run_until_parked();
            while let Ok(cmd) = rx.try_recv() {
                if matches!(cmd, crate::ShellCommand::Quit) {
                    quit_received = true;
                }
            }
            if launched.load(Ordering::SeqCst) && quit_received {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        assert!(
            launched.load(Ordering::SeqCst),
            "store launch must run once stores_ready becomes true"
        );
        assert!(
            app.lock().window.is_none(),
            "silent cold launch must keep main window closed"
        );
        assert!(
            quit_received,
            "trayless silent launch must dispatch ShellCommand::Quit after game exit"
        );
    }
}
