//! Native Linux freedesktop `.desktop` app normalization, presence tracking,
//! safe watcher root selection, and launch planning for [`crate::SideloadStore`].

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::{CommandSpec, program_command};
use irori_core::paths::expand_home;
use irori_core::{GameInfo, GameWatch, HostPlatform, LaunchPlan};
use irori_core_io::desktop_apps::{
    effective_program, is_valid_desktop_id, probe_host_programs, xdg_application_dirs,
};
use irori_core_io::{host, terminal};
use irori_settings_schema::LaunchRequest;

use crate::app::{AppExtras, SideloadApp, SideloadPlatform};
use crate::launch;

/// Compact presence descriptor for a desktop-entry sideload app.
#[derive(Debug, Clone)]
pub(crate) struct DesktopPresenceEntry {
    pub app_name: String,
    pub try_exec: Option<String>,
    pub program: Option<String>,
}

/// Directories we must NEVER attach a filesystem watcher to (huge system bin
/// directories or immutable Nix store trees).
const UNWATCHED_BIN_PREFIXES: &[&str] = &[
    "/usr/bin",
    "/usr/sbin",
    "/bin",
    "/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/nix/store",
];

#[cfg(test)]
fn sideload_app_from_desktop(
    app: &irori_core_io::desktop_apps::InstalledDesktopApp,
) -> SideloadApp {
    let exe_path = Path::new(&app.exec_program);
    let (executable, command, launcher_args) = if exe_path.is_absolute() && app.exec_args.is_empty()
    {
        (Some(exe_path.to_path_buf()), None, String::new())
    } else {
        let exe = exe_path.is_absolute().then(|| exe_path.to_path_buf());
        (exe, Some(app.command_string()), String::new())
    };
    SideloadApp {
        title: app.name.clone(),
        executable,
        platform: SideloadPlatform::Linux,
        icon_art: app.icon_ref.clone(),
        install_folder: app.working_dir.clone(),
        launcher_args,
        description: app.comment.clone(),
        command,
        desktop_entry_id: Some(app.desktop_id.clone()),
        terminal: app.terminal,
        try_exec: app.try_exec.clone(),
        ..Default::default()
    }
}

/// Validate and normalize a [`SideloadApp`] carrying `desktop_entry_id`.
pub(crate) fn normalize_desktop_entry(
    mut app: SideloadApp,
    desktop_id: &str,
) -> Result<SideloadApp> {
    if app.platform != SideloadPlatform::Linux
        || app.launch_link.is_some()
        || app.flatpak_id.is_some()
        || app.ms_store_aumid.is_some()
    {
        bail!("Desktop entry apps are supported on Linux only");
    }
    if !is_valid_desktop_id(desktop_id) {
        bail!("\"{desktop_id}\" is not a valid desktop entry ID");
    }
    if let Some(cmd) = &app.command {
        crate::app::check_command(cmd)?;
    } else if let Some(exe) = &app.executable {
        let expanded = expand_home(&exe.to_string_lossy());
        if exe.to_string_lossy().contains('/') && !expanded.is_absolute() {
            bail!("The executable must be a full path or a command on PATH");
        }
        app.executable = Some(expanded);
    } else {
        bail!("Desktop entry app must specify a command or executable");
    }
    app.install_folder = match app.install_folder {
        Some(p) if !p.as_os_str().is_empty() => {
            let expanded = expand_home(&p.to_string_lossy());
            if !expanded.is_absolute() {
                bail!(
                    "The working folder must be a full path, got {}",
                    p.display()
                );
            }
            Some(expanded)
        }
        _ => None,
    };
    app.browser_url = None;
    app.custom_user_agent = None;
    app.launch_fullscreen = false;
    Ok(app)
}

/// Clear desktop-entry-specific fields when unlinking or syncing an app.
pub(crate) fn clear_desktop_entry(app: &mut SideloadApp) {
    app.desktop_entry_id = None;
    app.terminal = false;
    app.try_exec = None;
}

/// Extract the effective program token used for presence checking from a
/// desktop-entry [`SideloadApp`].
pub(crate) fn presence_program_of(
    command: Option<&str>,
    executable: Option<&str>,
) -> Option<String> {
    if let Some(cmd) = command {
        let words = irori_core::cmd_spec::split_args(cmd);
        let prog = words.first()?.as_str();
        let rest = words.get(1..).unwrap_or(&[]);
        let (eff, _) = effective_program(prog, rest);
        return (!eff.is_empty()).then(|| eff.to_string());
    }
    executable
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Collect [`DesktopPresenceEntry`] items from in-memory `State`.
pub(crate) fn collect_entries(
    games: &[Arc<GameInfo>],
    extras: &HashMap<usize, Box<AppExtras>>,
) -> Vec<DesktopPresenceEntry> {
    games
        .iter()
        .enumerate()
        .filter_map(|(idx, g)| {
            g.desktop_entry_id.as_ref()?;
            let ex = extras.get(&idx).map(Box::as_ref);
            let cmd = ex.and_then(|e| e.command.as_deref());
            let exe = g.install.as_ref().map(|i| i.executable.as_str());
            Some(DesktopPresenceEntry {
                app_name: g.app_name.clone(),
                try_exec: ex.and_then(|e| e.try_exec.clone()),
                program: presence_program_of(cmd, exe),
            })
        })
        .collect()
}

fn local_program_exists(name: &str) -> bool {
    if name.contains('/') {
        expand_home(name).try_exists().unwrap_or(false)
    } else {
        which::which(name).is_ok()
    }
}

/// Return the set of `app_name`s for desktop-entry apps whose `TryExec` or
/// effective `Exec` program is currently missing.
///
/// Outside Flatpak, checks locally inside `spawn_blocking` (`which`/
/// `try_exists`). Inside Flatpak, uses a single batched `flatpak-spawn --host`
/// probe; when host spawn is blocked, keeps entries marked installed so launch
/// surfaces the actionable Flatpak override guidance.
pub(crate) async fn missing_desktop_apps(entries: &[DesktopPresenceEntry]) -> HashSet<String> {
    if entries.is_empty() {
        return HashSet::new();
    }
    if host::is_flatpak() {
        let mut queries = Vec::new();
        for e in entries {
            if let Some(te) = &e.try_exec {
                queries.push(te.clone());
            }
            if let Some(p) = &e.program {
                queries.push(p.clone());
            }
        }
        let Some(present) = probe_host_programs(&queries).await else {
            return HashSet::new();
        };
        return entries
            .iter()
            .filter(|e| {
                let try_ok = e
                    .try_exec
                    .as_deref()
                    .is_none_or(|t| present.contains_key(t));
                let prog_ok = e
                    .program
                    .as_deref()
                    .is_some_and(|p| present.contains_key(p));
                !(try_ok && prog_ok)
            })
            .map(|e| e.app_name.clone())
            .collect();
    }
    let check = entries.to_vec();
    irori_core::task::spawn_blocking(move || {
        let mut cache: HashMap<String, bool> = HashMap::new();
        let mut check_one = |name: &str| -> bool {
            if let Some(&ok) = cache.get(name) {
                return ok;
            }
            let ok = local_program_exists(name);
            cache.insert(name.to_string(), ok);
            ok
        };
        check
            .into_iter()
            .filter(|e| {
                let try_ok = e.try_exec.as_deref().is_none_or(&mut check_one);
                let prog_ok = e.program.as_deref().is_some_and(&mut check_one);
                !(try_ok && prog_ok)
            })
            .map(|e| e.app_name)
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Check whether a single desktop-entry app is available right now.
pub(crate) async fn is_desktop_app_available(app: &SideloadApp) -> bool {
    if host::is_flatpak() && !host::can_spawn_host().await {
        return true;
    }
    let entry = DesktopPresenceEntry {
        app_name: String::new(),
        try_exec: app.try_exec.clone(),
        program: presence_program_of(
            app.command.as_deref(),
            app.executable
                .as_deref()
                .map(|p| p.to_string_lossy())
                .as_deref(),
        ),
    };
    missing_desktop_apps(&[entry]).await.is_empty()
}

/// Whether `dir` is safe to register with `notify` for desktop-entry apps.
/// Rejects system binary directories (`/usr/bin`, `/bin`, `/nix/store`, ...).
pub(crate) fn is_watchable_exe_parent(dir: &Path) -> bool {
    if !dir.is_absolute() || dir == Path::new("/") {
        return false;
    }
    !UNWATCHED_BIN_PREFIXES
        .iter()
        .any(|prefix| dir.starts_with(prefix))
}

/// Watch roots for desktop-entry apps: ONLY XDG `applications/` directories
/// plus absolute executable parent directories outside `/usr/bin`, `/bin`, and
/// `/nix/store`.
pub(crate) fn watch_roots(games: &[Arc<GameInfo>]) -> BTreeSet<PathBuf> {
    let mut roots = BTreeSet::new();
    let has_desktop = games.iter().any(|g| g.desktop_entry_id.is_some());
    if !has_desktop || host::is_flatpak() {
        return roots;
    }
    for dir in xdg_application_dirs() {
        if dir.is_dir() {
            roots.insert(dir);
        }
    }
    for g in games {
        if g.desktop_entry_id.is_none() {
            continue;
        }
        if let Some(exe) = g
            .install
            .as_ref()
            .map(|i| i.executable.trim())
            .filter(|s| !s.is_empty())
        {
            let path = Path::new(exe);
            if path.is_absolute()
                && let Some(parent) = path.parent()
                && is_watchable_exe_parent(parent)
            {
                roots.insert(parent.to_path_buf());
            }
        }
    }
    roots
}

/// Resolve the working directory for launching a desktop-entry app:
/// 1. Per-game `iroriWorkingDir` setting (`request.settings.working_dir`)
/// 2. Stored `app.install_folder` (from `.desktop` `Path=`)
/// 3. User's home directory
pub(crate) fn resolve_working_dir(
    override_dir: &str,
    install_folder: Option<&Path>,
) -> (Option<PathBuf>, bool) {
    let trimmed = override_dir.trim();
    if !trimmed.is_empty() {
        return (Some(expand_home(trimmed)), true);
    }
    if let Some(dir) = install_folder.filter(|p| !p.as_os_str().is_empty()) {
        return (Some(dir.to_path_buf()), false);
    }
    (dirs::home_dir(), false)
}

/// Build the [`LaunchPlan`] for a native Linux desktop-entry sideload app.
pub(crate) async fn launch_desktop_app(
    app: &SideloadApp,
    request: &LaunchRequest,
    watch: Option<Arc<dyn GameWatch>>,
) -> Result<LaunchPlan> {
    anyhow::ensure!(
        HostPlatform::current() == HostPlatform::Linux,
        "Desktop entry apps are supported on Linux only"
    );
    let in_flatpak = host::is_flatpak();
    if in_flatpak && !host::can_spawn_host().await {
        bail!(
            "Irori's Flatpak needs permission to launch host applications. Run `{}` and restart Irori.",
            irori_core_io::flatpak::FLATPAK_HOST_OVERRIDE_CMD
        );
    }

    let (mut program, mut all_args) = if !request.settings.target_exe.trim().is_empty() {
        let exe = launch::resolve_executable(app, &request.settings.target_exe)
            .context("This app has no executable; edit it and choose one")?;
        if !in_flatpak {
            crate::ensure_file(&exe).await?;
            crate::ensure_executable(&exe).await;
        }
        (exe, launch::launch_args(app, request))
    } else if let Some((prog, mut cmd_args)) = app.command_line() {
        cmd_args.extend(launch::launch_args(app, request));
        (prog, cmd_args)
    } else {
        let exe = app
            .executable
            .clone()
            .context("This app has no executable; edit it and choose one")?;
        if !in_flatpak && exe.is_absolute() {
            crate::ensure_file(&exe).await?;
            crate::ensure_executable(&exe).await;
        }
        (exe, launch::launch_args(app, request))
    };

    let (cwd, explicit_override) =
        resolve_working_dir(&request.settings.working_dir, app.install_folder.as_deref());
    let cwd = if in_flatpak {
        // Never check host paths locally inside Flatpak; `host::flatpak_spawn`
        // forwards `CommandSpec::cwd` as `--directory=<dir>`.
        cwd
    } else {
        match cwd {
            Some(dir) => {
                if tokio::fs::try_exists(&dir).await.unwrap_or(false) {
                    Some(dir)
                } else if explicit_override {
                    bail!("{} was not found", dir.display());
                } else {
                    dirs::home_dir()
                }
            }
            None => dirs::home_dir(),
        }
    };

    if app.terminal {
        let term: terminal::TerminalSpec = terminal::detect_host_terminal().await.context(
            "No terminal emulator was found on this system (set $TERMINAL or install a terminal)",
        )?;
        let (wrapped_prog, wrapped_args) =
            terminal::wrap_exec_in_terminal(&term, &program, &all_args);
        program = wrapped_prog;
        all_args = wrapped_args;
    }

    let mut cmd = if program.is_absolute() {
        program_command(&program)
    } else {
        CommandSpec::new(&program)
    }
    .args(all_args)
    .envs(request.environment.env.clone());
    cmd.env_remove = request.environment.env_remove.clone();
    if let Some(dir) = cwd {
        cmd = cmd.cwd(dir);
    }
    let wrapped = cmd.wrapped(&request.environment.wrappers);
    let command = if in_flatpak {
        host::flatpak_spawn(wrapped, watch.is_none())
    } else {
        wrapped
    };
    Ok(LaunchPlan {
        command,
        track_wineserver: false,
        watch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{LaunchEnvironment, Store as _};
    use irori_core_io::desktop_apps::InstalledDesktopApp;
    use irori_settings_schema::GameSettings;

    fn sample_desktop() -> InstalledDesktopApp {
        InstalledDesktopApp {
            desktop_id: "org.supertuxkart.SuperTuxKart.desktop".into(),
            name: "SuperTuxKart".into(),
            comment: Some("3D kart racing".into()),
            exec_program: "supertuxkart".into(),
            exec_args: vec!["--fullscreen".into()],
            try_exec: Some("supertuxkart".into()),
            working_dir: Some(PathBuf::from("/var/games/stk")),
            terminal: false,
            icon_ref: Some("xdg-icon:supertuxkart".into()),
            icon_path: None,
            categories: vec!["Game".into()],
            is_game: true,
            is_emulator: false,
        }
    }

    #[test]
    fn converts_desktop_app_and_validates() {
        let app = sideload_app_from_desktop(&sample_desktop());
        assert_eq!(
            app.desktop_entry_id.as_deref(),
            Some("org.supertuxkart.SuperTuxKart.desktop")
        );
        assert_eq!(app.icon_art.as_deref(), Some("xdg-icon:supertuxkart"));
        assert_eq!(app.command.as_deref(), Some("supertuxkart --fullscreen"));
        assert!(app.normalized().is_ok());
    }

    #[test]
    fn watchable_exe_parent_rejects_system_bins_and_nix_store() {
        assert!(!is_watchable_exe_parent(Path::new("/usr/bin")));
        assert!(!is_watchable_exe_parent(Path::new("/bin")));
        assert!(!is_watchable_exe_parent(Path::new(
            "/nix/store/abc-game/bin"
        )));
        assert!(!is_watchable_exe_parent(Path::new("/")));
        assert!(is_watchable_exe_parent(Path::new("/opt/my-game")));
        assert!(is_watchable_exe_parent(Path::new("/home/u/Games/celeste")));
    }

    #[test]
    fn resolve_working_dir_prefers_override_then_install_folder_then_home() {
        let (dir, is_ov) = resolve_working_dir(" /tmp/custom ", Some(Path::new("/opt/game")));
        assert_eq!(dir, Some(PathBuf::from("/tmp/custom")));
        assert!(is_ov);

        let (dir, is_ov) = resolve_working_dir("", Some(Path::new("/opt/game")));
        assert_eq!(dir, Some(PathBuf::from("/opt/game")));
        assert!(!is_ov);

        let (dir, is_ov) = resolve_working_dir("", None);
        assert_eq!(dir, dirs::home_dir());
        assert!(!is_ov);
    }

    #[tokio::test]
    async fn launch_desktop_app_honors_working_dir_override_and_args() {
        if HostPlatform::current() != HostPlatform::Linux {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut app = sideload_app_from_desktop(&sample_desktop());
        app.install_folder = None;
        let req = LaunchRequest {
            settings: GameSettings {
                working_dir: tmp.path().display().to_string(),
                launcher_args: "--no-sound".into(),
                ..Default::default()
            },
            environment: LaunchEnvironment::default(),
            option: None,
            extra_args: vec![],
            offline: false,
            skip_version_check: false,
            log_file: tmp.path().join("log"),
        };
        let plan = launch_desktop_app(&app, &req, None).await.expect("plan");
        assert_eq!(plan.command.program, PathBuf::from("supertuxkart"));
        assert_eq!(
            plan.command.args,
            vec![
                std::ffi::OsString::from("--fullscreen"),
                std::ffi::OsString::from("--no-sound")
            ]
        );
        assert_eq!(plan.command.cwd.as_deref(), Some(tmp.path()));
    }

    #[tokio::test]
    async fn store_deduplicates_desktop_apps_and_never_deletes_files_on_remove_or_unlink() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("game-data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let marker = data_dir.join("save.dat");
        std::fs::write(&marker, b"keep-me").unwrap();

        let bus = irori_core::EventBus::new();
        let settings: crate::SettingsFn =
            Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default()));
        let store = crate::SideloadStore::with_config_dir(bus, settings, dir.path().join("config"));

        let mut app = sideload_app_from_desktop(&sample_desktop());
        app.install_folder = Some(data_dir.clone());
        let first = store.add_app(app.clone()).await.expect("first add");
        let info = store.game(&first.app_name).expect("stored game");
        assert!(info.desktop_entry_id.is_some());

        // Adding the same Desktop File ID a second time deduplicates idempotently.
        let dup = store.add_app(app.clone()).await.expect("idempotent dedup");
        assert_eq!(dup, first);
        assert_eq!(store.games().len(), 1);

        // Removing with delete_files = true NEVER touches install_folder.
        store
            .remove_app(&first.app_name, true)
            .await
            .expect("remove");
        assert!(
            marker.exists(),
            "remove_app must never delete desktop app files"
        );

        // Re-adding succeeds once removed; unlinking with delete_files = true
        // also leaves files intact.
        let second = store.add_app(app).await.expect("re-add");
        store
            .unlink_app(&second.app_name, true)
            .await
            .expect("unlink");
        assert!(
            marker.exists(),
            "unlink_app must never delete desktop app files"
        );
    }

    #[tokio::test]
    async fn missing_desktop_apps_detects_present_and_absent_try_exec_and_binary() {
        if host::is_flatpak() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("game-bin");
        let missing_bin = dir.path().join("removed-bin");
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();

        let entries = vec![
            DesktopPresenceEntry {
                app_name: "present".into(),
                try_exec: Some(bin.display().to_string()),
                program: Some(bin.display().to_string()),
            },
            DesktopPresenceEntry {
                app_name: "missing_try_exec".into(),
                try_exec: Some(missing_bin.display().to_string()),
                program: Some(bin.display().to_string()),
            },
            DesktopPresenceEntry {
                app_name: "missing_program".into(),
                try_exec: None,
                program: Some(missing_bin.display().to_string()),
            },
        ];
        let missing = missing_desktop_apps(&entries).await;
        assert!(!missing.contains("present"));
        assert!(missing.contains("missing_try_exec"));
        assert!(missing.contains("missing_program"));
    }
}
