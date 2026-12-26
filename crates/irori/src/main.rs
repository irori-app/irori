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
#[cfg(feature = "services-discover")]
mod deals_alerts;
mod export;
mod external_launch;
mod headless;
mod helpers;
mod icons;
mod instance;
mod launcher_sync;
mod lutris;
#[cfg(not(target_os = "linux"))]
mod menu_theme;
mod pages;
mod palette;
#[cfg(test)]
mod pass2_ui_tests;
mod placement;
mod playing;
mod playnite;
mod quick_launch;
mod routing;
mod shell;
mod sidebar;
mod steam_collections;
mod store_ports;
mod stores;
mod strings;
mod title_bar;
mod title_bar_media;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(not(target_os = "linux"))]
#[path = "tray_native.rs"]
mod tray;
mod tray_hide;
mod tray_icons;
mod tray_lifecycle;
mod tray_recent;
use tray_lifecycle::start_tray;
#[cfg(test)]
use tray_recent::recent_games_for_tray;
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
    Args(Vec<String>, Option<String>),
    /// Arguments of an invocation that waits for the session it asks for.
    Wait(Vec<String>, Arc<instance::Waiter>, Option<String>),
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
        #[expect(unsafe_code, reason = "OS startup/environment FFI call")]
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
            #[expect(unsafe_code, reason = "OS startup/environment FFI call")]
            unsafe {
                std::env::set_var(var, portable_home.join(sub));
            }
        }
    }
}

/// Register the enabled service satellite crates on `backend`.
pub(crate) fn register_service_satellites(_backend: &Backend) {
    #[cfg(feature = "services-backups")]
    irori_services_backups::register(_backend);
    #[cfg(feature = "services-mods")]
    irori_services_mods::register(_backend);
    #[cfg(feature = "services-discover")]
    irori_services_discover::register(_backend);
    #[cfg(feature = "services-media-tuning")]
    irori_services_media_tuning::register(_backend);
}

pub(crate) fn save_clip(_backend: &Backend) {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.save_clip();
    }
}

pub(crate) fn active_replay_title(_backend: &Backend) -> Option<String> {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.replay().map(|r| r.title)
    }
    #[cfg(not(feature = "services-media-tuning"))]
    None
}

fn main() -> Result<()> {
    #[cfg(target_os = "linux")]
    helpers::prepare_linux_launch()?;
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
        return cli::validate_forwarded_instance(&cli);
    };
    init_logging(true);
    crash::install_and_log_startup();
    irori_core::relocation::relocate_current();
    limit_malloc_arenas();
    irori_secrets::use_os_keyring();
    if irori_core::platform::in_standalone_session() {
        // Defer interactive Secret Service unlock dialogs on standalone
        // autologin boot so gcr-prompter cannot freeze input over gamescope.
        // The user can unlock on demand from Quick Access -> System.
        irori_secrets::defer_interactive_unlock();
    }

    let backend = Backend::start(stores::build)?;
    stores::install_sideload_bridge(&backend);
    let last_crash = crash::take_last_crash();
    let (tx, rx) = mpsc::unbounded::<ShellCommand>();
    {
        let tx = tx.clone();
        instance::serve(listener, backend.runtime().handle(), move |received| {
            let command = match received.waiter {
                Some(waiter) => {
                    ShellCommand::Wait(received.args, Arc::new(waiter), received.activation_token)
                }
                None => ShellCommand::Args(received.args, received.activation_token),
            };
            let _ = tx.unbounded_send(command);
        })?;
    }

    let (icon_overlay, assets) = icons::IroriAssets::shared();
    let application = gpui_kit::application().with_assets(assets);
    let url_tx = tx.clone();
    application.on_open_urls(move |urls| {
        let _ = url_tx.unbounded_send(ShellCommand::Args(urls, None));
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
        irori_ui::art_picker::install(irori_import_dialogs::open_art_picker_dialog, cx);
        irori_ui::art::set_burst_drain_hook(|cx| {
            cx.defer(crate::tray_hide::schedule_art_burst_reclaim);
        });
        init_features(cx);
        irori_game::install_hooks(stores::game_hooks(), cx);
        install_feature_store_handles(cx);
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
        helpers::apply_boot_safety(&cli, icon_overlay, &backend, cx);

        start_background_services(&backend);
        let app = Arc::new(Mutex::new(AppHandles::default()));
        #[cfg(unix)]
        install_unix_signal_quit(&backend, tx.clone());
        if !irori_core::platform::in_standalone_session() {
            start_tray(&backend, tx.clone(), app.clone(), cx);
        }
        tray_hide::install(app.clone(), cx);
        let (show, window, launch, overlay, open, notify_launch) = (
            app.clone(),
            app.clone(),
            app.clone(),
            app.clone(),
            app.clone(),
            app.clone(),
        );
        quick_launch::install(
            quick_launch::ShellAccess {
                show: std::rc::Rc::new(move |cx| open_main_window(&show, cx)),
                window: std::rc::Rc::new(move || window.lock().window.map(Into::into)),
                launch: std::rc::Rc::new(move |id, cx| launch_from_outside(id, &launch, cx)),
            },
            cx,
        );
        let ql_tx = tx.clone();
        quick_launch::follow_shortcut(
            move || _ = ql_tx.unbounded_send(ShellCommand::QuickLaunch),
            cx,
        );
        irori_bp_overlay::overlay::install_show_irori(move |cx| open_main_window(&overlay, cx), cx);
        irori_ui::system_notify::install(
            move |route, cx| {
                open_main_window(&open, cx);
                if let Some(route) = route {
                    nav::navigate(route, cx);
                }
            },
            move |id, cx| launch_from_outside(id, &notify_launch, cx),
            cx,
        );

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

#[cfg(unix)]
fn install_unix_signal_quit(backend: &Backend, quit_tx: mpsc::UnboundedSender<ShellCommand>) {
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
        if let Err(err) = quit_tx.unbounded_send(ShellCommand::Quit) {
            tracing::debug!("forwarding Unix quit signal failed: {err}");
        }
    });
}

fn start_background_services(backend: &Backend) {
    #[cfg(target_os = "linux")]
    if irori_runtime::next_hud::supported() {
        backend.spawn(async {
            // Resolve the target for automatic HUD rows even if Settings is never opened.
            drop(irori_services::displays::cached_displays(false).await);
        });
        backend.spawn(async {
            loop {
                if let Err(err) =
                    irori_runtime::next_hud::run(irori_runtime::next_hud::Action::Daily, None).await
                {
                    tracing::warn!(%err,"MangoHud Next");
                }
                tokio::time::sleep(std::time::Duration::from_secs(86400)).await;
            }
        });
    }
    backend.spawn(async {
        let cache_dir = Paths::get().cache.clone();
        if let Ok(Err(e)) = irori_core::task::spawn_blocking(move || {
            irori_extensions::sign_in::sweep_orphaned_signin_dirs(&cache_dir)
        })
        .await
        {
            tracing::warn!("sweeping orphaned sign-in dirs failed: {e:#}");
        }
    });
    launcher_sync::start(backend.clone());
    #[cfg(feature = "services-discover")]
    deals_alerts::start(backend.clone());
    #[cfg(feature = "store-steam")]
    if let Some(steam) = stores::STEAM.get() {
        steam_collections::start_auto_sync(backend.clone(), steam.clone());
    }
}

fn init_features(cx: &mut gpui_kit::App) {
    macro_rules! opt {
        ($f:literal, $call:expr) => {
            #[cfg(feature = $f)]
            $call;
        };
    }
    irori_bp_overlay::init(cx);
    opt!("feature-bp-tuning", irori_bp_tuning::init(cx));
    opt!("feature-bp-store", irori_bp_store::init(cx));
    irori_bigpicture::init(cx);
    irori_library::init(cx);
    irori_import_dialogs::init(cx);
    irori_ui::import_dialogs::install(stores::import_dialog_hooks(), cx);
    opt!("feature-stats", irori_stats::init());
    irori_manage::init(cx);
    irori_downloads::init(cx);
    irori_onboarding::init(cx);
    opt!("feature-mods", irori_feature_mods::init(cx));
    opt!("feature-discover", irori_discover::init(cx));
    opt!("feature-emulators", irori_emulators::init(cx));
    opt!("feature-wine", irori_wine::init(cx));
    irori_settings::init(cx);
    opt!("feature-extensions", irori_extensions_ui::init(cx));
    opt!("feature-hud", irori_hud::init(cx));
    opt!("feature-graphics-tuning", irori_graphics_tuning::init(cx));
    opt!("feature-controller", irori_controller::init(cx));
    irori_game::init(cx);
}

fn install_feature_store_handles(cx: &mut gpui_kit::App) {
    store_ports::install(cx);
    #[cfg(all(target_os = "linux", feature = "store-xbox"))]
    if let Some(xbox) = stores::XBOX.get() {
        irori_manage::install_xbox_store(stores::xbox_account_store(xbox.clone()), cx);
    }
    #[cfg(feature = "store-emulation")]
    if let Some(emulation) = stores::EMULATION.get() {
        irori_settings::install_emulation_store(stores::launchbox_store(emulation.clone()), cx);
    }
}

/// Limit glibc malloc arenas on Linux/gnu.
///
/// When `mimalloc` is active as Rust's global allocator, this applies only to
/// C allocations (such as Mesa, Vulkan, and other system libraries); under
/// `--no-default-features` it also bounds Rust worker-thread arenas.
fn limit_malloc_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only adjusts allocator tunables; called before other threads allocate.
    #[expect(unsafe_code, reason = "OS startup/environment FFI call")]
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
    let filter = helpers::log_filter(default);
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
    let app_settings = models(cx).settings.read(cx).app.clone();
    let route = shell::initial_route(cx);
    let preferred_display = (route == Route::BigPicture
        || irori_core::platform::in_standalone_session()
        || app_settings.start_in_console_mode)
        .then(|| app_settings.big_picture.preferred_display.as_deref())
        .flatten();
    let (bounds, display_id) =
        placement::open_bounds_with_preferred(&app_settings.ui, preferred_display, cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(size(px(800.), px(540.))),
        app_id: Some("app.irori.Irori".into()),
        // Irori draws its own title bar; ask Wayland compositors not to add one.
        window_decorations: Some(WindowDecorations::Client),
        // The backdrop from the first frame, so a translucent window never
        // flashes opaque. The shell keeps it in step from here on.
        window_background: irori_ui::glass::window_background(shell::initial_glass(&route, cx)),
        ..TitleBar::window_options()
    };
    nav::navigator(cx).update(cx, |n, cx| n.replace(route, cx));
    let armed = helpers::arm_boot_sentinel(&irori_ui::backend(cx));
    match gpui_kit::open_window(options, cx, |window, cx| {
        helpers::clear_after_first_paint(armed, window);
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

fn open_route(app: &Arc<Mutex<AppHandles>>, route: Route, cx: &mut App) {
    open_main_window(app, cx);
    nav::navigate(route, cx);
}

fn open_deferred_dialog(
    app: &Arc<Mutex<AppHandles>>,
    cx: &mut App,
    open: impl FnOnce(&mut gpui_kit::Window, &mut App) + 'static,
) {
    if blocked_by_viewer_mode(app, cx) {
        return;
    }
    open_main_window(app, cx);
    if let Some(handle) = app.lock().window {
        // Dialogs live on the window's root, which `update` holds: defer opening.
        let _ = handle.update(cx, |_, window, cx| window.defer(cx, open));
    }
}

fn handle_cli(cli: &Cli, app: &Arc<Mutex<AppHandles>>, cx: &mut App) {
    if cli.quick_launch {
        quick_launch::toggle(cx);
    }
    if cli.save_clip {
        save_clip(&irori_ui::backend(cx));
    }
    if cli.screenshot {
        let backend = irori_ui::backend(cx);
        backend.take_screenshot(backend.running_games().into_iter().next());
    }
    if let Some(id) = &cli.open {
        open_route(app, Route::Game(id.clone()), cx);
    }
    if let Some(tab) = &cli.stores_tab {
        irori_manage::request_stores_tab(tab, cx);
    }
    if let Some(route) = &cli.route {
        open_route(app, route.clone(), cx);
    }
    if cli.big_picture {
        open_route(app, Route::BigPicture, cx);
    }
    if let Some(slug) = cli.lutris.clone() {
        open_deferred_dialog(app, cx, move |w, cx| {
            irori_import_dialogs::open_lutris_installer(Some(slug), w, cx)
        });
    }
    #[cfg(feature = "feature-mods")]
    if let Some(link) = cli.nxm.clone() {
        open_deferred_dialog(app, cx, move |w, cx| {
            irori_feature_mods::open_nxm_dialog(&link, w, cx)
        });
    }
    #[cfg(feature = "feature-mods")]
    if let Some(link) = cli.thunderstore.clone() {
        open_deferred_dialog(app, cx, move |w, cx| {
            irori_feature_mods::open_thunderstore_link_dialog(&link, w, cx)
        });
    }
    if let Some(file) = cli.windows_file.clone() {
        open_deferred_dialog(app, cx, move |w, cx| {
            irori_game::open_windows_file_dialog(file, w, cx)
        });
    }
    if let Some(uri) = cli.windows_uri.clone() {
        open_deferred_dialog(app, cx, move |w, cx| {
            // Avoid piling up pickers or covering an active prompt from a looping page.
            if !w.has_active_dialog(cx) {
                irori_game::open_windows_uri_dialog(uri, w, cx)
            }
        });
    }
    if let Some(id) = &cli.open_launcher {
        open_launcher(id, app, cx);
    }
    if cli.addon.is_some() {
        open_route(app, Route::Settings("addons".into()), cx);
    }
    #[cfg(feature = "feature-extensions")]
    helpers::open_cli_addons(cli, |f| open_deferred_dialog(app, cx, f));
    if let Some(id) = &cli.launch {
        if cli.launch_from_link {
            confirm_link_launch(id.clone(), app, cx);
        } else {
            launch_from_outside(id.clone(), app, cx);
        }
    }
}

/// Installs a forwarded Wayland `xdg-activation` token around window opening
/// or activation on Linux and restores any previous token afterwards.
fn with_activation_token<R>(token: Option<String>, f: impl FnOnce() -> R) -> R {
    #[cfg(target_os = "linux")]
    {
        struct Restore(Option<String>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = gpui_linux::replace_activation_token(self.0.take());
            }
        }
        let _restore = token.map(|tok| Restore(gpui_linux::replace_activation_token(Some(tok))));
        f()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = token;
        f()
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
                ShellCommand::OpenRoute(route) => open_route(&app, route, cx),
                ShellCommand::Quit => cx.quit(),
                ShellCommand::Launch(id) => launch_from_outside(id, &app, cx),
                ShellCommand::BigPicture => open_route(&app, Route::BigPicture, cx),
                ShellCommand::SaveClip => save_clip(&irori_ui::backend(cx)),
                ShellCommand::QuickLaunch => quick_launch::toggle(cx),
                ShellCommand::Wait(args, waiter, activation_token) => {
                    with_activation_token(activation_token, || {
                        waiting::serve(&Cli::parse(args), waiter, &app, tx.clone(), cx);
                    });
                }
                ShellCommand::LeaveBigPicture => {
                    if nav::navigator(cx).read(cx).current() == &Route::BigPicture {
                        irori_bigpicture::exit_big_picture(cx);
                    }
                }
                ShellCommand::Args(args, activation_token) => {
                    let cli = Cli::parse(args);
                    if let Err(err) = cli::validate_forwarded_instance(&cli) {
                        tracing::warn!("{err:#}");
                        irori_ui::backend(cx).bus.notice(irori_core::Notice::new(
                            irori_core::NoticeLevel::Warning,
                            err.to_string(),
                        ));
                        return;
                    }
                    with_activation_token(activation_token, || {
                        if !cli.has_request() {
                            open_main_window(&app, cx);
                        }
                        handle_cli(&cli, &app, cx);
                    });
                }
            });
        }
    })
    .detach();
}
