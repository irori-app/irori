//! Environment variable assembly for launches and Wine commands.
//!
//! Each builder is a pure function of the settings and a snapshot of the host
//! environment, so the exact output (and precedence between layers) is unit
//! tested. Layers, lowest to highest precedence, for a store launch:
//!
//! 1. [`wrapper_env`]: game identity for wrappers and umu (`GAMEID=umu-0`)
//! 2. [`generic_env`]: PRIME offload, `STEAM_COMPAT_INSTALL_PATH`, user
//!    variables, `LD_PRELOAD` reset (MangoHud's options: [`crate::mangohud`])
//! 3. [`crate::graphics::graphics_env`]: the chosen graphics card, Smooth
//!    Motion and lsfg-vk, except what the user's variables set
//! 4. known-fixes variables
//! 5. [`wine_env`]: Wine/Proton variables (Windows games only)
//! 6. `GAMEID=<umu id>` when umu runs the game and it has one
//!    ([`crate::umu::resolve`])

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{GameId, Runner, WineKind};
use irori_settings_schema::{GameSettings, WineInstallation};
use once_cell::sync::Lazy;
use regex::Regex;

/// Ordered environment (sorted keys make logs stable).
pub type EnvMap = BTreeMap<String, String>;

/// Snapshot of the host process environment that env assembly consults
/// (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `SteamAppId`, …). Cheap to clone (`Arc`).
#[derive(Debug, Clone, Default)]
pub struct HostEnv(Arc<HashMap<String, String>>);

impl HostEnv {
    /// The current process environment.
    pub fn current() -> Self {
        Self(Arc::new(std::env::vars().collect()))
    }

    /// A synthetic environment (tests).
    pub fn from_pairs<I, K, V>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self(Arc::new(
            pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        ))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
}

/// `config` (a comma-separated `VKD3D_CONFIG`) with `flag` added once.
fn with_vkd3d_flag(config: &str, flag: &str) -> String {
    let mut flags: Vec<&str> = config
        .split(',')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    if !flags.contains(&flag) {
        flags.push(flag);
    }
    flags.join(",")
}

/// Merge `dxgi.maxFrameRate` and `d3d9.maxFrameRate` into an existing
/// `DXVK_CONFIG` string without overriding explicit user caps. Returns
/// `(merged, has_existing_cap)` where `merged` is `None` when `existing`
/// already sets the cap.
fn with_dxvk_fps_limit(existing: &str, cap: i32) -> (Option<String>, bool) {
    let existing = strip_quotes(existing);
    let mut entries: Vec<std::borrow::Cow<'_, str>> = existing
        .split([';', '\n'])
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(std::borrow::Cow::Borrowed)
        .collect();

    let mut has_global = false;
    let mut has_dxgi = false;
    let mut has_d3d9 = false;
    for entry in &entries {
        if let Some((key, _)) = entry.split_once('=') {
            let key = key.trim();
            if key.eq_ignore_ascii_case("dxvk.maxFrameRate") {
                has_global = true;
            } else if key.eq_ignore_ascii_case("dxgi.maxFrameRate") {
                has_dxgi = true;
            } else if key.eq_ignore_ascii_case("d3d9.maxFrameRate") {
                has_d3d9 = true;
            }
        }
    }

    let has_existing_cap = has_global || has_dxgi || has_d3d9;
    if has_global || (has_dxgi && has_d3d9) {
        return (None, has_existing_cap);
    }
    if !has_dxgi {
        entries.push(std::borrow::Cow::Owned(format!("dxgi.maxFrameRate={cap}")));
    }
    if !has_d3d9 {
        entries.push(std::borrow::Cow::Owned(format!("d3d9.maxFrameRate={cap}")));
    }
    (Some(entries.join(";")), has_existing_cap)
}

/// Apply the configured frame rate limit across DXVK 3+ (`DXVK_CONFIG`), legacy
/// DXVK/DXMT (`DXVK_FRAME_RATE`), and optionally VKD3D-Proton (`VKD3D_FRAME_RATE`).
///
/// DXVK 3.0 removed `DXVK_FRAME_RATE` in favor of `DXVK_CONFIG` options, and
/// VKD3D-Proton caps DirectX 12 via `VKD3D_FRAME_RATE`.
pub fn apply_fps_limit(env: &mut EnvMap, gs: &GameSettings, host: &HostEnv, include_vkd3d: bool) {
    if !gs.enable_dxvk_fps_limit {
        return;
    }
    let Ok(cap_val) = gs.dxvk_fps_cap.trim().parse::<i32>() else {
        return;
    };
    let cap = cap_val.to_string();
    let user_var = |key: &str| gs.environment_options.iter().rfind(|v| v.key.trim() == key);

    let existing = user_var("DXVK_CONFIG")
        .map(|v| strip_quotes(&v.value))
        .or_else(|| host.get("DXVK_CONFIG"))
        .unwrap_or("");
    let (merged, has_existing_cap) = with_dxvk_fps_limit(existing, cap_val);

    if !has_existing_cap && user_var("DXVK_FRAME_RATE").is_none() {
        env.insert("DXVK_FRAME_RATE".into(), cap.clone());
    }
    if let Some(merged) = merged {
        env.insert("DXVK_CONFIG".into(), merged);
    }
    if include_vkd3d && cap_val >= 0 && user_var("VKD3D_FRAME_RATE").is_none() {
        env.insert("VKD3D_FRAME_RATE".into(), cap);
    }
}

#[path = "env_steam.rs"]
mod env_steam;
pub use env_steam::proton_display_and_upscaler_env;

/// Apply Proton Wayland and HDR variables unless explicitly overridden in
/// `gs.environment_options`.
pub(crate) fn apply_proton_wayland_env(
    env: &mut EnvMap,
    gs: &GameSettings,
    gamescope_active: bool,
) {
    if !gs.enable_wine_wayland || gamescope_active {
        return;
    }
    let user_var = |key: &str| gs.environment_options.iter().rfind(|v| v.key.trim() == key);
    let user_wayland = user_var("PROTON_ENABLE_WAYLAND");
    let user_disabled_wayland = user_wayland.is_some_and(|v| {
        let val = strip_quotes(v.value.trim());
        val.is_empty() || val == "0" || val.eq_ignore_ascii_case("false")
    });
    if user_wayland.is_none() {
        env.insert("PROTON_ENABLE_WAYLAND".into(), "1".into());
    }
    if gs.enable_hdr && !user_disabled_wayland && user_var("PROTON_ENABLE_HDR").is_none() {
        env.insert("PROTON_ENABLE_HDR".into(), "1".into());
    }
}

/// Apply Wine Wayland (`DISPLAY=""`) and `DXVK_HDR` unless explicitly
/// overridden in `gs.environment_options`.
fn apply_wine_wayland_env(env: &mut EnvMap, gs: &GameSettings) {
    let user_var = |key: &str| gs.environment_options.iter().rfind(|v| v.key.trim() == key);
    let user_display = user_var("DISPLAY");
    let user_forced_x11 = user_display.is_some_and(|v| !strip_quotes(v.value.trim()).is_empty());
    if user_display.is_none() {
        env.insert("DISPLAY".into(), String::new());
    }
    if gs.enable_hdr && !user_forced_x11 && user_var("DXVK_HDR").is_none() {
        env.insert("DXVK_HDR".into(), "1".into());
    }
}

/// Insert every variable of `top` into `base`, overwriting existing keys.
pub fn layer(base: &mut EnvMap, top: EnvMap) {
    base.extend(top);
}

/// Borrowed equivalent of [`remove_quote_if_necessary`].
pub(crate) fn strip_quotes(s: &str) -> &str {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s.trim_matches('"')
    } else {
        s
    }
}

/// Heroic's `removeQuoteIfNecessary`: a value wrapped in double quotes loses
/// all leading and trailing `"` characters; anything else is kept verbatim.
pub fn remove_quote_if_necessary(s: &str) -> String {
    strip_quotes(s).to_string()
}

/// Normalize a Wine DLL override name: lowercase, trimmed, without `.dll`.
fn norm_dll_name(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    name.strip_suffix(".dll").map(str::to_owned).unwrap_or(name)
}

/// Whether a `WINEDLLOVERRIDES` string already specifies an entry for `dll`
/// (comparing without ASCII letter case or trailing `.dll`).
pub fn has_dll_override(existing: &str, dll: &str) -> bool {
    let target = norm_dll_name(dll);
    for entry in strip_quotes(existing).split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let dlls = entry.split_once('=').map_or(entry, |(d, _)| d);
        if dlls
            .split(',')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .any(|d| norm_dll_name(d) == target)
        {
            return true;
        }
    }
    false
}

/// Add DLL overrides to a `WINEDLLOVERRIDES` value: each `(dll, mode)` (as
/// `dxgi`, `n,b`) replaces whatever the value said about that DLL, and the
/// rest stays in order. Entries are `;`-separated `dll1,dll2=mode` lists, as
/// Wine reads them; names compare without letter case or `.dll`.
pub fn add_dll_overrides(existing: Option<&str>, add: &[(&str, &str)]) -> String {
    let ours: Vec<String> = add.iter().map(|(dll, _)| norm_dll_name(dll)).collect();
    let mut entries: Vec<String> = Vec::new();
    for entry in existing.map(strip_quotes).unwrap_or("").split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (dlls, mode) = match entry.split_once('=') {
            Some((dlls, mode)) => (dlls, Some(mode)),
            None => (entry, None),
        };
        let kept: Vec<&str> = dlls
            .split(',')
            .map(str::trim)
            .filter(|d| !d.is_empty() && !ours.contains(&norm_dll_name(d)))
            .collect();
        if kept.is_empty() {
            continue;
        }
        entries.push(match mode {
            Some(mode) => format!("{}={mode}", kept.join(",")),
            None => kept.join(","),
        });
    }
    entries.extend(
        add.iter()
            .map(|(dll, mode)| format!("{}={mode}", norm_dll_name(dll))),
    );
    entries.join(";")
}

/// Add `(dll, mode)` pairs directly to `WINEDLLOVERRIDES` in `env` without
/// allocating intermediate [`irori_core::DllOverride`] records.
pub fn apply_dll_override_pairs(env: &mut EnvMap, add: &[(&str, &str)]) {
    if add.is_empty() {
        return;
    }
    let key = env
        .keys()
        .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .cloned()
        .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
    let value = add_dll_overrides(env.get(&key).map(String::as_str), add);
    env.insert(key, value);
}

/// Add the game's own DLL overrides (`iroriDllOverrides`) to the
/// `WINEDLLOVERRIDES` in `env`, under whatever letter case the user wrote
/// the variable in. Each replaces what the variable said about its DLL;
/// entries that can't be read are left out.
pub fn apply_dll_overrides(env: &mut EnvMap, overrides: &[irori_core::DllOverride]) {
    let pairs: Vec<(String, &'static str)> = overrides
        .iter()
        .filter_map(irori_core::DllOverride::wine_pair)
        .collect();
    if !pairs.is_empty() {
        let add: Vec<(&str, &str)> = pairs.iter().map(|(d, m)| (d.as_str(), *m)).collect();
        apply_dll_override_pairs(env, &add);
    }
}

/// `HEROIC_APP_SOURCE` value of a runner.
pub fn app_source(runner: &Runner) -> &str {
    match runner {
        Runner::Legendary => "epic",
        Runner::Nile => "amazon",
        other => other.id(),
    }
}

/// `STORE` value understood by umu (none for sideloaded apps).
pub fn umu_store(runner: &Runner) -> Option<&'static str> {
    match runner {
        Runner::Gog => Some("gog"),
        Runner::Legendary => Some("egs"),
        Runner::Nile => Some("amazon"),
        Runner::Zoom => Some("zoomplatform"),
        Runner::Itch => Some("itchio"),
        Runner::GameJolt => Some("gamejolt"),
        Runner::BattleNet => Some("battlenet"),
        Runner::Xbox
        | Runner::Steam
        | Runner::Sideload
        | Runner::Emulation
        | Runner::Launchers
        | Runner::Recomp
        | Runner::Psn
        | Runner::Extension(_) => None,
    }
}

/// Identity variables for wrappers, scripts and umu.
pub fn wrapper_env(id: &GameId) -> EnvMap {
    let mut env = EnvMap::new();
    env.insert("HEROIC_APP_NAME".into(), id.app_name.to_string());
    env.insert("HEROIC_APP_RUNNER".into(), id.runner.id().into());
    // Irori's own name for the game (`<runner>/<app>`, as `irori list --json`
    // and `--launch` write it), so other tools can tell its processes apart
    // from Heroic's, which set the same `HEROIC_APP_*` variables.
    env.insert(
        "IRORI_GAME_ID".into(),
        format!("{}/{}", id.runner.id(), id.app_name),
    );
    env.insert("GAMEID".into(), "umu-0".into());
    env.insert("HEROIC_APP_SOURCE".into(), app_source(&id.runner).into());
    if let Some(store) = umu_store(&id.runner) {
        env.insert("STORE".into(), store.into());
    }
    env
}

/// Variables shared by native and Windows launches: PRIME offload,
/// `STEAM_COMPAT_INSTALL_PATH`, the Steam runtime for native games
/// (`PROTONPATH`), the user's variables, and the `LD_PRELOAD` reset.
///
/// `steam_runtime` is the umu runtime name and must only be passed for native
/// games that run through umu.
pub fn generic_env(
    settings: &GameSettings,
    install_path: Option<&Path>,
    steam_runtime: Option<&str>,
    host: &HostEnv,
) -> EnvMap {
    generic_env_for(
        irori_core::HostPlatform::current(),
        settings,
        install_path,
        steam_runtime,
        host,
    )
}

/// Assemble variables for an explicit host (also used by cross-platform tests).
pub fn generic_env_for(
    platform: irori_core::HostPlatform,
    settings: &GameSettings,
    install_path: Option<&Path>,
    steam_runtime: Option<&str>,
    host: &HostEnv,
) -> EnvMap {
    let mut env = EnvMap::new();
    // A chosen graphics card replaces the offload switch
    // (`crate::graphics::graphics_env`).
    if platform == irori_core::HostPlatform::Linux
        && settings.nvidia_prime
        && settings.gpu.trim().is_empty()
    {
        env.insert("DRI_PRIME".into(), "1".into());
        env.insert("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into());
        env.insert("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into());
    }
    if let Some(path) = install_path
        .filter(|p| platform == irori_core::HostPlatform::Linux && !p.as_os_str().is_empty())
    {
        env.insert(
            "STEAM_COMPAT_INSTALL_PATH".into(),
            path.to_string_lossy().into_owned(),
        );
    }
    if let Some(runtime) =
        steam_runtime.filter(|r| platform == irori_core::HostPlatform::Linux && !r.is_empty())
    {
        env.insert("PROTONPATH".into(), runtime.into());
    }
    if platform == irori_core::HostPlatform::Linux && settings.shader_cache_size > 0 {
        // Before the user's variables, so theirs (and the host's) win.
        let gib = u64::from(settings.shader_cache_size);
        for (key, value) in [
            ("__GL_SHADER_DISK_CACHE_SIZE", (gib << 30).to_string()),
            ("MESA_SHADER_CACHE_MAX_SIZE", format!("{gib}G")),
        ] {
            if !host.contains(key) {
                env.insert(key.into(), value);
            }
        }
    }
    if platform == irori_core::HostPlatform::Linux {
        if settings.amd_anti_lag {
            env.insert("ENABLE_LAYER_MESA_ANTI_LAG".into(), "1".into());
        }
        if settings.mesa_glthread {
            env.insert("mesa_glthread".into(), "true".into());
        }
    }
    for var in &settings.environment_options {
        let key = var.key.trim();
        if key.is_empty() {
            continue;
        }
        env.insert(key.to_string(), remove_quote_if_necessary(&var.value));
    }
    let user_sets_preload = settings
        .environment_options
        .iter()
        .any(|v| v.key.trim() == "LD_PRELOAD");
    if platform == irori_core::HostPlatform::Linux
        && !host.contains("LD_PRELOAD")
        && !user_sets_preload
    {
        env.insert("LD_PRELOAD".into(), String::new());
    }
    env
}

/// Inputs of [`wine_env`].
#[derive(Debug, Clone)]
pub struct WineEnvInput<'a> {
    pub settings: &'a GameSettings,
    /// The Wine/Proton build actually used (quotes already removed from `bin`).
    pub wine: &'a WineInstallation,
    pub prefix: &'a Path,
    /// Identifier used in `SteamGameId` (`heroic-<id>`); the install folder
    /// name, or `"0"`.
    pub game_id: &'a str,
    /// `STEAM_COMPAT_CLIENT_INSTALL_PATH`.
    pub steam_client_path: &'a Path,
    /// `PROTON_LOG_DIR`.
    pub proton_log_dir: &'a Path,
    pub eac_runtime: &'a Path,
    pub battleye_runtime: &'a Path,
    pub host: &'a HostEnv,
}

/// Old GE builds that misbehave with Steam's virtual gamepad variable.
static OLD_GE: Lazy<Regex> =
    lazy_regex::lazy_regex!(r"(GE|Wine|Proton)-(Proton[7-8]|[4-7].*-GE|GE-4.[0-9]*)");

/// Apply shared post-layer Wine/Proton overrides (`cnc-ddraw` and FPS limit).
fn finish_wine_env(env: &mut EnvMap, gs: &GameSettings, host: &HostEnv, include_vkd3d: bool) {
    crate::cnc_ddraw::apply_env(env, gs);
    apply_fps_limit(env, gs, host, include_vkd3d);
}

/// Wine/Proton specific variables (Heroic's `setupWineEnvVars`).
pub fn wine_env(input: &WineEnvInput<'_>) -> EnvMap {
    wine_env_for(irori_core::HostPlatform::current(), input)
}

/// Wine settings appropriate to the host; imported Linux settings must not
/// enable Linux graphics/runtime injection on macOS.
pub fn wine_env_for(platform: irori_core::HostPlatform, input: &WineEnvInput<'_>) -> EnvMap {
    if platform == irori_core::HostPlatform::Windows {
        return EnvMap::new();
    }
    if platform == irori_core::HostPlatform::Mac {
        let gs = input.settings;
        let mut env = EnvMap::new();
        if input.wine.kind == WineKind::Crossover {
            env.insert("CX_BOTTLE".into(), gs.wine_crossover_bottle.clone());
            // Tells CrossOver where the bottle is when its folder was moved.
            if let Some(bottles) = input.prefix.parent() {
                env.insert(
                    "CX_BOTTLE_PATH".into(),
                    bottles.to_string_lossy().into_owned(),
                );
            }
        } else {
            env.insert(
                "WINEPREFIX".into(),
                input.prefix.to_string_lossy().into_owned(),
            );
        }
        if gs.enable_esync || (gs.enable_msync && input.wine.kind == WineKind::Toolkit) {
            env.insert("WINEESYNC".into(), "1".into());
        }
        if gs.enable_msync {
            env.insert("WINEMSYNC".into(), "1".into());
        }
        if gs.advertise_avx_for_rosetta {
            env.insert("ROSETTA_ADVERTISE_AVX".into(), "1".into());
        }
        let fw = crate::sikarugir::cached_frameworks();
        crate::sikarugir::apply_wine_env(&mut env, input.wine, fw.as_deref(), input.host, gs);
        finish_wine_env(&mut env, gs, input.host, false);
        return env;
    }
    let gs = input.settings;
    let kind = input.wine.kind;
    let proton = kind == WineKind::Proton;
    let is_wine = kind == WineKind::Wine;
    let prefix = input.prefix.to_string_lossy().into_owned();
    let mut env = EnvMap::new();
    let mut set = |k: &str, v: &str| {
        env.insert(k.to_string(), v.to_string());
    };

    match kind {
        WineKind::Wine => {
            set("WINEPREFIX", &prefix);
            match gs
                .environment_options
                .iter()
                .find(|v| v.key.trim().eq_ignore_ascii_case("WINEDLLOVERRIDES"))
            {
                Some(user) => {
                    let value = remove_quote_if_necessary(&user.value);
                    let value = value.trim_end_matches(';');
                    let merged = if value.is_empty() {
                        "winemenubuilder.exe=d".to_string()
                    } else {
                        format!("{value};winemenubuilder.exe=d")
                    };
                    set(user.key.trim(), &merged);
                }
                None => set("WINEDLLOVERRIDES", "winemenubuilder.exe=d"),
            }
        }
        WineKind::Proton => {
            set(
                "STEAM_COMPAT_CLIENT_INSTALL_PATH",
                &input.steam_client_path.to_string_lossy(),
            );
            set("WINEPREFIX", &prefix);
            set("STEAM_COMPAT_DATA_PATH", &prefix);
            let dir = Path::new(&input.wine.bin)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            set("PROTONPATH", &dir);
        }
        WineKind::Crossover | WineKind::Toolkit => set("WINEPREFIX", &prefix),
    }

    if gs.show_fps {
        set("DXVK_HUD", "fps");
    }
    if gs.enable_fsr {
        set("WINE_FULLSCREEN_FSR", "1");
        let strength = gs
            .max_sharpness
            .map(|s| s.to_string())
            .unwrap_or_else(|| "2".into());
        set("WINE_FULLSCREEN_FSR_STRENGTH", &strength);
    } else {
        set("WINE_FULLSCREEN_FSR", "0");
    }
    if gs.enable_esync && !proton {
        set("WINEESYNC", "1");
    }
    if !gs.enable_esync && proton {
        set("PROTON_NO_ESYNC", "1");
    }
    if gs.enable_fsync && !proton {
        set("WINEFSYNC", "1");
    }
    if !gs.enable_fsync && proton {
        set("PROTON_NO_FSYNC", "1");
    }
    // Proton-GE turns NTSync on with `WINENTSYNC` unless `PROTON_NO_NTSYNC`
    // is set, and the Wine of Proton-CachyOS and Proton-Wineland reads
    // `PROTON_NO_NTSYNC` itself, run through Proton or not. Builds patched
    // like Wine-GE wait for `WINENTSYNC`; upstream Wine 11 uses `/dev/ntsync`
    // whenever it exists and reads neither.
    if gs.ntsync && !proton {
        set("WINENTSYNC", "1");
    }
    if !gs.ntsync {
        set("PROTON_NO_NTSYNC", "1");
    }
    if proton && gs.proton_prefer_sdl {
        set("PROTON_PREFER_SDL", "1");
    }
    if gs.enable_wow64 {
        if proton {
            set("PROTON_USE_WOW64", "1");
        } else {
            set("WINEARCH", "wow64");
        }
    }
    if gs.descriptor_heap {
        let user = gs
            .environment_options
            .iter()
            .find(|v| v.key.trim() == "VKD3D_CONFIG")
            .map(|v| remove_quote_if_necessary(&v.value));
        set(
            "VKD3D_CONFIG",
            &with_vkd3d_flag(user.as_deref().unwrap_or(""), "descriptor_heap"),
        );
        if proton {
            set("PROTON_VKD3D_HEAP", "1");
        }
    }
    if proton {
        for (on, key) in [
            (gs.dlss_upgrade, "PROTON_DLSS_UPGRADE"),
            (gs.dlss_indicator, "PROTON_DLSS_INDICATOR"),
            (gs.fsr4_upgrade, "PROTON_FSR4_UPGRADE"),
            (gs.fsr4_rdna3_upgrade, "PROTON_FSR4_RDNA3_UPGRADE"),
            (gs.xess_upgrade, "PROTON_XESS_UPGRADE"),
        ] {
            if on {
                set(key, "1");
            }
        }
    }
    // DXVK and VKD3D-Proton pass Reflex on by themselves once DXVK-NVAPI is
    // on; Vulkan games need DXVK-NVAPI's layer, which stays off unless asked.
    if gs.nvidia_reflex
        && gs.auto_install_dxvk_nvapi
        && !gs
            .environment_options
            .iter()
            .any(|v| v.key.trim() == "DXVK_NVAPI_VKREFLEX")
    {
        set("DXVK_NVAPI_VKREFLEX", "1");
    }
    if proton {
        if gs.auto_install_dxvk_nvapi {
            set("PROTON_ENABLE_NVAPI", "1");
            set("DXVK_NVAPI_ALLOW_OTHER_DRIVERS", "1");
        } else {
            set("PROTON_DISABLE_NVAPI", "1");
        }
    }
    if gs.auto_install_dxvk_nvapi && is_wine {
        set("DXVK_ENABLE_NVAPI", "1");
        set("DXVK_NVAPI_ALLOW_OTHER_DRIVERS", "1");
    }
    if gs.eac_runtime {
        set("PROTON_EAC_RUNTIME", &input.eac_runtime.to_string_lossy());
    }
    if gs.battl_eye_runtime {
        set(
            "PROTON_BATTLEYE_RUNTIME",
            &input.battleye_runtime.to_string_lossy(),
        );
    }
    if proton {
        let app_id = input
            .host
            .get("STEAM_COMPAT_APP_ID")
            .filter(|v| !v.is_empty())
            .unwrap_or("0")
            .to_string();
        let steam_app_id = input
            .host
            .get("SteamAppId")
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| app_id.clone());
        let steam_game_id = input
            .host
            .get("SteamGameId")
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("irori-{}", input.game_id));
        set("STEAM_COMPAT_APP_ID", &app_id);
        set("SteamAppId", &steam_app_id);
        set("SteamGameId", &steam_game_id);
        set("PROTON_LOG_DIR", &input.proton_log_dir.to_string_lossy());
        if gs.verbose_logs {
            for (k, v) in [
                ("WINEDEBUG", "+fixme"),
                ("DXVK_LOG_LEVEL", "info"),
                ("VKD3D_DEBUG", "fixme"),
            ] {
                if !gs.environment_options.iter().any(|e| e.key.trim() == k) {
                    set(k, v);
                }
            }
        }
    }
    if !gs.prefer_system_libs && is_wine {
        let host_ld = input.host.get("LD_LIBRARY_PATH").unwrap_or("");
        if !input.host.contains("ORIG_LD_LIBRARY_PATH") {
            set("ORIG_LD_LIBRARY_PATH", host_ld);
        }
        let lib = input.wine.lib.as_deref().unwrap_or("");
        let lib32 = input.wine.lib32.as_deref().unwrap_or("");
        if !lib.is_empty() && !lib32.is_empty() {
            let ld: Vec<&str> = [lib, lib32, host_ld]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            set("LD_LIBRARY_PATH", &ld.join(":"));
            let (lib, lib32) = (PathBuf::from(lib), PathBuf::from(lib32));
            let (gst, gst32) = (lib.join("gstreamer-1.0"), lib32.join("gstreamer-1.0"));
            if gst.exists() && gst32.exists() {
                set(
                    "GST_PLUGIN_SYSTEM_PATH_1_0",
                    &format!("{}:{}", gst.display(), gst32.display()),
                );
            }
            let (dll, dll32) = (lib.join("wine"), lib32.join("wine"));
            if dll.exists() && dll32.exists() {
                set(
                    "WINEDLLPATH",
                    &format!("{}:{}", dll.display(), dll32.display()),
                );
            }
        } else {
            let n = &input.wine.name;
            tracing::debug!("{n} ships no lib/lib32 folders; using system libraries");
        }
    }
    if OLD_GE.is_match(&input.wine.name) {
        tracing::warn!(
            "{} is an old GE build; disabling Steam's virtual gamepad info",
            input.wine.name
        );
        set("SteamVirtualGamepadInfo", "");
    }
    // Gamescope gives its children an X server and no Wayland socket, so
    // Wine's Wayland driver would leave gamescope's window empty.
    if gs.enable_wine_wayland && !crate::wrappers::gamescope_enabled(&gs.gamescope) {
        if proton {
            apply_proton_wayland_env(&mut env, gs, false);
        } else {
            apply_wine_wayland_env(&mut env, gs);
        }
    }
    finish_wine_env(&mut env, gs, input.host, true);
    env
}

/// Irori's `WINEDEBUG` for games: Wine's loader errors (a missing
/// `MSVCP140.dll`) and .NET errors only. Proton's own default, `-all`,
/// leaves nothing in the log when a game closes at once, and Wine's
/// prints every channel.
pub const GAME_WINEDEBUG: &str = "-all,err+module,err+mscoree";

/// `WINEDEBUG` for a game started through Wine or Proton, so its log names
/// the DLL it couldn't load. Left to the user when the game's variables or
/// Irori's own environment set it, and to [`wine_env`] with verbose logs.
/// Installers, winetricks and the other Wine tools don't get it.
pub fn game_debug_env(settings: &GameSettings, host: &HostEnv) -> EnvMap {
    let user_set = settings
        .environment_options
        .iter()
        .any(|e| e.key.trim() == "WINEDEBUG");
    if user_set || settings.verbose_logs || host.contains("WINEDEBUG") {
        return EnvMap::new();
    }
    EnvMap::from([("WINEDEBUG".to_string(), GAME_WINEDEBUG.to_string())])
}

#[cfg(test)]
mod tests;
