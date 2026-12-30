//! Dialog, launch-flow, and action hook wrappers.

use std::path::PathBuf;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_services::LaunchParams;

use super::{Hooks, NexusEventCallback, NexusModJob, WebViewPointerSink, open_steam_store};

/// Open the "Set up emulation" guide; without the hook, the Emulators page.
pub fn open_emulation_setup(window: &mut Window, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_emulation_setup.clone())
    {
        Some(open) => open(window, cx),
        None => crate::navigate(crate::Route::Emulators, cx),
    }
}

/// Download the local LaunchBox database when the hook is installed.
pub fn download_launchbox(window: &mut Window, cx: &mut App) {
    if let Some(run) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.download_launchbox.clone())
    {
        run(window, cx);
    }
}

/// Open the "Add game" dialog directly in `Emulator` mode with `system_id`
/// pre-selected.
pub fn open_add_emulated_game(system_id: String, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_add_emulated_game.clone())
    {
        open(system_id, window, cx);
    }
}

pub fn open_add_game_in_prefix(
    prefix: PathBuf,
    wine: Option<irori_settings_schema::WineInstallation>,
    as_tool: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_add_game_in_prefix.clone())
    {
        open(prefix, wine, as_tool, window, cx);
    }
}

pub fn open_move_to_prefix(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_move_to_prefix.clone())
    {
        open(id, window, cx);
    }
}

/// Open the "Getting started" checklist modal when the hook is installed.
pub fn open_getting_started(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_getting_started.clone())
    {
        open(window, cx);
    }
}

/// Show `unlocks` of the running game `id` over it; false without the hook
/// or when nothing can show over the game.
pub fn show_unlocks(id: GameId, unlocks: Vec<irori_core::Achievement>, cx: &mut App) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.show_unlocks.clone())
        .is_some_and(|show| show(id, unlocks, cx))
}

/// Play `id`, as its page does; without the hook, open the page, where
/// Play is.
pub fn play_game(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.play.clone()) {
        Some(play) => play(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Install `id`, as its page does; without the hook, open the page, where
/// Install is.
pub fn install_game(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.install.clone()) {
        Some(install) => install(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Open the "Add game" dialog pre-filled with `path` (a downloaded file or folder).
pub fn add_to_library(path: PathBuf, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.add_to_library.clone())
    {
        open(path, window, cx);
    }
}

/// Ask to uninstall `id`, with the game feature's confirmation; without the
/// hook, open the game's page, where Uninstall is.
pub fn uninstall(id: GameId, window: &mut Window, cx: &mut App) {
    match cx.try_global::<Hooks>().and_then(|h| h.uninstall.clone()) {
        Some(open) => open(id, window, cx),
        None => crate::navigate(crate::Route::Game(id), cx),
    }
}

/// Whether the library should suggest reading the Steam library from the
/// Steam client; false without the hook.
pub fn steam_library_hint_shown(cx: &App) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.as_ref())
        .is_some_and(|hint| (hint.shown)(cx))
}

/// Explain and offer reading the Steam library from the Steam client.
pub fn open_steam_library_hint(window: &mut Window, cx: &mut App) {
    if let Some(hint) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.clone())
    {
        (hint.open)(window, cx);
    }
}

/// Stop suggesting to read the Steam library from the Steam client.
pub fn dismiss_steam_library_hint(cx: &mut App) {
    if let Some(hint) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.steam_library_hint.clone())
    {
        (hint.dismiss)(cx);
    }
}

/// Open the unified Diagnostics sheet for `id`, when the game feature hook is installed.
pub fn open_diagnostics(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_diagnostics.clone())
    {
        open(id, window, cx);
    }
}

/// Open the "Edit time played…" dialog for `id`, when the stats feature hook is installed.
pub fn open_playtime_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_playtime_dialog.clone())
    {
        open(id, window, cx);
    }
}

/// Run first-launch / prefix preparation for `id`, when the game feature hook is installed.
pub fn prepare_game(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(run) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.prepare_game.clone())
    {
        run(id, window, cx);
    }
}

/// Open the Aurelia QR login dialog when installed, falling back to
/// `Stores > Steam`.
pub fn open_aurelia_login(window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_aurelia_login.clone())
    {
        open(window, cx);
    } else {
        open_steam_store(window, cx);
    }
}

/// Intercept a launch before spawning when a feature registers a guided
/// pre-launch check (for example, a Recomp `self`-setup first-run dialog).
pub fn before_launch(
    id: &GameId,
    params: &LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.before_launch.clone())
        .is_some_and(|f| f(id, params, window, cx))
}

/// Ask the registered feature resolver to handle a typed launch error (such as
/// missing Recomp BYOD ROM files or missing executable) with a guided modal.
pub fn resolve_launch_error(
    id: &GameId,
    params: LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    cx.try_global::<Hooks>()
        .and_then(|h| h.resolve_launch_error.clone())
        .is_some_and(|f| f(id, params, error, window, cx))
}

/// Open Irori's in-app `irori-sign-in --store --download-dir` Nexus Mods
/// companion window, returning a controller virtual-pointer sink while open.
pub fn open_nexus_window(
    url: String,
    job: Option<NexusModJob>,
    on_event: Option<NexusEventCallback>,
    window: &mut Window,
    cx: &mut App,
) -> Option<WebViewPointerSink> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_nexus_window.clone())?;
    f(url, job, on_event, window, cx)
}

pub fn import_folder(system: Option<String>, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.import_folder.clone())
    {
        open(system, window, cx)
    } else {
        open_emulation_setup(window, cx);
    }
}

/// Choose an emulator for one ROM without leaving its settings.
pub fn open_play_with(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(open) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.open_play_with.clone())
    {
        open(id, window, cx);
    }
}
