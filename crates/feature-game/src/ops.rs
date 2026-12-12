//! Game commands shared by every entry point (game page buttons, menus,
//! keyboard actions, and other features such as library tiles). Each command
//! reports failure to the user through a notification; none only logs.

use std::future::Future;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, PathPromptOptions, SharedString, Task, Window};
use irori_core::{ClientAction, GameId, LaunchOption, PrepareMode, Runner, UpdateRequest};
use irori_extras::shortcuts::{self, ShortcutTargets};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::toast::Toast;
use irori_ui::{Route, backend, navigate};

/// Run a backend future; on failure show `failure` with the error. Resolves
/// to whether it succeeded, after `on_ok` ran.
pub(crate) fn run_reporting<T, F>(
    window: &Window,
    cx: &mut App,
    failure: impl Into<SharedString>,
    fut: F,
    on_ok: impl FnOnce(T, &mut Window, &mut App) + 'static,
) -> Task<bool>
where
    F: Future<Output = anyhow::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let failure = failure.into();
    let task = irori_ui::run(cx, fut);
    window.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|window, cx| match result {
            Ok(v) => {
                on_ok(v, window, cx);
                true
            }
            Err(e) => {
                notify_error(window, cx, failure, &e);
                false
            }
        })
        .unwrap_or(false)
    })
}

/// Show an error notification titled `title` with the error chain as message.
pub(crate) fn notify_error(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    error: &anyhow::Error,
) {
    let title = title.into();
    if irori_ui::steam_switch_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    if irori_ui::aurelia_auth_problem::resolve_with_title(title.clone(), error, window, cx) {
        return;
    }
    window.push_notification(
        Toast::error(format!("{error:#}")).title(title).build(cx),
        cx,
    );
}

pub(crate) fn notify_success(window: &mut Window, cx: &mut App, message: impl Into<SharedString>) {
    window.push_notification(Toast::success(message.into()).build(cx), cx);
}

fn title_of(id: &GameId, cx: &App) -> String {
    backend(cx)
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
}

/// Launch a game with an optional launch option (remembered as the last used).
pub fn play(
    id: &GameId,
    option: Option<LaunchOption>,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    play_with(
        id,
        LaunchParams {
            option,
            ..Default::default()
        },
        window,
        cx,
    )
}

/// Notification key shared between the install-complete toast and the
/// prepare-ready toast so completing preparation replaces the install notice
/// cleanly instead of stacking over it.
pub struct GamePrepareNotice;

/// Launch a game with one-off choices: verbose logs for this session, or
/// without the store's update check.
pub fn play_with(
    id: &GameId,
    params: LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    if crate::recomp_setup::intercept_before_launch(id, &params, window, cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let id = id.clone();
    let offer_task = {
        let id = id.clone();
        irori_ui::run(cx, async move { Ok(b.first_launch_offer(&id).await) })
    };
    window.spawn(cx, async move |cx| {
        let offer = offer_task.await.unwrap_or_default();
        if offer.should_prompt {
            let _ = cx.update(|window, cx| {
                crate::prepare_sheet::open_first_launch_prompt(id, params, offer, window, cx);
            });
            return false;
        }
        let launch = cx
            .update(|window, cx| play_with_direct(&id, params, window, cx))
            .ok();
        match launch {
            Some(task) => task.await,
            None => false,
        }
    })
}

/// Launch a game directly without running the one-time Recomp first-run check
/// (used after the player confirms the first-run or BYOD setup modal).
pub(crate) fn play_with_direct(
    id: &GameId,
    params: LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    let b = backend(cx);
    let failure = t_args("game.ops.start_failed", &[("title", &title_of(id, cx))]);
    let id = id.clone();
    let task = {
        let (id, params) = (id.clone(), params.clone());
        irori_ui::run(cx, async move { b.launch_with(&id, params).await })
    };
    window.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|window, cx| match result {
            Ok(()) => true,
            Err(e) => {
                // Guided Recomp BYOD / executable pickers and save-conflict prompts.
                if !crate::recomp_setup::resolve_launch_error(&id, params.clone(), &e, window, cx)
                    && !irori_ui::save_conflict::resolve_launch_error(&id, params, &e, window, cx)
                {
                    notify_error(window, cx, failure, &e);
                }
                false
            }
        })
        .unwrap_or(false)
    })
}

/// Prepare a game's Wine prefix and store prerequisites without starting it.
/// On clean success, shows a concise notification; on partial failure, opens
/// the per-item result sheet with Open log, Play anyway, and Retry failed.
pub fn prepare_game(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    prepare_with_bundled(id, Vec::new(), window, cx)
}

/// Prepare `id`'s prefix/store prerequisites and, when the user explicitly
/// approved PE-matched bundled redistributables, install them right afterward.
pub(crate) fn prepare_with_bundled(
    id: &GameId,
    bundled_paths: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let title = title_of(id, cx);
    let failure = t_args("game.prepare.failed_toast", &[("title", &title)]);
    let ready = t_args("game.prepare.ready", &[("title", &title)]);
    let id = id.clone();
    let task = {
        let id = id.clone();
        irori_ui::run(cx, async move {
            let mut report = b.prepare_game(&id, PrepareMode::Interactive).await?;
            if !bundled_paths.is_empty() {
                let extra = b.install_bundled_redists(&id, bundled_paths).await?;
                report.steps.extend(extra.steps);
                if report.log_file.is_none() {
                    report.log_file = extra.log_file;
                }
            }
            Ok(report)
        })
    };
    window.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|window, cx| match result {
            Ok(report) if report.has_failures() => {
                crate::prepare_sheet::open_prepare_result_sheet(id, report, window, cx);
                false
            }
            Ok(_) => {
                window.push_notification(
                    Toast::success(ready).id::<GamePrepareNotice>().build(cx),
                    cx,
                );
                true
            }
            Err(e) if irori_services::LaunchCancelled::of(&e) => false,
            Err(e) => {
                notify_error(window, cx, failure, &e);
                false
            }
        })
        .unwrap_or(false)
    })
}

/// Cancel an in-progress first-launch preparation for `id`.
pub fn cancel_prepare(id: &GameId, cx: &App) {
    backend(cx).cancel_prepare(id);
}

/// Install user-selected bundled redistributable installers (`rel_paths`
/// relative to `id`'s install directory) inside `id`'s prefix.
pub fn install_bundled_redists(
    id: &GameId,
    rel_paths: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let title = title_of(id, cx);
    let failure = t_args("game.prepare.failed_toast", &[("title", &title)]);
    let ready = t_args("game.prepare.ready", &[("title", &title)]);
    let id = id.clone();
    let task = {
        let id = id.clone();
        irori_ui::run(cx, async move {
            b.install_bundled_redists(&id, rel_paths).await
        })
    };
    window.spawn(cx, async move |cx| {
        let result = task.await;
        cx.update(|window, cx| match result {
            Ok(report) if report.has_failures() => {
                crate::prepare_sheet::open_prepare_result_sheet(id, report, window, cx);
                false
            }
            Ok(_) => {
                notify_success(window, cx, ready);
                true
            }
            Err(e) if irori_services::LaunchCancelled::of(&e) => false,
            Err(e) => {
                notify_error(window, cx, failure, &e);
                false
            }
        })
        .unwrap_or(false)
    })
}

/// Stop a running game and every process in its prefix.
pub fn stop(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    let b = backend(cx);
    let title = title_of(id, cx);
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t_args("game.ops.stop_failed", &[("title", &title)]),
        async move { b.stop(&id).await },
        |_, _, _| {},
    )
}

/// Cancel the launch of a game while it is being prepared. The launch ends
/// without an error to show.
pub fn cancel_launch(id: &GameId, cx: &mut App) {
    backend(cx).cancel_launch(id);
}

/// Queue the pending update of an installed game.
pub fn queue_update(id: &GameId, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let title = title_of(id, cx);
    backend(cx).enqueue_update(id.clone(), title, UpdateRequest::default());
}

/// Remove a game from the download queue or stop its running download.
/// `keep_files` keeps partial data so a later install resumes.
pub fn cancel_download(id: &GameId, keep_files: bool, cx: &mut App) {
    backend(cx).cancel_download(id, keep_files);
}

/// Pause the download queue (the running download stops and resumes later).
pub fn pause_downloads(cx: &mut App) {
    backend(cx).pause_downloads();
}

pub fn resume_downloads(cx: &mut App) {
    backend(cx).resume_downloads();
}

/// Verify installed files and redownload broken ones.
pub fn verify(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let title = title_of(id, cx);
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t_args("game.ops.verify_failed", &[("title", &title)]),
        async move {
            if !b.is_online() {
                anyhow::bail!(t("game.ops.verify_offline"));
            }
            b.repair(&id).await
        },
        |_, _, _| {},
    )
}

pub fn set_favourite(id: &GameId, on: bool, cx: &mut App) {
    backend(cx).userdata.set_favourite(id, on);
}

/// Rate the game from 1 to 5 stars, or clear its rating.
pub fn set_rating(id: &GameId, stars: Option<u8>, cx: &mut App) {
    backend(cx).userdata.set_rating(id, stars);
}

pub fn set_hidden(id: &GameId, on: bool, cx: &mut App) {
    backend(cx).userdata.set_hidden(id, on);
}

/// Open the per-game settings page on `section`.
pub fn open_settings(id: &GameId, section: &'static str, cx: &mut App) {
    navigate(Route::GameSettings(id.clone(), section.into()), cx);
}

/// The settings section the game page's Settings button and
/// `OpenGameSettingsAction` open, or `None` when Irori applies no settings
/// to the game. Steam starts its games with its own settings, while launch
/// options, scripts, programs started alongside, save backups, ReShade and
/// art still apply.
pub fn settings_section(id: &GameId) -> Option<&'static str> {
    if id.runner.manages_installs() {
        Some("general")
    } else if id.runner == Runner::Steam {
        Some("launch")
    } else {
        None
    }
}

/// Whether opening `path` must show it in Finder instead: macOS opens an
/// application bundle (an added Mac game's `Game.app`) by starting it.
/// Read from the name alone: revealing a file named so does no harm, and the
/// UI thread asks the disk nothing.
fn reveals_instead(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// Open a folder or file with the desktop's default application. An
/// application bundle on macOS is shown in Finder rather than started.
pub(crate) fn open_path(path: PathBuf, window: &mut Window, cx: &mut App) {
    let opened = if reveals_instead(&path) {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|mut child| {
                // `open` returns at once; reap it so no zombie stays behind.
                std::thread::spawn(move || child.wait());
            })
    } else {
        open::that_detached(&path)
    };
    if let Err(e) = opened {
        let e = anyhow::Error::from(e).context(t_args(
            "game.ops.opening_path",
            &[("path", &path.display().to_string())],
        ));
        notify_error(window, cx, t("game.ops.open_failed"), &e);
    }
}

/// Open the install folder in the file manager.
pub fn open_install_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    match backend(cx).game(id).and_then(|g| g.install_path()) {
        Some(path) => open_path(path, window, cx),
        None => notify_error(
            window,
            cx,
            t("game.ops.open_install_folder_failed"),
            &anyhow::anyhow!(t("game.ops.no_install_location")),
        ),
    }
}

/// Open the folder holding most of the game's screenshots and clips; says
/// so when none were taken yet. Finding it lists the screenshot folders,
/// so it runs off the UI thread.
pub fn open_captures_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    let (b, game) = (backend(cx), id.clone());
    let title = title_of(id, cx);
    run_reporting(
        window,
        cx,
        t("game.ops.open_failed"),
        async move {
            let finder = b.clone();
            b.spawn_blocking(move || finder.captures_folder(&game))
                .await
                .map_err(anyhow::Error::from)
        },
        move |folder, window, cx| match folder {
            Some(folder) => open_path(folder, window, cx),
            None => window.push_notification(
                Toast::info(t_args("game.ops.no_captures", &[("title", &title)])).build(cx),
                cx,
            ),
        },
    )
    .detach();
}

/// Open the Wine prefix of a game in the file manager.
/// Steam's own Proton prefix for a Steam game (`compatdata/<app id>/pfx`).
pub fn proton_prefix(id: &GameId, cx: &App) -> Option<PathBuf> {
    let game = backend(cx).game(id)?;
    irori_runtime::protontricks::prefix_of(&game.install_path()?, &id.app_name)
}

pub fn open_proton_prefix(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(prefix) = proton_prefix(id, cx) {
        open_path(prefix, window, cx);
    }
}

pub fn open_prefix_folder(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let Some(game) = b.game(id) else { return };
    let prefix = irori_runtime::prefix_path(&b.settings.app(), &b.settings.game(id), &game);
    open_path(prefix, window, cx);
}

/// Create desktop and application-menu shortcuts (`steam` adds a Steam
/// shortcut instead).
pub fn add_shortcuts(id: &GameId, steam: bool, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let Some(game) = b.game(id) else {
        return Task::ready(false);
    };
    let targets = ShortcutTargets {
        desktop: !steam,
        app_menu: !steam,
        steam,
    };
    let title = game.title.clone();
    let done = if steam {
        "game.ops.steam_shortcut_added"
    } else {
        "game.ops.shortcuts_added"
    };
    run_reporting(
        window,
        cx,
        t_args("game.ops.shortcuts_add_failed", &[("title", &title)]),
        async move { shortcuts::add(&game, &b.settings.app(), targets).await },
        move |report, window, cx| {
            let key = if report.steam_queued {
                "game.ops.steam_shortcut_queued"
            } else {
                done
            };
            notify_success(window, cx, t_args(key, &[("title", &title)]))
        },
    )
}

/// Remove every shortcut Irori created for the game.
pub fn remove_shortcuts(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let Some(game) = b.game(id) else {
        return Task::ready(false);
    };
    let title = game.title.clone();
    run_reporting(
        window,
        cx,
        t_args("game.ops.shortcuts_remove_failed", &[("title", &title)]),
        async move { shortcuts::remove(&game, &b.settings.app()).await },
        move |_, window, cx| {
            notify_success(
                window,
                cx,
                t_args("game.ops.shortcuts_removed", &[("title", &title)]),
            )
        },
    )
}

/// Remove Irori's Steam shortcut of the game; other programs' shortcuts
/// stay. While Steam runs the removal waits for it to close.
pub fn remove_from_steam(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let Some(game) = b.game(id) else {
        return Task::ready(false);
    };
    let title = game.title.clone();
    let ids = std::collections::HashSet::from([id.clone()]);
    run_reporting(
        window,
        cx,
        t_args("game.ops.steam_remove_failed", &[("title", &title)]),
        async move { shortcuts::remove_from_steam(Some(&ids), &b.settings.app()).await },
        move |report, window, cx| {
            let key = if report.queued > 0 {
                "game.ops.steam_shortcut_remove_queued"
            } else if report.removed > 0 {
                "game.ops.steam_shortcut_removed"
            } else {
                "game.ops.steam_shortcut_absent"
            };
            notify_success(window, cx, t_args(key, &[("title", &title)]))
        },
    )
}

/// Ask for a folder or file. Resolves to `None` when cancelled; errors are reported.
pub(crate) fn pick_path(
    window: &mut Window,
    cx: &mut App,
    directories: bool,
    prompt: SharedString,
) -> Task<Option<PathBuf>> {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(prompt),
    });
    window.spawn(cx, async move |cx| match rx.await {
        Ok(Ok(Some(mut paths))) => paths.pop(),
        Ok(Ok(None)) | Err(_) => None,
        Ok(Err(e)) => {
            let _ = cx.update(|window, cx| {
                notify_error(window, cx, t("game.ops.file_chooser_failed"), &e)
            });
            None
        }
    })
}

/// Pick a Windows program and run it inside the game's prefix.
pub fn run_exe_in_prefix(id: &GameId, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let id = id.clone();
    let pick = irori_ui::file_picker::pick_game_exe(&id, t("game.ops.pick_run"), cx);
    window
        .spawn(cx, async move |cx| {
            let Ok(Some(exe)) = pick.await.inspect_err(|e| {
                let _ =
                    cx.update(|w, cx| notify_error(w, cx, t("game.ops.file_chooser_failed"), e));
            }) else {
                return;
            };
            let _ = cx.update(|window, cx| {
                let (b, id) = (backend(cx), id.clone());
                let path = exe.to_string_lossy().into_owned();
                let title = t_args("game.ops.run_failed", &[("path", &path)]);
                let fut = async move { b.run_in_prefix(&id, vec![path]).await.map(|_| ()) };
                run_reporting(window, cx, title, fut, |_, _, _| {}).detach();
            });
        })
        .detach();
}

/// Open `winecfg` for the game's prefix.
pub fn winecfg(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t("game.ops.winecfg_failed"),
        async move {
            b.run_in_prefix(&id, vec!["winecfg".into()])
                .await
                .map(|_| ())
        },
        |_, _, _| {},
    )
}

/// Open the Winetricks GUI for the game's prefix.
pub fn winetricks(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t("game.ops.winetricks_failed"),
        async move { b.winetricks(&id, Vec::new()).await.map(|_| ()) },
        |_, _, _| {},
    )
}

/// Open protontricks on the Proton prefix of a Steam game (Linux).
pub fn protontricks(id: &GameId, window: &mut Window, cx: &mut App) -> Task<bool> {
    if irori_ui::models::viewer_mode(cx) {
        return Task::ready(false);
    }
    let b = backend(cx);
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t("game.ops.protontricks_failed"),
        async move { b.protontricks(&id, Vec::new()).await.map(|_| ()) },
        |_, _, _| {},
    )
}

/// Ask the client of a store that installs its own games (Steam) to install,
/// remove, verify or show `id`; the client opens its own window.
pub fn client_action(id: &GameId, action: ClientAction, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) && action != ClientAction::Show {
        return;
    }
    let b = backend(cx);
    let store = id.runner.store_name();
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t_args("game.ops.client_failed", &[("store", store)]),
        async move { b.client_action(&id, action).await },
        |_, _, _| {},
    )
    .detach();
}

/// Ask the store's Windows bottle client (such as a configured macOS Windows
/// Steam bottle) to install `id` inside the bottle regardless of native
/// platform support.
pub(crate) fn install_in_bottle(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let store = id.runner.store_name();
    let id = id.clone();
    run_reporting(
        window,
        cx,
        t_args("game.ops.client_failed", &[("store", store)]),
        async move { b.install_in_bottle(&id).await },
        |_, _, _| {},
    )
    .detach();
}

/// Install `id` as its page's Install does: the install sheet, or the
/// store's own client for games Irori doesn't install.
pub fn install(id: &GameId, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) || id.runner.is_read_only() {
        return;
    }
    if backend(cx).store_manages_installs(id.runner) {
        crate::install::open_install_sheet(id.clone(), window, cx);
    } else if id.runner.has_client() {
        client_action(id, ClientAction::Install, window, cx);
    }
}

/// Point an added game at its program's new place (a file, or a folder with
/// one program in it). Its title, art, settings and playtime stay.
pub fn locate_program(id: &GameId, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let id = id.clone();
    let platform = backend(cx)
        .game(&id)
        .and_then(|g| g.installed_platform())
        .unwrap_or_else(|| irori_core::HostPlatform::current().native());
    let pick = pick_path(window, cx, false, t("game.ops.pick_program"));
    window
        .spawn(cx, async move |cx| {
            let Some(path) = pick.await else { return };
            let _ = cx.update(|window, cx| {
                let b = backend(cx);
                let title = title_of(&id, cx);
                let id = id.clone();
                run_reporting(
                    window,
                    cx,
                    t_args("game.ops.locate_failed", &[("title", &title)]),
                    async move { b.import(&id, &path, platform).await },
                    |_, _, _| {},
                )
                .detach();
            });
        })
        .detach();
}

/// Point the install record at another folder without moving files (for
/// installs whose drive moved or that were copied elsewhere).
pub fn change_install_location(id: &GameId, window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    if id.runner == Runner::Sideload {
        return locate_program(id, window, cx);
    }
    let id = id.clone();
    let pick = pick_path(window, cx, true, t("game.ops.pick_use_folder"));
    window
        .spawn(cx, async move |cx| {
            let Some(path) = pick.await else { return };
            let _ = cx.update(|window, cx| {
                let b = backend(cx);
                let title = title_of(&id, cx);
                let id = id.clone();
                run_reporting(
                    window,
                    cx,
                    t_args("game.ops.change_location_failed", &[("title", &title)]),
                    async move { b.set_install_path(&id, &path).await },
                    |_, _, _| {},
                )
                .detach();
            });
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_bundles_are_revealed_not_started_on_macos() {
        let mac = cfg!(target_os = "macos");
        assert_eq!(reveals_instead(Path::new("/Games/Hades.app")), mac);
        assert_eq!(reveals_instead(Path::new("/Games/Old.APP")), mac);
        assert!(!reveals_instead(Path::new("/Games/Hades")));
        assert!(!reveals_instead(Path::new("/Games/app")));
    }
}
