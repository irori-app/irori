//! A managed Next server owns one session bus name. Never replace another
//! server, override the game's bus, or point a running game at a new profile.
use super::{package, path, read, supported};
use crate::frame_limit::{FrameLimit, LimitContext, Limiter, resolve_with_hud_limit};
use crate::hud::hardware_linux::{detect_linux_hud_env, refresh_mangohud_availability};
use anyhow::{Context, Result, ensure};
use irori_settings_schema::{AppSettings, GameHudMode, GameSettings, HudBackend, ResolvedHud};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fs, io::Read, time::Duration};

pub(super) const MAX_SERVER_STDERR_BYTES: usize = 8192;
const CLEAR: [&str; 5] = [
    "MANGOHUD_CONFIGFILE",
    "MANGOHUD_CONFIG",
    "MANGOHUD_PRESETSFILE",
    "MANGOHUD_DLSYM",
    "DISABLE_MANGOHUD_NEXT",
];
pub(super) const SERVER_ISOLATION_ENV: [(&str, &str); 4] = [
    ("DISABLE_MANGOHUD", "1"),
    ("DISABLE_MANGOHUD_NEXT", "1"),
    ("MANGOHUD", "0"),
    ("MANGOHUD_NEXT", "0"),
];
const SERVER_ENV_KEYS: [&str; 11] = [
    "DRI_PRIME",
    "MESA_VK_DEVICE_SELECT",
    "MESA_VK_DEVICE_SELECT_STRICT",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "__NV_PRIME_RENDER_OFFLOAD",
    "__VK_LAYER_NV_optimus",
    "__GLX_VENDOR_LIBRARY_NAME",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "MANGOHUD_LOG_LEVEL",
    "SPDLOG_LEVEL",
];
fn collect_server_env(get: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    SERVER_ENV_KEYS
        .into_iter()
        .filter_map(|k| get(k).filter(|v| !v.is_empty()).map(|v| (k.into(), v)))
        .collect()
}
pub(super) fn gpu_env_from_vars(vars: &crate::env::EnvMap) -> Vec<(String, String)> {
    collect_server_env(|k| vars.get(k).cloned())
}
pub(super) fn stderr_has_diagnostic_error(detail: &str) -> bool {
    let lo = detail.to_ascii_lowercase();
    const PATS: [&str; 6] = [
        "[error]",
        "[warning]",
        "failed",
        "no usable export",
        "no vulkan device",
        "terminate called",
    ];
    PATS.iter().any(|s| lo.contains(s))
}
pub(super) fn config_summary(config: Option<&str>) -> String {
    let Some(raw) = config else {
        return "mode=user_config".into();
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(raw) else {
        return "mode=managed parse=invalid".into();
    };
    let (o, rows) = (
        &doc["options"],
        doc["windows"][0]["table"]["rows"]
            .as_array()
            .map_or(0, Vec::len),
    );
    format!(
        "mode=managed output={} no_display={} fps_limit={} rows={rows}",
        o["output"].as_str().unwrap_or("default"),
        o["no_display"].as_bool().unwrap_or(false),
        o["fps_limit"].as_u64().unwrap_or(0)
    )
}
pub(super) fn skip_reason(gamescope: bool, deck: bool, sandboxed: bool) -> Option<&'static str> {
    match (gamescope || deck, sandboxed) {
        (true, _) => Some("Gamescope"),
        (_, true) => Some("Sandbox"),
        _ => None,
    }
}
pub(super) fn steam_hud_fps_limit(app: &AppSettings, game: &GameSettings) -> Option<u32> {
    match game.game_hud.mode {
        GameHudMode::Custom => game
            .game_hud
            .custom_mangohud
            .as_ref()
            .and_then(|p| p.fps_limit),
        GameHudMode::Disabled => None,
        _ => app.hud.mangohud.fps_limit,
    }
}
pub(super) fn drain_bounded(mut reader: impl Read, max_bytes: usize) -> String {
    let (mut buf, mut chunk) = (Vec::new(), [0u8; 1024]);
    while let Ok(n) = reader.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let take = max_bytes.saturating_sub(buf.len()).min(n);
        if take > 0 {
            buf.extend_from_slice(chunk.get(..take).unwrap_or_default());
        }
    }
    String::from_utf8_lossy(&buf).trim().to_owned()
}
fn log_stderr(label: &str, h: Option<std::thread::JoinHandle<String>>, warn: bool, verbose: bool) {
    let detail = h.and_then(|t| t.join().ok()).unwrap_or_default();
    if detail.is_empty() {
        return;
    }
    if warn || stderr_has_diagnostic_error(&detail) {
        tracing::warn!("MangoHud Next {label}: {detail}");
    } else if verbose {
        tracing::info!("MangoHud Next {label}: {detail}");
    } else {
        tracing::debug!("MangoHud Next {label}: {detail}");
    }
}
fn bus(args: &[&str]) -> Result<String> {
    let out = Command::new("/usr/bin/busctl")
        .args(["--user", "--timeout=1", "--auto-start=no", "call"])
        .args(args)
        .output()?;
    ensure!(out.status.success(), "MangoHud Next · D-Bus");
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
fn dbus(m: &str) -> Result<String> {
    const D: &str = "org.freedesktop.DBus";
    bus(&[D, "/org/freedesktop/DBus", D, m, "s", "io.mangohud.socket"])
}
fn next_bus(args: &[&str]) -> Result<String> {
    let mut full = vec![
        "io.mangohud.socket",
        "/io/mangohud/socket",
        "io.mangohud.socket1",
    ];
    full.extend_from_slice(args);
    bus(&full)
}
fn ready(pid: u32) -> bool {
    dbus("GetConnectionUnixProcessID").is_ok_and(|id| id == format!("u {pid}"))
        && next_bus(&["get_metrics"]).is_ok()
}
pub(super) fn parse_dbus_bool(raw: &str) -> Result<bool> {
    match raw.trim() {
        "b true" => Ok(true),
        "b false" => Ok(false),
        other => anyhow::bail!("MangoHud Next · unexpected D-Bus reply: {other}"),
    }
}
pub(super) fn parse_clients_count(raw: &str) -> Option<usize> {
    let body = raw
        .trim()
        .strip_prefix("s \"")?
        .strip_suffix('"')?
        .replace("\\\"", "\"");
    serde_json::from_str::<serde_json::Value>(&body).ok()?["clients"]
        .as_array()
        .map(Vec::len)
}
fn dbus_clients_count() -> Option<usize> {
    next_bus(&["get_clients"])
        .ok()
        .as_deref()
        .and_then(parse_clients_count)
}
static MANAGED: parking_lot::Mutex<Option<(u32, Arc<AtomicBool>)>> = parking_lot::Mutex::new(None);
fn stop_idle_managed() {
    let Some((pid, stop)) = MANAGED.lock().clone() else {
        return;
    };
    if !is_active()
        || dbus("GetConnectionUnixProcessID").ok().as_deref() != Some(format!("u {pid}").as_str())
        || dbus_clients_count() != Some(0)
    {
        return;
    }
    stop.store(true, Ordering::Relaxed);
    if let Err(e) = nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid as i32),
        nix::sys::signal::Signal::SIGTERM,
    ) {
        tracing::debug!("stopping idle MangoHud Next ({pid}): {e}");
    }
    for _ in 0..15 {
        if !is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
pub fn is_active() -> bool {
    dbus("NameHasOwner").is_ok_and(|r| r == "b true")
}
pub fn toggle_hud() -> Result<bool> {
    parse_dbus_bool(&next_bus(&["toggle_hud"])?)
}
pub fn set_hidden(hidden: bool) -> Result<()> {
    next_bus(&["hide_hud", "b", if hidden { "true" } else { "false" }])?;
    Ok(())
}
pub fn set_fps_limit(fps: u32) -> Result<()> {
    next_bus(&["set_option", "ss", "fps_limit", &fps.to_string()])?;
    Ok(())
}
pub(super) fn toggle_shortcut(app: &AppSettings, game: &GameSettings) -> String {
    let raw = match game.game_hud.mode {
        GameHudMode::Custom => game
            .game_hud
            .custom_mangohud
            .as_ref()
            .map_or(app.hud.mangohud.toggle_hud.as_str(), |p| {
                p.toggle_hud.as_str()
            }),
        _ => app.hud.mangohud.toggle_hud.as_str(),
    };
    match raw.trim() {
        "" => irori_settings_schema::hud::DEFAULT_TOGGLE_HUD.into(),
        s => s.into(),
    }
}
pub(super) fn activate(
    dir: &Path,
    config: Option<String>,
    gpu_env: &[(String, String)],
    stop: Option<Arc<AtomicBool>>,
    hotkey: Option<String>,
) -> Result<PathBuf> {
    let v = read(dir)?.current.context("MangoHud Next · install")?;
    let archive = fs::read(path(dir, &v)?)?;
    package::verify(&archive, &v.digest)?;
    let work = tempfile::tempdir_in(dir)?;
    let root = work.path().to_owned();
    package::stage(&archive, &fs::read(dir.join("yaml.deb"))?, &root)?;
    stop_idle_managed();
    ensure!(dbus("NameHasOwner")? == "b false", "MangoHud Next · busy");
    let summary = config_summary(config.as_deref());
    let verbose = gpu_env
        .iter()
        .any(|(k, _)| matches!(k.as_str(), "MANGOHUD_LOG_LEVEL" | "SPDLOG_LEVEL"));
    tracing::info!(
        "MangoHud Next starting ({summary}, forwarded_env={})",
        gpu_env.len()
    );
    let mut cmd = Command::new(root.join("mangohud-server"));
    if let Some(profile) = config {
        fs::create_dir(root.join("MangoHud"))?;
        fs::write(root.join("MangoHud/MangoHud.yml"), profile)?;
        cmd.env("XDG_CONFIG_HOME", &root);
    }
    cmd.envs(SERVER_ISOLATION_ENV)
        .env_remove("VK_ADD_IMPLICIT_LAYER_PATH")
        .envs(gpu_env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let mut child = cmd
        .arg("--stop-on-idle")
        .env("LD_LIBRARY_PATH", &root)
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut err = child.stderr.take().and_then(|s| {
        std::thread::Builder::new()
            .name("hud-next-log".into())
            .spawn(move || drain_bounded(s, MAX_SERVER_STDERR_BYTES))
            .ok()
    });
    for _ in 0..20 {
        if let Some(s) = child.try_wait()? {
            log_stderr(&format!("server exited ({s})"), err.take(), true, verbose);
            anyhow::bail!("MangoHud Next · server");
        }
        if ready(child.id()) {
            let err = err.take();
            let pid = child.id();
            let is_steam = stop.is_some();
            let stop_flag = stop.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            *MANAGED.lock() = Some((pid, Arc::clone(&stop_flag)));
            let key_guard = hotkey
                .as_deref()
                .and_then(super::cube::SessionHotkey::start);
            std::thread::Builder::new()
                .name("hud-next".into())
                .spawn(move || {
                    let _key = key_guard;
                    let (mut misses, mut tick) = (0u8, 0u32);
                    while !stop_flag.load(Ordering::Relaxed)
                        && (is_steam || tick < 40)
                        && misses < 3
                    {
                        std::thread::sleep(Duration::from_secs(3));
                        tick = tick.saturating_add(1);
                        if stop_flag.load(Ordering::Relaxed)
                            || !matches!(child.try_wait(), Ok(None))
                            || (!is_steam && dbus_clients_count().is_some_and(|n| n > 0))
                        {
                            break;
                        }
                        misses = if ready(pid) {
                            0
                        } else {
                            misses.saturating_add(1)
                        };
                    }
                    match child.wait() {
                        Ok(s) => log_stderr(&format!("server ({s})"), err, !s.success(), verbose),
                        Err(e) => {
                            tracing::warn!("MangoHud Next: {e}");
                            log_stderr("server wait error", err, true, verbose);
                        }
                    }
                    let mut slot = MANAGED.lock();
                    if slot.as_ref().is_some_and(|(p, _)| *p == pid) {
                        *slot = None;
                    }
                    drop(_key);
                    drop(work);
                })?;
            return Ok(root);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Err(e) = child.kill() {
        tracing::warn!("{e}");
    }
    child.wait()?;
    log_stderr("server timeout", err.take(), true, verbose);
    anyhow::bail!("MangoHud Next · timeout")
}
pub(super) fn profile(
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
            let theme = app.hud.cached_theme_colors.as_ref();
            Some(Some(super::config_with_theme(&p, cap, theme)))
        }
        ResolvedHud::MangoHudUserConfig => Some(None),
        _ => None,
    }
}
fn begin(
    cfg: Option<String>,
    gpu: &[(String, String)],
    stop: Option<Arc<AtomicBool>>,
    hotkey: Option<String>,
) -> Result<PathBuf> {
    ensure!(supported(), "MangoHud Next · Linux x86_64");
    let dir = crate::locations::tools_dir().join("mangohud-next-preview");
    activate(&dir, cfg, gpu, stop, hotkey)
}
pub(super) fn enable(vars: &mut crate::env::EnvMap, path: &Path) {
    let key = "VK_ADD_IMPLICIT_LAYER_PATH";
    let mut val = path.to_string_lossy().into_owned();
    if let Some(ex) = vars
        .get(key)
        .cloned()
        .or_else(|| std::env::var(key).ok())
        .filter(|s| !s.is_empty())
    {
        val.push(':');
        val.push_str(&ex);
    }
    vars.insert(key.into(), val);
    for k in CLEAR {
        vars.remove(k);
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
    let Some(cfg) = profile(app, game, facts.limit) else {
        return;
    };
    let gs = facts.hud_plan.use_mangoapp;
    let sb = facts.settings.sandbox.is_enabled();
    let gpu = gpu_env_from_vars(vars);
    let hotkey = Some(toggle_shortcut(app, game));
    let res = irori_core::task::spawn_blocking(move || {
        if let Some(why) = skip_reason(gs, crate::locations::is_steam_deck_game_mode(), sb) {
            anyhow::bail!("{why}");
        }
        begin(cfg, &gpu, None, hotkey)
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|v| v);
    let rm = &mut facts.hud_plan.env_remove;
    match res {
        Ok(path) => {
            enable(vars, &path);
            rm.retain(|k| k != "DISABLE_MANGOHUD");
            rm.push("DISABLE_MANGOHUD_NEXT".into());
            facts.hud_plan.sandbox_ro_binds.push(path);
            facts.parts.mangohud.clear();
        }
        Err(err) => {
            tracing::warn!("MangoHud Next: {err:#}");
            let (layer, bin) = irori_core::task::spawn_blocking(refresh_mangohud_availability)
                .await
                .unwrap_or_default();
            if layer || bin.is_some() || gs {
                crate::note(ctx, "MangoHud Next → MangoHud Classic");
            } else {
                facts.parts.mangohud.clear();
                vars.insert("DISABLE_MANGOHUD".into(), "1".into());
                vars.insert("MANGOHUD".into(), "0".into());
                rm.retain(|k| k != "DISABLE_MANGOHUD");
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
    let stop = Arc::new(AtomicBool::new(false));
    let prepare = || -> Result<Option<PathBuf>> {
        let paths = Paths::get();
        let app: AppSettings = serde_json::from_slice(&fs::read(paths.settings_file())?)?;
        let id = std::env::var("SteamAppId").or_else(|_| std::env::var("SteamGameId"))?;
        let file =
            paths.game_settings_file(&GameId::new(Runner::Steam, id.parse::<u64>()?.to_string()));
        let game = if file.try_exists()? {
            serde_json::from_slice::<GameSettingsOverrides>(&fs::read(file)?)?.apply(&app.game)
        } else {
            app.game.clone()
        };
        let cx = LimitContext {
            linux: true,
            gamescope: false,
            mangohud: true,
            mangohud_shown: true,
            wine: std::env::var_os("STEAM_COMPAT_DATA_PATH").is_some(),
        };
        let limit = resolve_with_hud_limit(&game, cx, steam_hud_fps_limit(&app, &game));
        let _env = detect_linux_hud_env();
        let gpu = collect_server_env(|k| std::env::var(k).ok());
        let hotkey = Some(toggle_shortcut(&app, &game));
        profile(&app, &game, limit)
            .map(|cfg| begin(cfg, &gpu, Some(Arc::clone(&stop)), hotkey))
            .transpose()
    };
    match prepare() {
        Ok(Some(path)) => {
            let mut env = crate::env::EnvMap::new();
            enable(&mut env, &path);
            for k in CLEAR {
                cmd.env_remove(k);
            }
            cmd.envs(env);
        }
        Ok(None) => {}
        Err(err) => {
            let classic = refresh_mangohud_availability().0;
            if !classic {
                cmd.env("DISABLE_MANGOHUD", "1").env("MANGOHUD", "0");
            }
            let msg = if classic {
                "MangoHud Next → Classic"
            } else {
                "MangoHud Next → HUD off"
            };
            eprintln!("{msg} ({err:#})");
            if let Err(e) = Command::new("/usr/bin/notify-send")
                .args(["Irori", msg])
                .status()
            {
                tracing::debug!("{e}");
            }
        }
    }
    let status = cmd.status();
    stop.store(true, Ordering::Relaxed);
    Ok(status?.code().unwrap_or(1))
}
