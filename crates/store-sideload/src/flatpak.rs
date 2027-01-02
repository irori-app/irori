//! Launch plan builder and availability checks for sideloaded Flatpak apps.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_core::cmd_spec::CommandSpec;
use irori_core::{GameWatch, LaunchEnvironment, LaunchPlan};
use irori_core_io::{
    flatpak::{
        apply_flatpak_run_env, has_app_on_host, installed_app_ids_on_host, is_app_installed_locally,
    },
    host,
};

/// Build the `LaunchPlan` for a sideloaded Flatpak app.
///
/// Injects `--cwd=...`, MangoHud mounts, `--unset-env`, and `--env` flags
/// immediately after `run` and strictly before `<app-id>`, appends `args` after
/// `<app-id>`, applies non-MangoHud wrappers, and wraps through
/// `flatpak-spawn --host` when Irori itself runs inside a Flatpak (merging into
/// an existing `flatpak-spawn --host` wrapper such as host Gamescope instead of
/// double-wrapping).
pub(crate) fn flatpak_plan(
    app_id: &str,
    args: Vec<String>,
    cwd: Option<&Path>,
    env: &LaunchEnvironment,
    watch: Option<Arc<dyn GameWatch>>,
    wrap_host_spawn: bool,
) -> LaunchPlan {
    let mut cmd = CommandSpec::new("flatpak").arg("run");
    if let Some(dir) = cwd {
        cmd = cmd.arg(format!("--cwd={}", dir.display())).cwd(dir);
    }
    cmd = cmd.arg(app_id).args(args);
    let wrappers = apply_flatpak_run_env(&mut cmd, env, true);
    let wrapped = cmd.wrapped(&wrappers);
    let command = if wrap_host_spawn {
        host::flatpak_spawn(wrapped, watch.is_none())
    } else {
        wrapped
    };
    LaunchPlan {
        command,
        track_wineserver: false,
        watch,
    }
}

/// Check which `(app_name, flatpak_id)` entries are currently missing.
///
/// Outside a Flatpak sandbox this inspects local Flatpak `app/` roots directly
/// (zero subprocesses). Inside a Flatpak sandbox it performs a single batched
/// `flatpak list --app --columns=application` call on the host.
pub(crate) async fn missing_flatpaks(entries: &[(String, String)]) -> HashSet<String> {
    if entries.is_empty() {
        return HashSet::new();
    }
    if host::is_flatpak() {
        let installed = installed_app_ids_on_host().await;
        return match installed {
            Some(ids) => entries
                .iter()
                .filter(|(_, flatpak_id)| !ids.contains(flatpak_id))
                .map(|(name, _)| name.clone())
                .collect(),
            // When host-spawn is blocked, keep entries marked installed so users
            // see the actionable host-permission guidance on launch rather than
            // a misleading "game files missing" error.
            None => HashSet::new(),
        };
    }
    let check: Vec<(String, String)> = entries.to_vec();
    let locally_missing: Vec<(String, String)> = irori_core::task::spawn_blocking(move || {
        check
            .into_iter()
            .filter(|(_, flatpak_id)| !is_app_installed_locally(flatpak_id))
            .collect()
    })
    .await
    .unwrap_or_default();
    if locally_missing.is_empty() {
        return HashSet::new();
    }
    if let Some(host_ids) = installed_app_ids_on_host().await {
        return locally_missing
            .into_iter()
            .filter(|(_, flatpak_id)| !host_ids.contains(flatpak_id))
            .map(|(name, _)| name)
            .collect();
    }
    locally_missing.into_iter().map(|(name, _)| name).collect()
}

/// Check whether a single Flatpak app ID is installed right now.
pub(crate) async fn is_flatpak_available(app_id: &str) -> Result<bool> {
    if host::is_flatpak() {
        if !host::can_spawn_host().await {
            anyhow::bail!(
                "Irori's Flatpak needs permission to reach host Flatpaks. Run `{}` and restart Irori.",
                irori_core_io::flatpak::FLATPAK_HOST_OVERRIDE_CMD
            );
        }
        let installed = installed_app_ids_on_host().await;
        return Ok(installed.is_some_and(|ids| ids.contains(app_id)));
    }
    let id = app_id.to_string();
    let local = irori_core::task::spawn_blocking(move || is_app_installed_locally(&id))
        .await
        .unwrap_or(false);
    if local {
        return Ok(true);
    }
    Ok(has_app_on_host(app_id).await.unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn flatpak_plan_places_flags_before_app_id_and_args_after() {
        let mut env = LaunchEnvironment::default();
        env.env.insert("SDL_VIDEODRIVER".into(), "wayland".into());
        env.env.insert("MANGOHUD".into(), "1".into());
        env.env_remove.push("LD_PRELOAD".into());
        env.wrappers = vec![
            vec!["/usr/bin/mangohud".into()],
            vec!["/usr/bin/gamemoderun".into()],
        ];
        let plan = flatpak_plan(
            "org.prismlauncher.PrismLauncher",
            vec!["--launch".into(), "Survival".into()],
            Some(Path::new(
                "/home/u/.var/app/org.prismlauncher.PrismLauncher",
            )),
            &env,
            None,
            false,
        );
        assert_eq!(plan.command.program, PathBuf::from("/usr/bin/gamemoderun"));
        let args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let run_idx = args.iter().position(|a| a == "run").unwrap();
        let app_idx = args
            .iter()
            .position(|a| a == "org.prismlauncher.PrismLauncher")
            .unwrap();
        let env_idx = args
            .iter()
            .position(|a| a == "--env=SDL_VIDEODRIVER=wayland")
            .unwrap();
        let unset_idx = args
            .iter()
            .position(|a| a == "--unset-env=LD_PRELOAD")
            .unwrap();
        let cwd_idx = args
            .iter()
            .position(|a| a == "--cwd=/home/u/.var/app/org.prismlauncher.PrismLauncher")
            .unwrap();
        assert!(run_idx < env_idx && env_idx < app_idx);
        assert!(run_idx < unset_idx && unset_idx < app_idx);
        assert!(run_idx < cwd_idx && cwd_idx < app_idx);
        assert_eq!(args[app_idx + 1], "--launch");
        assert_eq!(args[app_idx + 2], "Survival");
        assert!(!args.iter().any(|a| a.contains("mangohud")));
        assert!(!plan.track_wineserver);
    }

    #[test]
    fn flatpak_plan_wraps_in_flatpak_spawn_when_in_sandbox() {
        let env = LaunchEnvironment::default();
        let plan = flatpak_plan(
            "com.hypixel.Hytale",
            vec!["--fullscreen".into()],
            Some(Path::new("/home/u")),
            &env,
            None,
            true,
        );
        assert_eq!(plan.command.program, PathBuf::from("flatpak-spawn"));
        let args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "--host");
        assert_eq!(args[1], "--watch-bus");
        assert!(args.iter().any(|a| a == "--directory=/home/u"));
        let fp_idx = args.iter().position(|a| a == "flatpak").unwrap();
        assert_eq!(args[fp_idx + 1], "run");
        assert!(args.contains(&"com.hypixel.Hytale".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("--fullscreen"));
    }

    #[test]
    fn flatpak_plan_avoids_double_flatpak_spawn_with_host_gamescope() {
        let mut env = LaunchEnvironment::default();
        env.env
            .insert("MANGOHUD_CONFIGFILE".into(), "/tmp/mh/game.conf".into());
        env.env.insert("DXVK_ENABLE_NVAPI".into(), "1".into());
        env.env_remove.push("MANGOHUD".into());
        env.wrappers = vec![
            vec![
                "flatpak-spawn".into(),
                "--host".into(),
                "--watch-bus".into(),
                "--unset-env=MANGOHUD".into(),
                "--env=DXVK_ENABLE_NVAPI=1".into(),
                "--env=MANGOHUD_CONFIGFILE=/tmp/mh/game.conf".into(),
                "/usr/bin/gamescope".into(),
                "-f".into(),
                "--mangoapp".into(),
                "--".into(),
            ],
            vec!["/usr/bin/gamemoderun".into()],
        ];
        let plan = flatpak_plan(
            "com.hypixel.HytaleLauncher",
            vec!["--fullscreen".into()],
            Some(Path::new("/home/jorgec")),
            &env,
            None,
            true,
        );
        assert_eq!(plan.command.program, PathBuf::from("flatpak-spawn"));
        assert!(plan.command.cwd.is_none());
        let args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|a| a.contains("flatpak-spawn")));
        let gs_idx = args.iter().position(|a| a == "/usr/bin/gamescope").unwrap();
        let spawn_opts = &args[..gs_idx];
        assert_eq!(spawn_opts.iter().filter(|a| *a == "--host").count(), 1);
        assert_eq!(spawn_opts.iter().filter(|a| *a == "--watch-bus").count(), 1);
        assert!(spawn_opts.contains(&"--directory=/home/jorgec".to_string()));
        assert!(spawn_opts.contains(&"--unset-env=MANGOHUD".to_string()));
        assert!(spawn_opts.contains(&"--env=DXVK_ENABLE_NVAPI=1".to_string()));
        assert!(spawn_opts.contains(&"--env=MANGOHUD_CONFIGFILE=/tmp/mh/game.conf".to_string()));
        let gm_idx = args
            .iter()
            .position(|a| a == "/usr/bin/gamemoderun")
            .unwrap();
        let fp_idx = args.iter().position(|a| a == "flatpak").unwrap();
        let app_idx = args
            .iter()
            .position(|a| a == "com.hypixel.HytaleLauncher")
            .unwrap();
        assert!(gs_idx < gm_idx && gm_idx < fp_idx && fp_idx < app_idx);
        assert_eq!(args[fp_idx + 1], "run");
        let run_opts = &args[fp_idx + 2..app_idx];
        assert!(run_opts.contains(&"--filesystem=/tmp/mh:ro".to_string()));
        assert!(run_opts.contains(&"--env=DXVK_ENABLE_NVAPI=1".to_string()));
        assert!(run_opts.contains(&"--cwd=/home/jorgec".to_string()));
        assert_eq!(args.last().map(String::as_str), Some("--fullscreen"));
    }

    #[test]
    fn flatpak_plan_drops_watch_bus_for_watched_host_gamescope_launch() {
        let env = LaunchEnvironment {
            wrappers: vec![vec![
                "flatpak-spawn".into(),
                "--host".into(),
                "--watch-bus".into(),
                "--env=FOO=1".into(),
                "/usr/bin/gamescope".into(),
                "-f".into(),
                "--".into(),
            ]],
            ..Default::default()
        };
        let watch: Arc<dyn GameWatch> =
            Arc::new(crate::watch::SessionWatch::process("HytaleClient"));
        let plan = flatpak_plan(
            "com.hypixel.HytaleLauncher",
            vec![],
            Some(Path::new("/home/jorgec")),
            &env,
            Some(watch),
            true,
        );
        assert_eq!(plan.command.program, PathBuf::from("flatpak-spawn"));
        assert!(plan.command.cwd.is_none());
        let args: Vec<String> = plan
            .command
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|a| a.contains("flatpak-spawn")));
        let gs_idx = args.iter().position(|a| a == "/usr/bin/gamescope").unwrap();
        let spawn_opts = &args[..gs_idx];
        assert_eq!(spawn_opts.iter().filter(|a| *a == "--host").count(), 1);
        assert!(!spawn_opts.contains(&"--watch-bus".to_string()));
        assert!(spawn_opts.contains(&"--directory=/home/jorgec".to_string()));
        assert!(spawn_opts.contains(&"--env=FOO=1".to_string()));
    }
}
