//! Faugus Launcher: `games.json` in its config folder lists each game with
//! its program, prefix, Proton build ("runner"), environment and arguments.
//! Windows games become added games in that prefix; "Linux-Native" games
//! become added native games.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde_json::Value;

use super::{LutrisPlan, SkipReason, env_words, planned, xdg};
use crate::lutris_import::ImportKind;

const FLATPAK_ID: &str = "io.github.Faugus.faugus-launcher";

/// Faugus's runner for games that are not run through Proton.
const NATIVE: &str = "Linux-Native";

/// Where the game lists of each Faugus Launcher installation are.
pub fn discover() -> Vec<PathBuf> {
    discover_with(None)
}

/// Like [`discover`], using a user-selected custom folder or `games.json` file
/// when provided.
pub fn discover_with(custom: Option<&Path>) -> Vec<PathBuf> {
    if let Some(custom) = custom {
        return resolve_custom(custom).into_iter().collect();
    }
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    games_files_with(
        &home,
        &xdg(&home, "XDG_CONFIG_HOME", ".config"),
        &xdg(&home, "XDG_DATA_HOME", ".local/share"),
    )
}

/// Resolve a user-selected Faugus Launcher folder or `games.json` file.
/// Accepts `games.json` directly, a folder containing `games.json`, a parent
/// containing `faugus-launcher/games.json`, or a Flatpak root containing
/// `config/faugus-launcher/games.json` or `data/faugus-launcher/games.json`.
/// Validates that the file parses as a JSON array so unrelated files are
/// rejected.
pub fn resolve_custom(path: &Path) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if path.is_file() {
        let is_games_json = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("games.json"));
        if is_games_json {
            vec![path.to_path_buf()]
        } else {
            Vec::new()
        }
    } else {
        vec![
            path.join("games.json"),
            path.join("faugus-launcher/games.json"),
            path.join("config/faugus-launcher/games.json"),
            path.join("data/faugus-launcher/games.json"),
        ]
    };
    candidates.into_iter().find(|p| is_faugus_games_file(p))
}

fn is_faugus_games_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    std::fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .is_some_and(|v| v.is_array())
}

/// The game lists under `home`, the native one in `config`.
pub fn games_files(home: &Path, config: &Path) -> Vec<PathBuf> {
    games_files_with(home, config, &home.join(".local/share"))
}

/// The game lists under `home`, checking both XDG-configured and default host
/// config/data folders plus the Flatpak sandbox (deduplicated).
pub fn games_files_with(home: &Path, config: &Path, data: &Path) -> Vec<PathBuf> {
    let flatpak = home.join(".var/app").join(FLATPAK_ID);
    let raw = [
        config.join("faugus-launcher/games.json"),
        home.join(".config/faugus-launcher/games.json"),
        data.join("faugus-launcher/games.json"),
        home.join(".local/share/faugus-launcher/games.json"),
        flatpak.join("config/faugus-launcher/games.json"),
        flatpak.join("data/faugus-launcher/games.json"),
    ];
    let mut found = Vec::new();
    for path in raw {
        if path.is_file() && !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// Text of a field that Faugus writes as a string (or leaves out).
fn text(game: &Value, key: &str) -> String {
    match game.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        _ => String::new(),
    }
}

fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(home) = home {
        if raw == "~" {
            return home.to_path_buf();
        }
        if let Some(rest) = raw.strip_prefix("~/") {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Everything one `games.json` would import.
pub fn plan(games_file: &Path) -> Result<LutrisPlan> {
    plan_with_home(games_file, dirs::home_dir().as_deref())
}

fn plan_with_home(games_file: &Path, home: Option<&Path>) -> Result<LutrisPlan> {
    let raw = std::fs::read_to_string(games_file)
        .with_context(|| format!("reading {}", games_file.display()))?;
    let list: Vec<Value> = irori_core_io::json_store::from_str(&raw)
        .with_context(|| format!("{} is not a Faugus game list", games_file.display()))?;
    let mut out = LutrisPlan::default();
    for game in &list {
        let title = text(game, "title");
        let id = text(game, "gameid");
        if title.is_empty() && id.is_empty() {
            continue;
        }
        let path = text(game, "path");
        let runner = text(game, "runner");
        // "launch_arguments" holds variables (and sometimes a wrapper) put
        // before the game; "game_arguments" go after it.
        let launch = text(game, "launch_arguments");
        let mut env = env_words(&launch);
        for (toggle, bool_var) in [
            ("mangohud", Some("MANGOHUD")),
            ("gamemode", None),
            ("disable_hidraw", Some("PROTON_DISABLE_HIDRAW")),
        ] {
            match game.get(toggle) {
                Some(Value::Bool(true)) => {
                    if let Some(var) = bool_var {
                        env.insert(var.to_string(), "1".to_string());
                    }
                }
                Some(Value::String(s)) => env.extend(env_words(s.trim())),
                _ => {}
            }
        }
        // Anything else there wraps the game (Faugus's own tools) and is not
        // the game's.
        let args = irori_core::cmd_spec::split_args(&text(game, "game_arguments"));
        let args = (!args.is_empty()).then(|| {
            args.iter()
                .map(|a| irori_core::cmd_spec::shell_quote(a))
                .collect::<Vec<_>>()
                .join(" ")
        });
        let exe = expand_tilde(&path, home);
        let kind = if path.is_empty() {
            ImportKind::Skipped {
                reason: SkipReason::MissingEntryPoint,
            }
        } else if !exe.is_file() {
            ImportKind::Skipped {
                reason: SkipReason::FileMissing(exe),
            }
        } else if runner == NATIVE {
            ImportKind::Native {
                working_dir: exe.parent().map(Path::to_path_buf),
                exe,
                args,
                env,
            }
        } else if runner.eq_ignore_ascii_case("steam") {
            ImportKind::Skipped {
                reason: SkipReason::UnknownRunner(runner.clone()),
            }
        } else {
            let prefix = text(game, "prefix");
            ImportKind::Windows {
                working_dir: exe.parent().map(Path::to_path_buf),
                exe,
                args,
                prefix: (!prefix.is_empty()).then(|| expand_tilde(&prefix, home)),
                wine_version: (!runner.is_empty()).then(|| runner.clone()),
                arch: None,
                env,
                dll_overrides: Vec::new(),
            }
        };
        let mut planned = planned(
            if title.is_empty() { id.clone() } else { title },
            id,
            "faugus",
            kind,
        );
        planned.hidden = matches!(game.get("hidden"), Some(Value::Bool(true)));
        planned.favourite = matches!(game.get("favorite"), Some(Value::Bool(true)));
        let banner = text(game, "banner");
        planned.cover = (!banner.is_empty())
            .then(|| expand_tilde(&banner, home))
            .filter(|p| p.is_absolute() && p.is_file() && is_portrait(p));
        out.games.push(planned);
    }
    Ok(out)
}

/// Whether a picture is taller than wide (a cover rather than a banner).
fn is_portrait(path: &Path) -> bool {
    image::image_dimensions(path).is_ok_and(|(w, h)| h > w)
}

// Bottles and Faugus Launcher run on Linux only.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn reads_the_game_list() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let config = home.join(".config");
        let exe = home.join("Games/Celeste/Celeste.exe");
        let native = home.join("Games/Tux/supertux");
        for p in [&exe, &native] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let list = serde_json::json!([
            {
                "gameid": "celeste",
                "title": "Celeste",
                "path": exe,
                "prefix": home.join("Faugus/celeste"),
                "launch_arguments": "DXVK_ASYNC=1 PROTON_USE_WINED3D=0",
                "game_arguments": "-windowed \"two words\"",
                "mangohud": "MANGOHUD=1",
                "gamemode": "",
                "runner": "GE-Proton",
                "banner": ""
            },
            {
                "gameid": "tux",
                "title": "SuperTux",
                "path": native,
                "runner": "Linux-Native",
                "hidden": true
            },
            {
                "gameid": "gone",
                "title": "Gone",
                "path": "/nowhere/gone.exe",
                "runner": "GE-Proton"
            },
            {"gameid": "", "title": ""}
        ]);
        let file = config.join("faugus-launcher/games.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, list.to_string()).unwrap();

        assert_eq!(games_files(home, &config), std::slice::from_ref(&file));
        let plan = plan(&file).unwrap();
        assert_eq!(plan.games.len(), 3);
        match &plan.games[0].kind {
            ImportKind::Windows {
                exe: e,
                args,
                prefix,
                wine_version,
                env,
                ..
            } => {
                assert_eq!(e, &exe);
                assert_eq!(args.as_deref(), Some("-windowed 'two words'"));
                assert_eq!(prefix.as_deref(), Some(&*home.join("Faugus/celeste")));
                assert_eq!(wine_version.as_deref(), Some("GE-Proton"));
                assert_eq!(env.get("DXVK_ASYNC").map(String::as_str), Some("1"));
                assert_eq!(env.get("MANGOHUD").map(String::as_str), Some("1"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(plan.games[1].kind, ImportKind::Native { .. }));
        assert!(plan.games[1].hidden);
        // What Irori never deletes: each game's folder and prefix.
        let mut folders = plan.folders();
        folders.sort();
        let mut expected = vec![
            home.join("Faugus/celeste"),
            exe.parent().unwrap().to_path_buf(),
            native.parent().unwrap().to_path_buf(),
        ];
        expected.sort();
        assert_eq!(folders, expected);
        assert!(matches!(
            plan.games[2].kind,
            ImportKind::Skipped {
                reason: SkipReason::FileMissing(_)
            }
        ));
        assert!(super::super::bottles::BottlesDirs::under(home, &config).is_empty());
    }

    #[test]
    fn refuses_a_file_that_is_not_a_game_list() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("games.json");
        std::fs::write(&file, "{\"not\": \"a list\"}").unwrap();
        assert!(plan(&file).is_err());
    }

    #[test]
    fn discovers_host_config_when_xdg_points_elsewhere_and_supports_custom_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let sandbox_cfg = home.join(".var/app/app.irori.Irori/config");
        let sandbox_data = home.join(".var/app/app.irori.Irori/data");
        let host_file = home.join(".config/faugus-launcher/games.json");
        let data_file = home.join(".local/share/faugus-launcher/games.json");
        std::fs::create_dir_all(host_file.parent().unwrap()).unwrap();
        std::fs::create_dir_all(data_file.parent().unwrap()).unwrap();
        std::fs::write(&host_file, "[]").unwrap();
        std::fs::write(&data_file, "[]").unwrap();

        let found = games_files_with(home, &sandbox_cfg, &sandbox_data);
        assert_eq!(found, vec![host_file.clone(), data_file]);

        let custom_dir = home.join("disk2/my-faugus");
        let custom_file = custom_dir.join("games.json");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::write(&custom_file, "[]").unwrap();
        assert_eq!(resolve_custom(&custom_dir), Some(custom_file.clone()));
        assert_eq!(resolve_custom(&custom_file), Some(custom_file.clone()));
        assert_eq!(discover_with(Some(&custom_dir)), vec![custom_file]);

        // Non-array JSON is rejected as a Faugus game list.
        let bad = home.join("bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("games.json"), "{}").unwrap();
        assert_eq!(resolve_custom(&bad), None);
    }

    #[test]
    fn expands_tilde_paths_and_boolean_toggles() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let exe = home.join("Games/Hollow/Hollow.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        let file = home.join("games.json");
        let list = serde_json::json!([
            {
                "gameid": "hollow",
                "title": "Hollow",
                "path": "~/Games/Hollow/Hollow.exe",
                "prefix": "~/Faugus/hollow",
                "mangohud": true,
                "disable_hidraw": true,
                "runner": "GE-Proton"
            }
        ]);
        std::fs::write(&file, list.to_string()).unwrap();

        let planned = plan_with_home(&file, Some(home)).unwrap();
        assert_eq!(planned.games.len(), 1);
        match &planned.games[0].kind {
            ImportKind::Windows {
                exe: found_exe,
                prefix,
                env,
                ..
            } => {
                assert_eq!(found_exe, &exe);
                assert_eq!(prefix.as_deref(), Some(&*home.join("Faugus/hollow")));
                assert_eq!(env.get("MANGOHUD").map(String::as_str), Some("1"));
                assert_eq!(
                    env.get("PROTON_DISABLE_HIDRAW").map(String::as_str),
                    Some("1")
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
