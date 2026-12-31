//! Shared Linux Flatpak application discovery, validation, icon/category
//! enrichment, and `flatpak run` flag injection helpers.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::host;
use crate::process::{self, CommandSpec, RunOptions};
use irori_core::launch::LaunchEnvironment;

/// Command users can run on the host to allow Irori's Flathub Flatpak to list
/// and launch host Flatpak apps via `flatpak-spawn --host`.
pub const FLATPAK_HOST_OVERRIDE_CMD: &str =
    "flatpak override --user --talk-name=org.freedesktop.Flatpak app.irori.Irori";

/// One installed Flatpak application discovered on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFlatpak {
    pub app_id: String,
    pub name: String,
    pub version: String,
    pub origin: String,
    pub icon_path: Option<PathBuf>,
    pub is_game: bool,
}

/// Result of probing host Flatpak availability and installed apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlatpakHostState {
    Ready(Vec<InstalledFlatpak>),
    /// Irori runs inside a Flatpak without `org.freedesktop.Flatpak` access.
    HostSpawnBlocked,
    /// `flatpak` is not installed on this computer (or not Linux).
    Unavailable,
}

/// Validate a Flatpak application ID before passing it to `flatpak`.
pub fn is_valid_app_id(app_id: &str) -> bool {
    !app_id.is_empty()
        && !app_id.starts_with('-')
        && app_id.contains('.')
        && app_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Parse `[Installation ...]` sections from a Flatpak `installations.d/*.conf`
/// file and return all non-empty `Path=` directories.
pub fn parse_installation_conf(contents: &str) -> Vec<PathBuf> {
    let mut in_install = false;
    let mut paths = Vec::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_install = trimmed.starts_with("[Installation ");
            continue;
        }
        if in_install && let Some(val) = trimmed.strip_prefix("Path=") {
            let val = val.trim();
            if !val.is_empty() {
                paths.push(PathBuf::from(val));
            }
        }
    }
    paths
}

fn push_unique_path(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !path.as_os_str().is_empty() && !out.iter().any(|existing| existing == &path) {
        out.push(path);
    }
}

/// Configured user, system, and `/etc/flatpak/installations.d/*.conf` Flatpak
/// installation roots on Linux.
pub fn flatpak_install_roots() -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(4);
    if let Some(dir) = std::env::var_os("FLATPAK_USER_DIR").filter(|v| !v.is_empty()) {
        push_unique_path(&mut roots, PathBuf::from(dir));
    } else if let Some(home) = dirs::home_dir() {
        push_unique_path(&mut roots, home.join(".local/share/flatpak"));
    }
    if let Some(dir) = std::env::var_os("FLATPAK_SYSTEM_DIR").filter(|v| !v.is_empty()) {
        push_unique_path(&mut roots, PathBuf::from(dir));
    } else {
        push_unique_path(&mut roots, PathBuf::from("/var/lib/flatpak"));
    }
    if let Ok(entries) = std::fs::read_dir("/etc/flatpak/installations.d") {
        let mut confs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("conf"))
            .collect();
        confs.sort();
        for conf in confs {
            if let Ok(contents) = std::fs::read_to_string(&conf) {
                for path in parse_installation_conf(&contents) {
                    push_unique_path(&mut roots, path);
                }
            }
        }
    }
    roots
}

/// Configured user, system, and extra Flatpak `app/` directories on Linux.
pub fn flatpak_app_roots() -> Vec<PathBuf> {
    flatpak_install_roots()
        .into_iter()
        .map(|root| root.join("app"))
        .collect()
}

/// Configured user, system, and extra Flatpak `exports/share/` directories on Linux.
pub fn flatpak_export_roots() -> Vec<PathBuf> {
    flatpak_install_roots()
        .into_iter()
        .map(|root| root.join("exports/share"))
        .collect()
}

/// Resolve the working directory (`--cwd`) for a Flatpak app: uses `custom`
/// (with leading `~` expanded) when non-empty, otherwise `~/.var/app/<app-id>`
/// if it exists as a directory, else `$HOME`.
pub fn resolve_cwd(app_id: &str, custom: &str) -> Option<PathBuf> {
    let custom = custom.trim();
    if !custom.is_empty() {
        return Some(irori_core::paths::expand_home(custom));
    }
    let home = dirs::home_dir()?;
    let var_app = home.join(".var/app").join(app_id);
    if var_app.is_dir() {
        Some(var_app)
    } else {
        Some(home)
    }
}

/// Whether `app_id` has a `current` deployment under any of `app_roots`.
pub fn is_app_installed_in(app_id: &str, app_roots: &[PathBuf]) -> bool {
    if !is_valid_app_id(app_id) {
        return false;
    }
    app_roots
        .iter()
        .any(|root| root.join(app_id).join("current").exists())
}

/// Fast local filesystem check for an installed Flatpak app (zero subprocesses).
pub fn is_app_installed_locally(app_id: &str) -> bool {
    is_app_installed_in(app_id, &flatpak_app_roots())
}

/// Parse `flatpak list --app --columns=application,name,version,origin` stdout.
pub fn parse_list_output(stdout: &str) -> Vec<InstalledFlatpak> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut cols = line.split('\t');
        let app_id = cols.next().map(str::trim).unwrap_or_default();
        if !is_valid_app_id(app_id) || !seen.insert(app_id.to_string()) {
            continue;
        }
        let raw_name = cols.next().map(str::trim).unwrap_or_default();
        let name = if raw_name.is_empty() {
            app_id.rsplit('.').next().unwrap_or(app_id).to_string()
        } else {
            raw_name.to_string()
        };
        let version = cols.next().map(str::trim).unwrap_or_default().to_string();
        let origin = cols.next().map(str::trim).unwrap_or_default().to_string();
        apps.push(InstalledFlatpak {
            app_id: app_id.to_string(),
            name,
            version,
            origin,
            icon_path: None,
            is_game: false,
        });
    }
    apps
}

/// Extract `(icon_name, is_game)` from an exported `.desktop` file when readable.
fn parse_desktop_hints(path: &Path) -> (Option<String>, bool) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return (None, false);
    };
    let mut in_entry = false;
    let mut icon = None;
    let mut is_game = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(val) = line.strip_prefix("Icon=") {
            let val = val.trim();
            if !val.is_empty() {
                icon = Some(val.to_string());
            }
        } else if let Some(val) = line.strip_prefix("Categories=") {
            is_game = val
                .split(';')
                .any(|cat| cat.trim().eq_ignore_ascii_case("Game"));
        }
    }
    (icon, is_game)
}

/// Find the highest-resolution raster icon (PNG) exported by a Flatpak app,
/// falling back to its exported scalable SVG icon when no raster PNG exists.
pub fn resolve_exported_icon(app_id: &str, export_roots: &[PathBuf]) -> Option<PathBuf> {
    let desktop_icon = export_roots.iter().find_map(|root| {
        let path = root.join("applications").join(format!("{app_id}.desktop"));
        parse_desktop_hints(&path).0
    });
    if let Some(ref icon) = desktop_icon {
        let candidate = Path::new(icon);
        if candidate.is_absolute()
            && candidate.is_file()
            && candidate
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "png" | "jpg" | "jpeg" | "webp" | "svg"
                    )
                })
        {
            return Some(candidate.to_path_buf());
        }
    }
    let mut icon_names = Vec::with_capacity(2);
    if let Some(icon) = desktop_icon
        && !icon.contains('/')
        && icon != app_id
    {
        icon_names.push(icon);
    }
    icon_names.push(app_id.to_string());

    const SIZES: &[&str] = &["512x512", "256x256", "128x128", "64x64"];
    for root in export_roots {
        let hicolor = root.join("icons/hicolor");
        for size in SIZES {
            for name in &icon_names {
                let png = hicolor.join(size).join("apps").join(format!("{name}.png"));
                if png.is_file() {
                    return Some(png);
                }
            }
        }
    }
    for root in export_roots {
        let scalable = root.join("icons/hicolor/scalable/apps");
        for name in &icon_names {
            let svg = scalable.join(format!("{name}.svg"));
            if svg.is_file() {
                return Some(svg);
            }
        }
    }
    None
}

/// Whether `app_id`'s exported `.desktop` entry lists `Game` in `Categories=`.
pub fn desktop_is_game(app_id: &str, export_roots: &[PathBuf]) -> bool {
    export_roots.iter().any(|root| {
        let path = root.join("applications").join(format!("{app_id}.desktop"));
        parse_desktop_hints(&path).1
    })
}

/// Enrich parsed Flatpaks with exported PNG icons and `Game` category flags,
/// then sort games first, followed by case-insensitive display name and app ID.
pub fn enrich_and_sort(apps: &mut [InstalledFlatpak], export_roots: &[PathBuf]) {
    for app in apps.iter_mut() {
        app.is_game = desktop_is_game(&app.app_id, export_roots);
        app.icon_path = resolve_exported_icon(&app.app_id, export_roots);
    }
    apps.sort_by(|a, b| {
        b.is_game
            .cmp(&a.is_game)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.app_id.cmp(&b.app_id))
    });
}

/// Query installed Flatpak applications on the host.
pub async fn list_installed_apps() -> Result<FlatpakHostState> {
    if !cfg!(target_os = "linux") {
        return Ok(FlatpakHostState::Unavailable);
    }
    if host::is_flatpak() && !host::can_spawn_host().await {
        return Ok(FlatpakHostState::HostSpawnBlocked);
    }
    let Some(flatpak) = host::find_program("flatpak").await else {
        return Ok(FlatpakHostState::Unavailable);
    };
    let spec = host::command(CommandSpec::new(flatpak).args([
        "list",
        "--app",
        "--columns=application,name,version,origin",
    ]));
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        anyhow::bail!("{}", out.error_summary());
    }
    let mut apps = parse_list_output(&out.stdout);
    let export_roots = flatpak_export_roots();
    let apps = irori_core::task::spawn_blocking(move || {
        enrich_and_sort(&mut apps, &export_roots);
        apps
    })
    .await?;
    Ok(FlatpakHostState::Ready(apps))
}

/// Batch query of all installed Flatpak application IDs on the host in a single
/// subprocess. Returns `None` when `flatpak` is unavailable or host spawn is
/// blocked.
pub async fn installed_app_ids_on_host() -> Option<HashSet<String>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    if host::is_flatpak() && !host::can_spawn_host().await {
        return None;
    }
    let flatpak = host::find_program("flatpak").await?;
    let spec =
        host::command(CommandSpec::new(flatpak).args(["list", "--app", "--columns=application"]));
    let out = process::run(&spec, RunOptions::default()).await.ok()?;
    if !out.success() {
        return None;
    }
    Some(
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|id| is_valid_app_id(id))
            .map(ToOwned::to_owned)
            .collect(),
    )
}

/// Probe a single Flatpak application ID via `flatpak info --show-ref`.
/// Returns `None` when `flatpak` is unavailable or host spawn is blocked.
pub async fn has_app_on_host(app_id: &str) -> Option<bool> {
    if !cfg!(target_os = "linux") || !is_valid_app_id(app_id) {
        return None;
    }
    if host::is_flatpak() && !host::can_spawn_host().await {
        return None;
    }
    let flatpak = host::find_program("flatpak").await?;
    let spec = host::command(CommandSpec::new(flatpak).args(["info", "--show-ref", app_id]));
    let out = process::run(&spec, RunOptions::default()).await.ok()?;
    Some(out.success())
}

pub fn is_flatpak_hud_var(key: &str) -> bool {
    key.starts_with("MANGOHUD") || key == "DISABLE_MANGOHUD"
}

pub fn is_mangohud_wrapper(wrapper: &[String]) -> bool {
    wrapper
        .first()
        .and_then(|bin| Path::new(bin).file_name())
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mangohud")
}

/// Format a multi-line `MangoHud.conf` body for inline `MANGOHUD_CONFIG`
/// (`fps_value=30,60` -> `fps_value=30+60`).
pub fn format_inline_mangohud_config(conf: &str) -> String {
    conf.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace(',', "+"))
        .collect::<Vec<_>>()
        .join(",")
}

/// For `flatpak run ... <AppId>` launches, strip any outer `mangohud` wrapper
/// and inject `--filesystem=<mangohud_dir>:ro`, `--unset-env=<K>`, and
/// `--env=<K>=<V>` immediately after `"run"` and strictly before `<AppId>`.
///
/// When `include_all_env` is `true`, every variable in `env.env` and
/// `env.env_remove` is forwarded into the sandbox; when `false`, only MangoHud
/// variables are forwarded.
pub fn apply_flatpak_run_env(
    command: &mut CommandSpec,
    env: &LaunchEnvironment,
    include_all_env: bool,
) -> Vec<Vec<String>> {
    let wrappers: Vec<Vec<String>> = env
        .wrappers
        .iter()
        .filter(|w| !is_mangohud_wrapper(w))
        .cloned()
        .collect();

    let is_flatpak = command
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak");
    let is_run = command
        .args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| a == "run");
    if !is_flatpak || !is_run {
        return wrappers;
    }

    let mut injected: Vec<std::ffi::OsString> = Vec::new();
    let mut ro_dirs: Vec<PathBuf> = Vec::new();
    for key in ["MANGOHUD_CONFIGFILE", "MANGOHUD_PRESETSFILE"] {
        if let Some(file) = env.env.get(key)
            && let Some(dir) = Path::new(file)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            && !ro_dirs.iter().any(|existing| existing == dir)
        {
            ro_dirs.push(dir.to_path_buf());
            injected.push(format!("--filesystem={}:ro", dir.display()).into());
        }
    }
    if ro_dirs.is_empty() && env.env.get("MANGOHUD").is_some_and(|v| v == "1") {
        injected.push("--filesystem=xdg-config/MangoHud:ro".into());
    }
    for key in &env.env_remove {
        if include_all_env || is_flatpak_hud_var(key) {
            injected.push(format!("--unset-env={key}").into());
        }
    }
    for (key, val) in &env.env {
        if include_all_env || is_flatpak_hud_var(key) {
            let effective = if key == "MANGOHUD_CONFIG" && val.contains('\n') {
                format_inline_mangohud_config(val)
            } else {
                val.clone()
            };
            injected.push(format!("--env={key}={effective}").into());
        }
    }
    if !injected.is_empty() {
        command.args.splice(1..1, injected);
    }
    wrappers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_flatpak_app_ids() {
        assert!(is_valid_app_id("org.prismlauncher.PrismLauncher"));
        assert!(is_valid_app_id("org.DolphinEmu.dolphin-emu"));
        assert!(is_valid_app_id("net.sourceforge.m64py.M64Py"));
        assert!(!is_valid_app_id(""));
        assert!(!is_valid_app_id("--system"));
        assert!(!is_valid_app_id("no_dots"));
        assert!(!is_valid_app_id("org.bad id"));
    }

    #[test]
    fn parses_and_deduplicates_flatpak_list_output() {
        let out = "\
org.prismlauncher.PrismLauncher\tPrism Launcher\t9.4\tflathub
org.prismlauncher.PrismLauncher\tPrism Launcher\t9.4\tflathub
com.hypixel.Hytale\t\t1.0\tlocal
not-an-id\tBroken\t1.0\tflathub
";
        let apps = parse_list_output(out);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].app_id, "org.prismlauncher.PrismLauncher");
        assert_eq!(apps[0].name, "Prism Launcher");
        assert_eq!(apps[0].version, "9.4");
        assert_eq!(apps[0].origin, "flathub");
        assert_eq!(apps[1].app_id, "com.hypixel.Hytale");
        assert_eq!(apps[1].name, "Hytale");
    }

    #[test]
    fn enriches_icons_and_sorts_games_before_utilities() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("exports/share");
        std::fs::create_dir_all(share.join("applications")).unwrap();
        std::fs::create_dir_all(share.join("icons/hicolor/256x256/apps")).unwrap();
        std::fs::create_dir_all(share.join("icons/hicolor/64x64/apps")).unwrap();
        std::fs::write(
            share.join("applications/org.prismlauncher.PrismLauncher.desktop"),
            "[Desktop Entry]\nName=Prism Launcher\nIcon=org.prismlauncher.PrismLauncher\nCategories=Game;Utility;\n",
        )
        .unwrap();
        std::fs::write(
            share.join("applications/org.mozilla.firefox.desktop"),
            "[Desktop Entry]\nName=Firefox\nCategories=Network;WebBrowser;\n",
        )
        .unwrap();
        let high_res = share.join("icons/hicolor/256x256/apps/org.prismlauncher.PrismLauncher.png");
        let low_res = share.join("icons/hicolor/64x64/apps/org.prismlauncher.PrismLauncher.png");
        std::fs::write(&high_res, b"png").unwrap();
        std::fs::write(&low_res, b"png").unwrap();

        let mut apps = vec![
            InstalledFlatpak {
                app_id: "org.mozilla.firefox".into(),
                name: "Alpha Browser".into(),
                version: "136".into(),
                origin: "flathub".into(),
                icon_path: None,
                is_game: false,
            },
            InstalledFlatpak {
                app_id: "org.prismlauncher.PrismLauncher".into(),
                name: "Prism Launcher".into(),
                version: "9.4".into(),
                origin: "flathub".into(),
                icon_path: None,
                is_game: false,
            },
        ];
        enrich_and_sort(&mut apps, &[share]);
        assert_eq!(apps[0].app_id, "org.prismlauncher.PrismLauncher");
        assert!(apps[0].is_game);
        assert_eq!(apps[0].icon_path, Some(high_res));
        assert_eq!(apps[1].app_id, "org.mozilla.firefox");
        assert!(!apps[1].is_game);
    }

    #[test]
    fn checks_local_installation_in_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("app");
        std::fs::create_dir_all(root.join("com.example.Game/current")).unwrap();
        assert!(is_app_installed_in(
            "com.example.Game",
            std::slice::from_ref(&root)
        ));
        assert!(!is_app_installed_in(
            "com.example.Other",
            std::slice::from_ref(&root)
        ));
        assert!(!is_app_installed_in("--bad", &[root]));
    }

    #[test]
    fn apply_flatpak_run_env_forwards_all_env_when_requested() {
        let mut env = LaunchEnvironment::default();
        env.env.insert("FOO".into(), "bar".into());
        env.env.insert("MANGOHUD".into(), "1".into());
        env.env_remove.push("UNSET_ME".into());
        env.wrappers = vec![vec!["mangohud".into()], vec!["gamemoderun".into()]];
        let mut spec = CommandSpec::new("flatpak").args([
            "run",
            "org.prismlauncher.PrismLauncher",
            "--launch",
            "Survival",
        ]);
        let wrappers = apply_flatpak_run_env(&mut spec, &env, true);
        assert_eq!(wrappers, vec![vec!["gamemoderun"]]);
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let app_idx = args
            .iter()
            .position(|a| a == "org.prismlauncher.PrismLauncher")
            .unwrap();
        let foo_idx = args.iter().position(|a| a == "--env=FOO=bar").unwrap();
        let unset_idx = args
            .iter()
            .position(|a| a == "--unset-env=UNSET_ME")
            .unwrap();
        assert!(foo_idx < app_idx);
        assert!(unset_idx < app_idx);
        assert_eq!(args[app_idx + 1], "--launch");
        assert_eq!(args[app_idx + 2], "Survival");
    }

    #[test]
    fn parses_custom_flatpak_installation_configs() {
        let conf = "\
# Comment
[Installation \"sdcard\"]
Path=/run/media/deck/SD/flatpak
DisplayName=SD Card

[OtherSection]
Path=/ignored/path

[Installation \"extra\"]
Path=/mnt/games/flatpak
";
        assert_eq!(
            parse_installation_conf(conf),
            vec![
                PathBuf::from("/run/media/deck/SD/flatpak"),
                PathBuf::from("/mnt/games/flatpak"),
            ]
        );
    }

    #[test]
    fn resolves_scalable_svg_icon_when_no_png_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("exports/share");
        std::fs::create_dir_all(share.join("icons/hicolor/scalable/apps")).unwrap();
        let svg = share.join("icons/hicolor/scalable/apps/org.flatpak.Builder.svg");
        std::fs::write(&svg, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();

        let found = resolve_exported_icon("org.flatpak.Builder", std::slice::from_ref(&share));
        assert_eq!(found, Some(svg));
    }

    #[test]
    fn resolve_cwd_prefers_custom_override_over_default() {
        let custom = resolve_cwd("org.flatpak.Builder", " /tmp/custom-cwd ");
        assert_eq!(custom, Some(PathBuf::from("/tmp/custom-cwd")));
        let fallback = resolve_cwd("org.example.NonExistentAppId", "");
        assert_eq!(fallback, dirs::home_dir());
    }
}
