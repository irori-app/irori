#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! Irori desktop binary and shell entrypoint for Linux, macOS, and Windows.
//!
//! Startup order matters: `isolate_mangohud_env` must run on Linux before any
//! secondary thread spawns, and `helpers::maybe_run` dispatches `--apply-update`
//! and `--sandbox-helper` before initializing the allocator, keyring, single-instance
//! IPC listener, or GPUI window.

mod actions;
mod allocator;
mod app_update;
mod autostart;
mod cli;
mod crash;
mod crash_toast;
#[cfg(all(test, target_os = "linux"))]
mod dbus_tests;
mod deals_alerts;
mod export;
mod external_launch;
mod headless;
mod helpers;
mod icons;
mod import;
mod instance;
mod launcher_sync;
mod lutris;
#[cfg(not(target_os = "linux"))]
mod menu_theme;
mod pages;
mod palette;
mod placement;
mod playing;
mod playnite;
mod quick_launch;
mod routing;
mod shell;
mod sidebar;
mod steam_collections;
mod stores;
mod strings;
mod title_bar;
mod title_bar_media;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(not(target_os = "linux"))]
#[path = "tray_native.rs"]
mod tray;
mod tray_icons;
mod tray_recent;
#[cfg(test)]
use tray_recent::recent_games_for_tray;
use tray_recent::{resolve_tray_entries, tray_game_specs, watch_recent_for_tray};
mod tray_hide;
mod waiting;

use std::sync::Arc;

use anyhow::Result;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::{Root, TitleBar};
use gpui_kit::{
    App, AppContext as _, Focusable as _, QuitMode, WindowDecorations, WindowHandle, WindowOptions,
    px, size,
};
use irori_core::{GameId, Paths};
use irori_services::Backend;
use irori_ui::{Route, models::models, nav};
use parking_lot::Mutex;

use crate::cli::Cli;
use crate::external_launch::{
    blocked_by_viewer_mode, confirm_link_launch, launch_from_outside, open_launcher,
};
use crate::shell::AppShell;

/// Requests from outside the GPUI thread (tray, second instances).
#[derive(Debug, Clone)]
pub enum ShellCommand {
    Show,
    OpenRoute(Route),
    Quit,
    Launch(GameId),
    BigPicture,
    Args(Vec<String>),
    /// Arguments of an invocation that waits for the session it asks for.
    Wait(Vec<String>, Arc<instance::Waiter>),
    /// The program waiting for Big Picture went away.
    LeaveBigPicture,
    /// Save a clip of the replay buffer.
    SaveClip,
    /// Open the quick launcher, or close it (its global shortcut).
    QuickLaunch,
}

/// Strip `MANGOHUD` from Irori's own process environment on Linux so the
/// MangoHud Vulkan layer does not attach to Irori's UI (which keeps a
/// background `mangohud-amdgpu` polling thread alive even in the tray and leaks
/// sysfs FDs). The original value is saved in `irori_core::process` so spawned
/// games still inherit it unless overridden by a HUD plan.
#[cfg(target_os = "linux")]
fn isolate_mangohud_env() {
    if let Some(orig) = std::env::var_os("MANGOHUD") {
        irori_core::process::save_host_mangohud(orig);
        // SAFETY: Called at the very beginning of `main()` on the main thread
        // before any secondary threads (Tokio, GPUI, tracing, IPC) are spawned.
        unsafe {
            std::env::remove_var("MANGOHUD");
        }
    }
}

/// Keep user XDG base directories inside `<APPIMAGE>.home` when running as an
/// isolated Linux AppImage so neither Irori nor child tools (`umu-run`, Wine,
/// Proton, `bwrap`) leak into the host home when the host exports `XDG_*`.
/// Runtime and session variables (`XDG_RUNTIME_DIR`, `XDG_CURRENT_DESKTOP`,
/// `XDG_SESSION_TYPE`) are never touched.
#[cfg(target_os = "linux")]
fn isolate_appimage_portable_xdg() {
    let Some(portable_home) = irori_core::paths::appimage_portable_home() else {
        return;
    };
    let portable_config = irori_core::paths::appimage_portable_config();
    for (var, sub) in [
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_CACHE_HOME", ".cache"),
        ("XDG_STATE_HOME", ".local/state"),
    ] {
        let Some(val) = std::env::var_os(var).filter(|v| !v.is_empty()) else {
            continue;
        };
        let path = std::path::Path::new(&val);
        let inside_home = path.starts_with(&portable_home);
        let is_portable_cfg =
            var == "XDG_CONFIG_HOME" && portable_config.as_deref().is_some_and(|c| path == c);
        if !inside_home && !is_portable_cfg {
            // SAFETY: Called at the very beginning of `main()` on the main thread
            // before any secondary threads (Tokio, GPUI, tracing, IPC) are spawned.
            unsafe {
                std::env::set_var(var, portable_home.join(sub));
            }
        }
    }
}

fn main() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        isolate_mangohud_env();
        isolate_appimage_portable_xdg();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    helpers::maybe_run(&args);
    allocator::init();
    // A renamed Mac account leaves the old home's paths in saved files.
    irori_core::home_rename::enable();
    let args = match std::env::current_dir() {
        Ok(cwd) => cli::absolute_file_args(args, &cwd),
        Err(_) => args,
    };
    let cli = Cli::parse(args.clone());
    if cli.session {
        irori_core::platform::enable_standalone_session();
    }
    if cli.help {
        println!("{}\n\n{}", cli::HELP, headless::HELP);
        return Ok(());
    }
    // A bare word is a command; never fall through to opening the window
    // for a mistyped one.
    if let Some(first) = args
        .first()
        .filter(|a| !a.starts_with('-') && !cli::is_link_arg(a) && !cli::is_windows_file_arg(a))
        && !headless::COMMANDS.contains(&first.as_str())
    {
        eprintln!("irori: unknown command '{first}'\n\n{}", headless::HELP);
        std::process::exit(2);
    }
    if args
        .first()
        .is_some_and(|a| headless::COMMANDS.contains(&a.as_str()))
    {
        if headless::needs_os_keyring(&args) {
            irori_secrets::use_os_keyring();
        } else {
            irori_secrets::skip_os_keyring();
        }
        init_logging(false);
        irori_core::relocation::relocate_current();
        let code = headless::run(&args)?;
        std::process::exit(code);
    }
    if cli.version {
        println!("irori {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if cli.wait {
        std::process::exit(waiting::run(&args));
    }
    // A key binding in the user's compositor: only a running Irori has a
    // replay buffer or a game to take a picture of.
    if cli.capture() {
        if instance::forward(&args)? {
            return Ok(());
        }
        eprintln!("irori: Irori isn't running, so there is nothing to capture");
        std::process::exit(1);
    }

    let Some(listener) = instance::acquire(&args)? else {
        // Forwarded to the running instance.
        return Ok(());
    };
    init_logging(true);
    crash::install();
    tracing::info!("Irori {} starting", env!("CARGO_PKG_VERSION"));
    irori_core::relocation::relocate_current();
    limit_malloc_arenas();
    irori_secrets::use_os_keyring();

    let backend = Backend::start(stores::build)?;
    stores::install_sideload_bridge(&backend);
    let last_crash = crash::take_last_crash();
    let (tx, rx) = mpsc::unbounded::<ShellCommand>();
    {
        let tx = tx.clone();
        instance::serve(listener, backend.runtime().handle(), move |args, waiter| {
            let command = match waiter {
                Some(waiter) => ShellCommand::Wait(args, Arc::new(waiter)),
                None => ShellCommand::Args(args),
            };
            let _ = tx.unbounded_send(command);
        })?;
    }

    let application = gpui_kit::application().with_assets(icons::IroriAssets);
    let url_tx = tx.clone();
    application.on_open_urls(move |urls| {
        let _ = url_tx.unbounded_send(ShellCommand::Args(urls));
    });
    let reopen_tx = tx.clone();
    application.on_reopen(move |_| {
        let _ = reopen_tx.unbounded_send(ShellCommand::Show);
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        crash::install_pending(last_crash, cx);
        irori_ui::i18n::apply_system_language_on_first_run(&backend);
        irori_ui::init(backend.clone(), cx);
        irori_ui::i18n::register(strings::CATALOGS);
        irori_ui::hooks::install(stores::hooks(), cx);
        irori_ui::deals_steam_hooks::install(stores::deals_steam_hooks(), cx);
        irori_ui::art_picker::install(irori_library::open_art_picker_dialog, cx);
        irori_ui::art::set_burst_drain_hook(|cx| {
            cx.defer(|cx| crate::tray_hide::sweep_executors(cx, "art_burst_done"));
        });
        irori_bigpicture::init(cx);
        irori_library::init(cx);
        irori_manage::init(cx);
        irori_settings::init(cx);
        irori_game::init(cx);
        irori_game::install_hooks(stores::game_hooks(), cx);
        let epic = stores::EPIC.get().map(|epic| epic.main());
        irori_manage::install_epic_store(epic.clone(), cx);
        irori_settings::install_store_handles(stores::STEAM.get().cloned(), cx);
        irori_game::install_store_handles(epic, stores::GOG.get().cloned(), cx);
        if let Some(steam) = stores::STEAM.get() {
            irori_manage::install_steam_store(steam.clone(), cx);
            irori_manage::install_steam_library_store(steam.clone(), cx);
        }
        #[cfg(target_os = "linux")]
        if let Some(xbox) = stores::XBOX.get() {
            irori_manage::install_xbox_store(xbox.clone(), cx);
        }
        if let Some(recomp) = stores::RECOMP.get() {
            irori_manage::install_recomp_store(recomp.clone(), cx);
            irori_game::install_recomp_store(recomp.clone(), cx);
        }
        if let Some(sideload) = stores::SIDELOAD.get() {
            irori_library::install_sideload_store(sideload.clone(), cx);
            if let Some(launchers) = stores::LAUNCHERS.get() {
                irori_manage::install_launchers_store(launchers.clone(), cx);
            }
            if let Some(emulation) = stores::EMULATION.get() {
                irori_library::install_emulation_store(emulation.clone(), cx);
                irori_manage::install_emulation_store(emulation.clone(), cx);
                irori_settings::install_emulation_store(emulation.clone(), cx);
            }
        }
        actions::bind_keys(cx);
        cx.set_quit_mode(QuitMode::Explicit);
        {
            let shutdown_backend = backend.clone();
            cx.on_app_quit(move |_| {
                let b = shutdown_backend.clone();
                async move {
                    let worker = b.clone();
                    let handle = b.spawn(async move {
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_secs(5),
                            worker.shutdown(),
                        )
                        .await;
                    });
                    let _ = handle.await;
                }
            })
            .detach();
        }
        let prefs = backend.settings.app().ui.clone();
        irori_ui::theme::apply(&prefs, None, cx);

        launcher_sync::start(backend.clone());
        deals_alerts::start(backend.clone());
        if let Some(steam) = stores::STEAM.get() {
            steam_collections::start_auto_sync(backend.clone(), steam.clone());
        }
        let app = Arc::new(Mutex::new(AppHandles::default()));
        #[cfg(unix)]
        {
            let quit_tx = tx.clone();
            backend.spawn(async move {
                let mut sigterm =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = async {
                        match sigterm.as_mut() {
                            Some(signal) => {
                                signal.recv().await;
                            }
                            None => std::future::pending::<()>().await,
                        }
                    } => {}
                }
                let _ = quit_tx.unbounded_send(ShellCommand::Quit);
            });
        }
        if !irori_core::platform::in_standalone_session() {
            start_tray(&backend, tx.clone(), app.clone(), cx);
        }
        tray_hide::install(app.clone(), cx);
        {
            let (show, window, launch) = (app.clone(), app.clone(), app.clone());
            quick_launch::install(
                quick_launch::ShellAccess {
                    show: std::rc::Rc::new(move |cx| open_main_window(&show, cx)),
                    window: std::rc::Rc::new(move || window.lock().window.map(Into::into)),
                    launch: std::rc::Rc::new(move |id, cx| launch_from_outside(id, &launch, cx)),
                },
                cx,
            );
            let tx = tx.clone();
            quick_launch::follow_shortcut(
                move || {
                    let _ = tx.unbounded_send(ShellCommand::QuickLaunch);
                },
                cx,
            );
        }
        {
            // The in-game overlay's "Back to Irori".
            let app = app.clone();
            irori_bigpicture::overlay::install_show_irori(move |cx| open_main_window(&app, cx), cx);
        }
        {
            let (open, launch) = (app.clone(), app.clone());
            irori_ui::system_notify::install(
                move |route, cx| {
                    open_main_window(&open, cx);
                    if let Some(route) = route {
                        nav::navigate(route, cx);
                    }
                },
                move |id, cx| launch_from_outside(id, &launch, cx),
                cx,
            );
        }

        // Pre-warm Linux HUD hardware detection in the background so opening
        // Performance HUD settings shows real GPU/CPU names on the first frame.
        #[cfg(target_os = "linux")]
        backend.spawn(async {
            let _ = irori_core::task::spawn_blocking(
                irori_runtime::hud::hardware_linux::detect_linux_hud_env,
            )
            .await;
        });

        // Steam's Game Mode has no tray to come back from. A game launched
        // with no window asked for none: the game is what shows, and
        // starting Irori again brings the window.
        // The quick launcher alone opens no main window either, while a
        // tray brings it back.
        let can_hide = !irori_core::platform::in_steam_gamepad_ui()
            && !irori_core::platform::in_standalone_session()
            && ((cfg!(target_os = "linux") && !backend.settings.app().no_tray_icon)
                || app.lock().tray.is_some());
        let start_hidden = !irori_core::platform::in_standalone_session()
            && (cli.launch_without_window()
                || (can_hide
                    && (((cli.minimized || backend.settings.app().start_in_tray)
                        && !cli.has_request())
                        || cli.quick_launch_only()
                        || cli.open_launcher_only())));
        if !start_hidden {
            open_main_window(&app, cx);
            let app_settings = backend.settings.app();
            let game_mode = app_settings.ui.big_picture_in_game_mode
                && irori_core::platform::in_steam_gamepad_ui();
            if app_settings.start_in_console_mode
                || game_mode
                || irori_core::platform::in_standalone_session()
            {
                nav::navigate(Route::BigPicture, cx);
            }
        }
        handle_cli(&cli, &app, cx);
        listen(rx, tx.clone(), app.clone(), cx);
        tray_hide::install_quit_on_close(app, cx);
    });
    instance::release();
    Ok(())
}

/// Limit glibc malloc arenas on Linux/gnu.
///
/// When `mimalloc` is active as Rust's global allocator, this applies only to
/// C allocations (such as Mesa, Vulkan, and other system libraries); under
/// `--no-default-features` it also bounds Rust worker-thread arenas.
fn limit_malloc_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only adjusts allocator tunables; called before other threads allocate.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

#[derive(Default)]
struct AppHandles {
    window: Option<WindowHandle<Root>>,
    tray: Option<tray::TrayHandle>,
    /// The window closed to the tray while these games play.
    hidden: Option<tray_hide::Hidden>,
}

/// Log to stderr and the launcher log file. Headless commands (`gui = false`)
/// default to warnings only so their output stays readable.
fn init_logging(gui: bool) {
    use tracing_subscriber::prelude::*;
    let default = if gui { "info" } else { "warn" };
    let filter = log_filter(default);
    restrict_logs_dir();
    let file = gui
        .then(|| {
            let path = Paths::get().launcher_log_file();
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
            // Keep the previous session's log for bug reports.
            let _ = std::fs::rename(&path, path.with_extension("log.old"));
            std::fs::File::create(&path).ok()
        })
        .flatten();
    let registry = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
    match file {
        Some(f) => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(f)),
            )
            .init(),
        None => registry.init(),
    }
}

fn log_filter(default: &str) -> tracing_subscriber::EnvFilter {
    let mut filter =
        tracing_subscriber::EnvFilter::try_from_env("IRORI_LOG").unwrap_or_else(|_| {
            let mut base = tracing_subscriber::EnvFilter::new(default);
            // ashpd creates short-lived portal Request/Session proxies whose
            // default zbus GetAll property cache races object lifetime and logs
            // harmless UnknownMethod warnings.
            if let Ok(directive) = "zbus::proxy=error".parse() {
                base = base.add_directive(directive);
            }
            base
        });
    // comet logs network errors with their address, and the address of a
    // token refresh holds the GOG refresh token. Logs get shared.
    if let Ok(directive) = "comet=off".parse() {
        filter = filter.add_directive(directive);
    }
    filter
}

/// Logs can hold paths and account names: only the user may enter the folder.
fn restrict_logs_dir() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Paths::get().logs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)) {
            eprintln!("restricting {}: {e}", dir.display());
        }
    }
}

fn open_main_window(app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    #[cfg(target_os = "macos")]
    cx.activate(true);
    // Cancel any pending or active tray-hide memory reclaim sweep so GPUI
    // background workers are immediately available for the reopened window.
    tray_hide::cancel_reclaim(cx);
    // Opened for any reason, the window is no longer waiting in the tray
    // for a game to end.
    app.lock().hidden = None;
    let existing = app.lock().window;
    if let Some(handle) = existing
        && handle
            .update(cx, |_, window, cx| {
                // Windows activates by simulating an Alt press, which an
                // active window takes as a press of its own: it waits in menu
                // mode and stops painting until the next input.
                if !window.is_window_active() {
                    window.activate_window();
                    irori_ui::state::run_infallible(cx, irori_services::power::activate_window())
                        .detach();
                }
            })
            .is_ok()
    {
        return;
    }
    let prefs = models(cx).settings.read(cx).app.ui.clone();
    let route = shell::initial_route(cx);
    let (bounds, display_id) = placement::open_bounds(&prefs, cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(size(px(800.), px(540.))),
        app_id: Some("irori".into()),
        // Irori draws its own title bar; ask Wayland compositors not to add one.
        window_decorations: Some(WindowDecorations::Client),
        // The backdrop from the first frame, so a translucent window never
        // flashes opaque. The shell keeps it in step from here on.
        window_background: irori_ui::glass::window_background(shell::initial_glass(&route, cx)),
        ..TitleBar::window_options()
    };
    nav::navigator(cx).update(cx, |n, cx| n.replace(route, cx));
    match gpui_kit::open_window(options, cx, |window, cx| {
        let shell = cx.new(|cx| AppShell::new(window, cx));
        let focus = shell.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        shell
    }) {
        Ok((handle, _)) => {
            app.lock().window = handle.downcast::<Root>();
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            // Wayland compositors (notably KWin) may keep a newly mapped window
            // unfocused behind a fullscreen game; ask KWin to activate it once mapped.
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                cx.update(|cx| {
                    irori_ui::state::run_infallible(cx, irori_services::power::activate_window())
                        .detach();
                });
            })
            .detach();
        }
        Err(e) => tracing::error!("opening window: {e:#}"),
    }
}

fn handle_cli(cli: &Cli, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if cli.quick_launch {
        quick_launch::toggle(cx);
    }
    if cli.save_clip {
        irori_ui::backend(cx).save_clip();
    }
    if cli.screenshot {
        let backend = irori_ui::backend(cx);
        backend.take_screenshot(backend.running_games().into_iter().next());
    }
    if let Some(id) = &cli.open {
        open_main_window(app, cx);
        nav::navigate(Route::Game(id.clone()), cx);
    }
    if let Some(tab) = &cli.stores_tab {
        irori_manage::request_stores_tab(tab, cx);
    }
    if let Some(route) = &cli.route {
        open_main_window(app, cx);
        nav::navigate(route.clone(), cx);
    }
    if cli.big_picture {
        open_main_window(app, cx);
        nav::navigate(Route::BigPicture, cx);
    }
    if let Some(slug) = &cli.lutris
        && !blocked_by_viewer_mode(app, cx)
    {
        open_main_window(app, cx);
        let window = app.lock().window;
        if let Some(handle) = window {
            let slug = slug.clone();
            // The dialog lives on the window's root, which `update` holds:
            // open it once this update is over.
            let _ = handle.update(cx, |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    irori_library::open_lutris_installer(Some(slug), window, cx)
                })
            });
        }
    }
    if let Some(link) = &cli.nxm
        && !blocked_by_viewer_mode(app, cx)
    {
        open_main_window(app, cx);
        let window = app.lock().window;
        if let Some(handle) = window {
            let link = link.clone();
            let _ = handle.update(cx, |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    irori_game::open_nxm_dialog(&link, window, cx)
                })
            });
        }
    }
    if let Some(link) = &cli.thunderstore
        && !blocked_by_viewer_mode(app, cx)
    {
        open_main_window(app, cx);
        let window = app.lock().window;
        if let Some(handle) = window {
            let link = link.clone();
            let _ = handle.update(cx, |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    irori_game::open_thunderstore_link_dialog(&link, window, cx)
                })
            });
        }
    }
    if let Some(file) = &cli.windows_file
        && !blocked_by_viewer_mode(app, cx)
    {
        open_main_window(app, cx);
        let window = app.lock().window;
        if let Some(handle) = window {
            let file = file.clone();
            let _ = handle.update(cx, |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    irori_game::open_windows_file_dialog(file, window, cx)
                })
            });
        }
    }
    if let Some(uri) = &cli.windows_uri
        && !blocked_by_viewer_mode(app, cx)
    {
        open_main_window(app, cx);
        let window = app.lock().window;
        if let Some(handle) = window {
            let uri = uri.clone();
            let _ = handle.update(cx, |_, window, cx| {
                window.defer(cx, move |window, cx| {
                    // Any web page can open a link: one opening links in a
                    // loop must not pile up pickers, or cover a question the
                    // user is already answering.
                    if !window.has_active_dialog(cx) {
                        irori_game::open_windows_uri_dialog(uri, window, cx)
                    }
                })
            });
        }
    }
    if let Some(id) = &cli.open_launcher {
        open_launcher(id, app, cx);
    }
    if let Some(id) = &cli.launch {
        if cli.launch_from_link {
            confirm_link_launch(id.clone(), app, cx);
        } else {
            launch_from_outside(id.clone(), app, cx);
        }
    }
}

fn listen(
    mut rx: mpsc::UnboundedReceiver<ShellCommand>,
    tx: mpsc::UnboundedSender<ShellCommand>,
    app: Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(cmd) = rx.next().await {
            let app = app.clone();
            cx.update(|cx| match cmd {
                ShellCommand::Show => open_main_window(&app, cx),
                ShellCommand::OpenRoute(route) => {
                    open_main_window(&app, cx);
                    nav::navigate(route, cx);
                }
                ShellCommand::Quit => cx.quit(),
                ShellCommand::Launch(id) => launch_from_outside(id, &app, cx),
                ShellCommand::BigPicture => {
                    open_main_window(&app, cx);
                    nav::navigate(Route::BigPicture, cx);
                }
                ShellCommand::SaveClip => irori_ui::backend(cx).save_clip(),
                ShellCommand::QuickLaunch => quick_launch::toggle(cx),
                ShellCommand::Wait(args, waiter) => {
                    waiting::serve(&Cli::parse(args), waiter, &app, tx.clone(), cx)
                }
                ShellCommand::LeaveBigPicture => {
                    if nav::navigator(cx).read(cx).current() == &Route::BigPicture {
                        irori_bigpicture::exit_big_picture(cx);
                    }
                }
                ShellCommand::Args(args) => {
                    let cli = Cli::parse(args);
                    if !cli.has_request() {
                        open_main_window(&app, cx);
                    }
                    handle_cli(&cli, &app, cx);
                }
            });
        }
    })
    .detach();
}

#[cfg(target_os = "linux")]
fn start_tray(
    backend: &Backend,
    tx: mpsc::UnboundedSender<ShellCommand>,
    app: Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    use irori_core::TrayIconMode;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct TrayLifecycle {
        mode: TrayIconMode,
        generation: u64,
        icon_rev: u64,
        starting: bool,
    }

    let initial = backend.settings.app().tray_icon_mode();
    let state = Rc::new(RefCell::new(TrayLifecycle {
        mode: initial,
        generation: 0,
        icon_rev: 0,
        starting: false,
    }));

    let spawn_tray =
        {
            let state = state.clone();
            let app = app.clone();
            let tx = tx.clone();
            move |mode: TrayIconMode, open_window_on_unavailable: bool, cx: &mut App| {
                let my_gen = {
                    let mut s = state.borrow_mut();
                    s.generation = s.generation.wrapping_add(1);
                    s.starting = true;
                    s.generation
                };
                let tx = tx.clone();
                let dark = gpui_kit::component::ActiveTheme::theme(cx).is_dark();
                let task = irori_ui::state::run_infallible(cx, async move {
                    tray::start(tx, mode, dark).await
                });
                let state = state.clone();
                let app = app.clone();
                cx.spawn(async move |cx| {
                    let Some(Some(handle)) = task.await else {
                        cx.update(|cx| {
                            let mut s = state.borrow_mut();
                            if s.generation == my_gen {
                                s.starting = false;
                            }
                            if open_window_on_unavailable {
                                open_main_window(&app, cx);
                            }
                        });
                        return;
                    };
                    cx.update(|cx| {
                        let b = irori_ui::backend(cx);
                        let stale_or_off = {
                            let mut s = state.borrow_mut();
                            if s.generation != my_gen || s.mode == TrayIconMode::Off {
                                true
                            } else {
                                s.starting = false;
                                false
                            }
                        };
                        if stale_or_off {
                            b.spawn(async move { tray::stop(&handle).await });
                            return;
                        }
                        app.lock().tray = Some(handle.clone());
                        let desired = state.borrow().mode;
                        if desired != mode {
                            let rev = {
                                let mut s = state.borrow_mut();
                                s.icon_rev = s.icon_rev.wrapping_add(1);
                                s.icon_rev
                            };
                            let h = handle.clone();
                            b.spawn(async move { tray::set_icon(&h, desired, rev).await });
                        }
                        let (recent_specs, fav_specs) = tray_game_specs(&b);
                        let replay = b.replay().is_some();
                        let h = handle.clone();
                        b.spawn(async move {
                            let (recent, favorites) = irori_core::task::spawn_blocking(move || {
                                (
                                    resolve_tray_entries(recent_specs),
                                    resolve_tray_entries(fav_specs),
                                )
                            })
                            .await
                            .unwrap_or_default();
                            tray::set_games(&h, recent, favorites).await;
                            tray::set_replay(&h, replay).await;
                        });
                    });
                })
                .detach();
            }
        };

    watch_replay_for_tray(app.clone(), cx);
    watch_recent_for_tray(app.clone(), cx);
    watch_theme_for_tray(app.clone(), cx);

    if initial != TrayIconMode::Off {
        spawn_tray(initial, true, cx);
    }

    let settings = models(cx).settings.clone();
    let observed = settings.clone();
    cx.observe(&observed, move |_, cx| {
        let next = settings.read(cx).app.tray_icon_mode();
        let prev = state.borrow().mode;
        if next == prev {
            return;
        }
        state.borrow_mut().mode = next;
        let b = irori_ui::backend(cx);
        if next == TrayIconMode::Off {
            {
                let mut s = state.borrow_mut();
                s.generation = s.generation.wrapping_add(1);
                s.starting = false;
            }
            if let Some(old) = app.lock().tray.take() {
                b.spawn(async move { tray::stop(&old).await });
            }
            return;
        }
        if let Some(handle) = app.lock().tray.clone() {
            let rev = {
                let mut s = state.borrow_mut();
                s.icon_rev = s.icon_rev.wrapping_add(1);
                s.icon_rev
            };
            b.spawn(async move { tray::set_icon(&handle, next, rev).await });
        } else if !state.borrow().starting {
            spawn_tray(next, false, cx);
        }
    })
    .detach();
}

/// Offer "Save clip" in the tray while the replay buffer records. It starts
/// and stops with the "playing" status, so the status model says when.
#[cfg(target_os = "linux")]
fn watch_replay_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    let statuses = models(cx).statuses.clone();
    let last = std::rc::Rc::new(std::cell::Cell::new(false));
    cx.observe(&statuses, move |_, cx| {
        let b = irori_ui::backend(cx);
        let replay = b.replay().is_some();
        if last.replace(replay) != replay
            && let Some(h) = app.lock().tray.clone()
        {
            b.spawn(async move { tray::set_replay(&h, replay).await });
        }
    })
    .detach();
}

/// Keep Linux tray menu Lucide icon colors aligned with Irori's Light/Dark theme.
#[cfg(target_os = "linux")]
fn watch_theme_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    use gpui_kit::component::{ActiveTheme as _, Theme};
    let last = std::rc::Rc::new(std::cell::Cell::new(Some(cx.theme().is_dark())));
    cx.observe_global::<Theme>(move |cx| {
        let dark = cx.theme().is_dark();
        if last.replace(Some(dark)) != Some(dark)
            && let Some(h) = app.lock().tray.clone()
        {
            irori_ui::backend(cx).spawn(async move { tray::set_dark(&h, dark).await });
        }
    })
    .detach();
}

#[cfg(not(target_os = "linux"))]
fn start_tray(
    backend: &Backend,
    tx: mpsc::UnboundedSender<ShellCommand>,
    app: Arc<Mutex<AppHandles>>,
    cx: &mut App,
) {
    use gpui_kit::component::ActiveTheme as _;
    use irori_core::TrayIconMode;

    follow_theme_in_menus(app.clone(), cx);
    watch_recent_for_tray(app.clone(), cx);

    let initial = backend.settings.app().tray_icon_mode();
    let dark = cx.theme().is_dark();
    if initial != TrayIconMode::Off
        && let Some(handle) = tray::start(tx.clone(), initial, dark)
    {
        app.lock().tray = Some(handle.clone());
        let (recent_specs, fav_specs) = tray_game_specs(backend);
        tray::set_games(
            &handle,
            resolve_tray_entries(recent_specs),
            resolve_tray_entries(fav_specs),
        );
    }

    let settings = models(cx).settings.clone();
    let observed = settings.clone();
    let last = std::rc::Rc::new(std::cell::Cell::new(initial));
    cx.observe(&observed, move |_, cx| {
        let next = settings.read(cx).app.tray_icon_mode();
        if last.replace(next) == next {
            return;
        }
        if next == TrayIconMode::Off {
            if app.lock().tray.take().is_some() {
                tray::stop();
            }
            return;
        }
        if app.lock().tray.is_some() {
            tray::set_icon(next);
        } else if let Some(handle) = tray::start(tx.clone(), next, cx.theme().is_dark()) {
            let b = irori_ui::backend(cx);
            app.lock().tray = Some(handle.clone());
            let (recent_specs, fav_specs) = tray_game_specs(&b);
            tray::set_games(
                &handle,
                resolve_tray_entries(recent_specs),
                resolve_tray_entries(fav_specs),
            );
        }
    })
    .detach();
}

/// Draw the tray's menu in Irori's light or dark, as its window is
/// (Windows; macOS menus follow the system on their own).
#[cfg(not(target_os = "linux"))]
fn follow_theme_in_menus(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    use gpui_kit::component::{ActiveTheme as _, Theme};
    let last = std::rc::Rc::new(std::cell::Cell::new(None));
    let apply = move |cx: &mut App| {
        let dark = cx.theme().is_dark();
        if last.replace(Some(dark)) != Some(dark) {
            menu_theme::follow(dark);
            if let Some(h) = app.lock().tray.clone() {
                tray::set_dark(&h, dark);
            }
        }
    };
    apply(cx);
    cx.observe_global::<Theme>(apply).detach();
}
