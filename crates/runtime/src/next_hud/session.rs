//! A managed Next server owns one session bus name. Never replace another
//! server, override the game's bus, or point a running game at a new profile.
use super::{package, path, read, supported};
use crate::frame_limit::{FrameLimit, Limiter};
use anyhow::{Context, Result, ensure};
use irori_settings_schema::{AppSettings, GameSettings, HudBackend, ResolvedHud};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

fn bus(args: &[&str]) -> Result<String> {
    let result = Command::new("/usr/bin/busctl")
        .args(["--user", "--timeout=1", "--auto-start=no", "call"])
        .args(args)
        .output()?;
    ensure!(result.status.success(), "MangoHud Next · D-Bus");
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn owner() -> Result<bool> {
    let result = bus(&[
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        "s",
        "io.mangohud.socket",
    ])?;
    Ok(result != "b false")
}

fn ready(pid: u32) -> bool {
    bus(&[
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        "s",
        "io.mangohud.socket",
    ])
    .is_ok_and(|id| id == format!("u {pid}"))
        && bus(&[
            "io.mangohud.socket",
            "/io/mangohud/socket",
            "io.mangohud.socket1",
            "get_metrics",
        ])
        .is_ok()
}

fn activate(dir: &Path, config: Option<String>) -> Result<PathBuf> {
    let v = read(dir)?.current.context("MangoHud Next · install")?;
    let archive = fs::read(path(dir, &v)?)?;
    package::verify(&archive, &v.digest)?;
    let work = tempfile::tempdir_in(dir)?;
    let root = work.path().to_owned();
    package::stage(&archive, &fs::read(dir.join("yaml.deb"))?, &root)?;
    ensure!(!owner()?, "MangoHud Next · busy");
    let mut cmd = Command::new(root.join("mangohud-server"));
    if let Some(profile) = config {
        fs::create_dir(root.join("MangoHud"))?;
        fs::write(root.join("MangoHud/MangoHud.yml"), profile)?;
        cmd.env("XDG_CONFIG_HOME", &root);
    }
    let mut child = cmd
        .arg("--stop-on-idle")
        .env("LD_LIBRARY_PATH", &root)
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _attempt in 0..20 {
        ensure!(child.try_wait()?.is_none(), "MangoHud Next · server");
        if ready(child.id()) {
            // --stop-on-idle exits after five seconds. Allow slow Proton startups
            // to connect, then let the server exit when the last client leaves.
            std::thread::Builder::new()
                .name("hud-next".into())
                .spawn(move || {
                    for _ in 0..20 {
                        std::thread::sleep(Duration::from_secs(3));
                        if !matches!(child.try_wait(), Ok(None)) || !ready(child.id()) {
                            break;
                        }
                    }
                    if let Err(e) = child.wait() {
                        tracing::warn!("MangoHud Next: {e}");
                    }
                    drop(work);
                })?;
            return Ok(root);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Err(err) = child.kill() {
        tracing::warn!("{err}");
    }
    child.wait()?;
    anyhow::bail!("MangoHud Next · timeout")
}

fn profile(
    app: &AppSettings,
    game: &GameSettings,
    limit: Option<FrameLimit>,
) -> Option<Option<String>> {
    if !game.game_hud.use_next.unwrap_or(app.hud.use_next) {
        return None;
    }
    match irori_settings_schema::hud::resolve_effective_hud(
        &app.hud,
        &game.game_hud,
        game.show_mangohud,
        game.show_fps,
        HudBackend::MangoHud,
    ) {
        ResolvedHud::MangoHudProfile(mut p) => {
            p.no_display |= game.mangohud_hidden;
            let cap = limit
                .filter(|l| l.limiter == Limiter::MangoHud)
                .map(|l| l.fps);
            Some(Some(super::config_with_theme(
                &p,
                cap,
                app.hud.cached_theme_colors.as_ref(),
            )))
        }
        ResolvedHud::MangoHudUserConfig => Some(None),
        _ => None,
    }
}

fn begin(config: Option<String>) -> Result<PathBuf> {
    ensure!(supported(), "MangoHud Next · Linux x86_64");
    activate(
        &crate::locations::tools_dir().join("mangohud-next-preview"),
        config,
    )
}

fn enable(vars: &mut crate::env::EnvMap, path: &Path) {
    let key = "VK_ADD_IMPLICIT_LAYER_PATH";
    let mut value = path.to_string_lossy().into_owned();
    if let Some(extra) = vars
        .get(key)
        .cloned()
        .or_else(|| std::env::var(key).ok())
        .filter(|s| !s.is_empty())
    {
        value.push(':');
        value.push_str(&extra);
    }
    vars.insert(key.into(), value);
    for key in [
        "MANGOHUD_CONFIGFILE",
        "MANGOHUD_CONFIG",
        "MANGOHUD_PRESETSFILE",
        "MANGOHUD_DLSYM",
        "DISABLE_MANGOHUD_NEXT",
    ] {
        vars.remove(key);
    }
    vars.insert("MANGOHUD".into(), "0".into());
    vars.insert("DISABLE_MANGOHUD".into(), "1".into());
    vars.insert("MANGOHUD_NEXT".into(), "1".into());
}

pub(crate) async fn apply(
    app: &AppSettings,
    game: &GameSettings,
    facts: &mut crate::LaunchFacts,
    vars: &mut crate::env::EnvMap,
    ctx: &irori_settings_schema::OpContext,
) {
    let Some(config) = profile(app, game, facts.limit) else {
        return;
    };
    let classic = || crate::hud::hardware_linux::refresh_mangohud_availability();
    let gamescope = facts.hud_plan.use_mangoapp;
    let result = irori_core::task::spawn_blocking(move || {
        if gamescope || crate::locations::is_steam_deck_game_mode() {
            anyhow::bail!("Gamescope");
        }
        begin(config)
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|v| v);
    match result {
        Ok(path) => {
            enable(vars, &path);
            facts
                .hud_plan
                .env_remove
                .retain(|k| k != "DISABLE_MANGOHUD");
            facts
                .hud_plan
                .env_remove
                .push("DISABLE_MANGOHUD_NEXT".into());
            facts.hud_plan.sandbox_ro_binds.push(path);
            facts.parts.mangohud.clear();
        }
        Err(err) => {
            tracing::warn!("MangoHud Next: {err:#}");
            let (layer, bin) = irori_core::task::spawn_blocking(classic)
                .await
                .unwrap_or_default();
            if layer || bin.is_some() || gamescope {
                crate::note(ctx, "MangoHud Next → MangoHud Classic");
            } else {
                facts.parts.mangohud.clear();
                vars.insert("DISABLE_MANGOHUD".into(), "1".into());
                vars.insert("MANGOHUD".into(), "0".into());
                facts
                    .hud_plan
                    .env_remove
                    .retain(|k| k != "DISABLE_MANGOHUD");
                crate::note(
                    ctx,
                    "MangoHud Next → HUD off · Settings → Performance & FPS",
                );
            }
        }
    }
}

/// Steam starts this helper through its Launch Options. Keep the arguments
/// as OS strings, never reparse the game's command with a shell.
pub fn steam_command(args: &[std::ffi::OsString]) -> Result<i32> {
    use irori_core::{GameId, Paths, Runner};
    use irori_settings_schema::GameSettingsOverrides;
    let (program, tail) = args.split_first().context("Steam %command%")?;
    let mut cmd = Command::new(program);
    cmd.args(tail);
    let prepare = || -> Result<Option<PathBuf>> {
        let paths = Paths::get();
        let app: AppSettings = serde_json::from_slice(&fs::read(paths.settings_file())?)?;
        let id = std::env::var("SteamAppId").or_else(|_| std::env::var("SteamGameId"))?;
        let game_id = GameId::new(Runner::Steam, id.parse::<u64>()?.to_string());
        let file = paths.game_settings_file(&game_id);
        let game = if file.try_exists()? {
            serde_json::from_slice::<GameSettingsOverrides>(&fs::read(file)?)?.apply(&app.game)
        } else {
            app.game.clone()
        };
        let limit = crate::frame_limit::resolve_with_hud_limit(
            &game,
            crate::frame_limit::LimitContext {
                linux: true,
                gamescope: false,
                mangohud: true,
                mangohud_shown: true,
                wine: std::env::var_os("STEAM_COMPAT_DATA_PATH").is_some(),
            },
            game.game_hud
                .custom_mangohud
                .as_ref()
                .unwrap_or(&app.hud.mangohud)
                .fps_limit,
        );
        profile(&app, &game, limit).map(begin).transpose()
    };
    match prepare() {
        Ok(Some(path)) => {
            let mut env = crate::env::EnvMap::new();
            enable(&mut env, &path);
            cmd.envs(env)
                .env_remove("DISABLE_MANGOHUD_NEXT")
                .env_remove("MANGOHUD_CONFIGFILE")
                .env_remove("MANGOHUD_CONFIG")
                .env_remove("MANGOHUD_PRESETSFILE");
        }
        Ok(None) => {}
        Err(err) => {
            let classic = crate::hud::hardware_linux::refresh_mangohud_availability().0;
            if !classic {
                cmd.env("DISABLE_MANGOHUD", "1").env("MANGOHUD", "0");
            }
            let message = if classic {
                "MangoHud Next → Classic"
            } else {
                "MangoHud Next → HUD off"
            };
            eprintln!("{message} ({err:#})");
            if let Err(e) = Command::new("/usr/bin/notify-send")
                .args(["Irori", message])
                .status()
            {
                tracing::debug!("{e}");
            }
        }
    }
    Ok(cmd.status()?.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires release archive, private D-Bus, Vulkan and X11"]
    fn next_vulkan_session() -> Result<()> {
        let source = PathBuf::from(std::env::var_os("IRORI_NEXT_FIXTURES").context("fixtures")?);
        let temp = tempfile::tempdir()?;
        let version = super::super::Version {
            tag: "v0.8.5-rc2".into(),
            digest: "84824b820fcc7d286abb1423e56a13724dd2edf07b874c1845d13ba30c1bd3b5".into(),
        };
        fs::copy(source.join("rc2.tar.gz"), path(temp.path(), &version)?)?;
        fs::copy(source.join("yaml.deb"), temp.path().join("yaml.deb"))?;
        super::super::save(
            temp.path(),
            &super::super::State {
                current: Some(version),
                ..Default::default()
            },
        )?;
        let layer = activate(
            temp.path(),
            Some(super::super::preview_config(&Default::default(), Some(60))),
        )?;
        let mut env = crate::env::EnvMap::new();
        enable(&mut env, &layer);
        let mut cube = Command::new("/usr/bin/vkcube")
            .envs(env)
            .env_remove("DISABLE_MANGOHUD_NEXT")
            .args(["--width", "400", "--height", "300", "--c", "120"])
            .spawn()?;
        std::thread::sleep(Duration::from_millis(600));
        let maps = fs::read_to_string(format!("/proc/{}/maps", cube.id()));
        ensure!(cube.wait()?.success(), "vkcube");
        ensure!(maps?.contains("layer-x86_64.so"), "Next layer not loaded");
        Ok(())
    }

    #[test]
    fn next_preserves_layers_and_desktop_bus() {
        let mut vars = crate::env::EnvMap::from([
            ("VK_ADD_IMPLICIT_LAYER_PATH".into(), "/other".into()),
            ("DBUS_SESSION_BUS_ADDRESS".into(), "original".into()),
            ("MANGOHUD".into(), "1".into()),
        ]);
        enable(&mut vars, Path::new("/managed"));
        assert_eq!(vars["VK_ADD_IMPLICIT_LAYER_PATH"], "/managed:/other");
        assert_eq!(vars["DBUS_SESSION_BUS_ADDRESS"], "original");
        assert_eq!(vars["MANGOHUD"], "0");
        assert_eq!(vars["MANGOHUD_NEXT"], "1");
    }
}
