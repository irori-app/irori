//! Wine selection, library entry mapping, registry text, and context helpers
//! for Lutris install scripts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use irori_core::{GameId, Paths, Runner, WineKind};
use irori_scripts::model::{AutosetupStore, RegType};
use irori_scripts::{
    Context, Outcome, RegistryRequest, Script, ScriptRecord, WineMatch, match_wine_version,
};
use irori_settings_schema::{AppSettings, LutrisScriptRecord, SandboxSettings, WineInstallation};
use serde_json::{Value, json};

use super::WinePick;

/// The build for a script asking for `requested`: the same or a close
/// build from `available`, else `default`, else the recommended one.
/// CrossOver builds are left out: they run bottles, not the script's prefix.
pub(crate) fn pick_wine(
    requested: Option<&str>,
    available: &[WineInstallation],
    default: Option<&WineInstallation>,
) -> Option<WinePick> {
    let usable: Vec<&WineInstallation> = available
        .iter()
        .filter(|w| w.kind != WineKind::Crossover)
        .collect();
    let fallback = || {
        default
            .filter(|d| d.kind != WineKind::Crossover && d.is_set())
            .cloned()
            .or_else(|| {
                let owned: Vec<WineInstallation> = usable.iter().map(|w| (*w).clone()).collect();
                irori_runtime::recommended(&owned).cloned()
            })
    };
    let Some(requested) = requested.map(str::trim).filter(|r| !r.is_empty()) else {
        return fallback().map(|build| WinePick {
            build,
            matched: None,
        });
    };
    let names: Vec<&str> = usable.iter().map(|w| w.name.as_str()).collect();
    let matched = match_wine_version(requested, &names);
    let named = match &matched {
        WineMatch::Exact(name)
        | WineMatch::Close {
            available: name, ..
        } => usable
            .iter()
            .find(|w| &w.name == name)
            .map(|w| (*w).clone()),
        WineMatch::NotAvailable { .. } => None,
    };
    named.or_else(fallback).map(|build| WinePick {
        build,
        matched: Some(matched),
    })
}

/// Whether `script` runs anything with Wine.
pub(crate) fn uses_wine(script: &Script) -> bool {
    use irori_scripts::{Command, Task};
    script.info.runner == "wine"
        || script.steps.iter().any(|s| {
            matches!(
                s.command,
                Command::Task(
                    Task::CreatePrefix(_)
                        | Task::WineExec(_)
                        | Task::Winetricks(_)
                        | Task::SetRegedit(_)
                        | Task::WineKill(_)
                )
            )
        })
}

/// Whether Irori can add games of the Lutris runner `runner` to its library.
pub fn runner_supported(runner: &str) -> bool {
    matches!(runner, "wine" | "linux") || irori_extras::lutris_import::is_emulator_runner(runner)
}

/// The store a script's autosetup belongs to, by Irori's name.
pub fn autosetup_store_name(store: AutosetupStore) -> &'static str {
    match store {
        AutosetupStore::Gog => Runner::Gog.store_name(),
        AutosetupStore::Amazon => Runner::Nile.store_name(),
        AutosetupStore::Zoom => Runner::Zoom.store_name(),
    }
}

/// A script tried to install its game through a store Irori has natively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallFromStore(pub AutosetupStore);

impl std::fmt::Display for InstallFromStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let store = autosetup_store_name(self.0);
        write!(
            f,
            "This script sets the game up through {store}. Install it from {store} in Irori instead"
        )
    }
}

impl std::error::Error for InstallFromStore {}

/// What a finished install becomes in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptLibraryEntry {
    /// An added app: a Windows program (run with Wine outside Windows) or a
    /// native one.
    App {
        title: String,
        program: PathBuf,
        windows: bool,
        args: String,
        /// The game folder; uninstalling with files removes it.
        folder: PathBuf,
    },
    /// A game in the ROM library.
    Emulated {
        title: String,
        file: PathBuf,
        system: String,
    },
}

/// A finished install, ready to add.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptGame {
    pub entry: ScriptLibraryEntry,
    /// Per-game settings to set once the game is added, by settings key.
    pub settings: Vec<(&'static str, Value)>,
}

/// The `iroriLutrisScript` record of an install.
fn script_record(record: &ScriptRecord) -> LutrisScriptRecord {
    LutrisScriptRecord {
        slug: record.slug.clone(),
        installer_slug: record.installer_slug.clone(),
        version: record.version.clone(),
        revision: record.revision.clone(),
        source_url: record.source_url.clone(),
    }
}

fn env_value(env: &BTreeMap<String, String>) -> Value {
    Value::Array(
        env.iter()
            .map(|(k, v)| json!({"key": k, "value": v}))
            .collect(),
    )
}

/// Describe what `outcome` becomes in the library. `wine` is the build the
/// install used; `program` replaces the game's program (the user's choice
/// after [`irori_scripts::ScriptError::MissingExecutable`]); a game
/// installed in a sandbox keeps playing in it.
pub fn script_game(
    outcome: &Outcome,
    game_dir: &Path,
    wine: Option<&WineInstallation>,
    program: Option<&Path>,
    sandbox: SandboxSettings,
) -> Result<ScriptGame> {
    let game = outcome.game.as_ref().with_context(|| {
        format!(
            "This script adds to “{}” instead of installing a game, which Irori doesn’t support",
            outcome.record.slug
        )
    })?;
    let record = serde_json::to_value(script_record(&outcome.record))?;
    let mut settings = Vec::new();
    let entry = match game.runner.as_str() {
        "wine" | "linux" => {
            let windows = game.runner == "wine";
            let program = program
                .map(Path::to_path_buf)
                .or_else(|| game.exe.clone())
                .or_else(|| game.main_file.clone())
                .ok_or(irori_scripts::ScriptError::MissingExecutable { expected: None })?;
            let mut env = game.env.clone();
            if windows {
                if let Some(prefix) = &game.prefix {
                    settings.push((
                        "winePrefix",
                        Value::String(prefix.to_string_lossy().into_owned()),
                    ));
                }
                if let Some(build) = wine {
                    settings.push(("wineVersion", serde_json::to_value(build)?));
                }
                if game.arch.as_deref() == Some("win32") {
                    env.entry("WINEARCH".into()).or_insert("win32".into());
                }
                if let Some(umu_id) = env
                    .get("GAMEID")
                    .and_then(|v| irori_runtime::umu::normalize_id(v))
                {
                    settings.push(("iroriUmuId", Value::String(umu_id)));
                }
            }
            if game.prefer_system_libs {
                settings.push(("preferSystemLibs", Value::Bool(true)));
            }
            if !env.is_empty() {
                settings.push(("enviromentOptions", env_value(&env)));
            }
            if windows && !game.dll_overrides.is_empty() {
                settings.push((
                    "iroriDllOverrides",
                    serde_json::to_value(&game.dll_overrides)?,
                ));
            }
            ScriptLibraryEntry::App {
                title: game.name.clone(),
                program,
                windows,
                args: game.args.clone().unwrap_or_default(),
                folder: game_dir.to_path_buf(),
            }
        }
        runner => {
            let mut file = program
                .map(Path::to_path_buf)
                .or_else(|| game.rom.clone())
                .or_else(|| game.main_file.clone())
                .or_else(|| game.iso.clone())
                .or_else(|| game.path.clone())
                .or_else(|| game.exe.clone())
                .unwrap_or_else(|| game_dir.to_path_buf());
            // A DOSBox configuration is not a game file; the ROM library
            // finds the program in the game folder.
            if file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("conf"))
            {
                file = game_dir.to_path_buf();
            }
            let option = |key: &str| {
                game.options.get(key).and_then(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
            };
            let core = option("core");
            let platform = option("platform");
            let (system, engine) = match irori_extras::lutris_import::emulator_target(
                runner,
                &file,
                core.as_deref(),
                platform.as_deref(),
            ) {
                Some(Ok(target)) => target,
                Some(Err(reason)) => {
                    return Err(anyhow!(
                        "Irori can’t tell which system this {runner} game is for ({})",
                        reason.id()
                    ));
                }
                None => {
                    return Err(anyhow!(
                        "Irori can’t add games of the Lutris runner “{runner}” to the library"
                    ));
                }
            };
            anyhow::ensure!(
                irori_engines::systems::get(&system).is_some(),
                "Irori doesn’t support {system} games yet"
            );
            if irori_engines::EngineRef::parse(&engine)
                .is_some_and(|r| irori_engines::engine(&r.engine).is_some())
            {
                settings.push(("iroriEngine", Value::String(engine)));
            }
            ScriptLibraryEntry::Emulated {
                title: game.name.clone(),
                file,
                system,
            }
        }
    };
    if sandbox.is_enabled() {
        settings.push(("iroriSandbox", serde_json::to_value(sandbox)?));
    }
    settings.push(("iroriLutrisScript", record));
    Ok(ScriptGame { entry, settings })
}

/// The home folder a sandboxed install of the script `slug` had, until the
/// game it installed exists.
pub(super) fn install_sandbox_id(slug: &str) -> GameId {
    GameId::new(Runner::Sideload, format!("lutris-{slug}"))
}

/// Give the game `id` that the script `slug` installed the home folder its
/// installer wrote to in the sandbox, so the game finds what the installer
/// left there.
pub async fn adopt_install_home(slug: &str, id: &GameId) -> Result<()> {
    let from = irori_runtime::sandbox::sandbox_home(&install_sandbox_id(slug));
    let to = irori_runtime::sandbox::sandbox_home(id);
    if !from.is_dir() || to.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("Could not create {}", parent.display()))?;
    }
    tokio::fs::rename(&from, &to)
        .await
        .with_context(|| format!("Could not move {} to {}", from.display(), to.display()))
}

/// The `.reg` file text (without encoding) that sets one value.
pub(crate) fn reg_text(request: &RegistryRequest) -> Result<String> {
    let path = request.path.trim().trim_matches(['[', ']', '\\']);
    anyhow::ensure!(
        path.to_ascii_uppercase().starts_with("HKEY_") && !path.contains(['\n', '\r', ']']),
        "“{path}” is not a registry key"
    );
    let quote = |s: &str| -> Result<String> {
        anyhow::ensure!(
            !s.contains(['\n', '\r']),
            "registry values with line breaks are not supported"
        );
        Ok(format!(
            "\"{}\"",
            s.replace('\\', "\\\\").replace('"', "\\\"")
        ))
    };
    let name = if request.key.is_empty() {
        "@".to_string()
    } else {
        quote(&request.key)?
    };
    let value = request.value.trim();
    let hex_number = |max_digits: usize| -> Result<u64> {
        let digits = value
            .strip_prefix("0x")
            .or_else(|| value.strip_prefix("0X"))
            .unwrap_or(value);
        // Lutris writes the value after `dword:` as it is, so scripts give
        // these numbers in hexadecimal.
        anyhow::ensure!(
            !digits.is_empty()
                && digits.len() <= max_digits
                && digits.bytes().all(|b| b.is_ascii_hexdigit()),
            "“{value}” is not a hexadecimal number"
        );
        Ok(u64::from_str_radix(digits, 16)?)
    };
    let bytes = |b: &[u8]| {
        b.iter()
            .map(|x| format!("{x:02x}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let hex_list = |v: &str| {
        let v = v.replace([' ', ','], "");
        (!v.is_empty() && v.len().is_multiple_of(2) && v.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| {
                v.as_bytes()
                    .chunks(2)
                    .map(|c| String::from_utf8_lossy(c).to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join(",")
            })
    };
    let utf16 = |strings: &[&str], double: bool| {
        let mut out: Vec<u8> = Vec::new();
        for s in strings {
            for u in s.encode_utf16().chain([0]) {
                out.extend(u.to_le_bytes());
            }
        }
        if double {
            out.extend([0, 0]);
        }
        bytes(&out)
    };
    let data = match request.kind {
        RegType::Sz => quote(&request.value)?,
        RegType::Dword => format!("dword:{:08x}", hex_number(8)?),
        RegType::Qword => format!("hex(b):{}", bytes(&hex_number(16)?.to_le_bytes())),
        RegType::Binary => format!(
            "hex:{}",
            hex_list(value).with_context(|| format!("“{value}” is not a list of bytes"))?
        ),
        RegType::ExpandSz => format!(
            "hex(2):{}",
            hex_list(value).unwrap_or_else(|| utf16(&[&request.value], false))
        ),
        RegType::MultiSz => format!(
            "hex(7):{}",
            hex_list(value).unwrap_or_else(|| {
                let parts: Vec<&str> = request.value.split('\n').collect();
                utf16(&parts, true)
            })
        ),
    };
    Ok(format!(
        "Windows Registry Editor Version 5.00\r\n\r\n[{path}]\r\n{name}={data}\r\n"
    ))
}

/// A Unix path as Wine's `Z:` drive sees it.
pub(super) fn wine_path(path: &Path) -> String {
    format!("Z:{}", path.to_string_lossy().replace('/', "\\"))
}

/// The folder under `root` matching `rel` with any letter case.
pub(super) fn find_any_case(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
    {
        let exact = cur.join(part);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let lower = part.to_lowercase();
        cur = std::fs::read_dir(&cur)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().to_lowercase() == lower)?
            .path();
    }
    Some(cur)
}

/// Where an install of `script` into `game_dir` runs: its cache, home and
/// the folders a rollback must never touch. The consent screen builds its
/// plan from the same context, so what it lists is what runs.
pub fn script_context(app: &AppSettings, script: &Script, game_dir: &Path) -> Context {
    let cache_dir = Paths::get()
        .cache
        .join("lutris-installers")
        .join(irori_core::paths::sanitize(&script.info.game_slug));
    let mut ctx = Context::new(game_dir, cache_dir, irori_core::paths::expand_home("~"));
    ctx.protected = irori_core_io::fs_guard::protected_dirs(app);
    ctx
}

/// Free bytes on the disk that would hold `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    irori_services::games::free_space(path)
}
