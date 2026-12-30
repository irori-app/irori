//! Ubisoft Connect direct-launch URI resolution, Wine prefix scanning, and
//! installation checks for Epic-owned Ubisoft titles.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{GameInfo, LaunchPlan, WineLaunch, cmd_spec::CommandSpec};
use irori_epic_api::library::{CatalogMetadata, GameRecord};
use irori_launchers_data::{InstalledGame, LaunchSpec, Launcher, ScanReport};
use irori_settings_schema::LaunchRequest;

use crate::EpicStore;
use crate::state::{self, real_prefix};

/// Resolved Ubisoft Connect metadata for launching an Epic Ubisoft title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ResolvedUbisoft {
    pub game_id: Option<String>,
    pub additional_command_line: Option<String>,
}

/// Target handed to the host shell or Wine when starting a third-party Epic game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ThirdPartyTarget {
    Uri(String),
    Exe(String),
}

const EDITION_SUFFIXES: &[&str] = &[
    "game of the year edition",
    "collectors edition",
    "definitive edition",
    "standard edition",
    "ultimate edition",
    "complete edition",
    "fortunes edition",
    "special edition",
    "deluxe edition",
    "gold edition",
    "goty edition",
    "directors cut",
];

/// Locate the prefix root holding `drive_c` / `system.reg` (Proton `prefix/pfx`
/// or Wine `prefix`).
pub(crate) fn wine_prefix_root(prefix: &Path) -> Option<PathBuf> {
    if let Some(pfx) = real_prefix(prefix) {
        return Some(pfx);
    }
    let proton_pfx = prefix.join("pfx");
    if proton_pfx.join("drive_c").is_dir() {
        Some(proton_pfx)
    } else if prefix.join("drive_c").is_dir() {
        Some(prefix.to_path_buf())
    } else {
        None
    }
}

/// Native Windows path of `UbisoftConnect.exe`, preferring an existing install
/// under `%ProgramFiles(x86)%` or `%ProgramFiles%`.
pub(crate) fn native_ubisoft_connect_exe() -> Option<PathBuf> {
    let rel = Path::new("Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe");
    let mut fallback = None;
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(root) = std::env::var_os(var) else {
            continue;
        };
        let candidate = PathBuf::from(root).join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
        if fallback.is_none() {
            fallback = Some(candidate);
        }
    }
    fallback
}

/// Whether Ubisoft Connect is already installed in `wine_prefix` (or natively
/// on Windows when `wine_prefix` is `None`).
pub(crate) fn is_ubisoft_connect_installed(wine_prefix: Option<&Path>) -> bool {
    if let Some(prefix) = wine_prefix {
        return wine_prefix_root(prefix)
            .is_some_and(|pfx| Launcher::Ubisoft.exe_in_prefix(&pfx).is_file());
    }
    cfg!(windows) && native_ubisoft_connect_exe().is_some_and(|p| p.is_file())
}

/// Disable Ubisoft Connect's Wine-breaking in-game overlay inside `wine_prefix`.
pub(crate) fn prepare_ubisoft_wine_config(wine_prefix: &Path) {
    let Some(pfx) = wine_prefix_root(wine_prefix) else {
        return;
    };
    let drive = irori_launchers_data::drive_c(&pfx);
    if let Err(e) = irori_launchers_data::wine_config::prepare(Launcher::Ubisoft, &drive)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(
            "disabling Ubisoft Connect overlay in {}: {e}",
            drive.display()
        );
    }
}

/// Build the launch command for a third-party Epic game target (protocol URI or
/// bare launcher executable) on either Windows or Wine/Proton.
pub(crate) fn build_third_party_plan(
    target: ThirdPartyTarget,
    wine: Option<&WineLaunch>,
    native_ubisoft_exe: Option<PathBuf>,
    env: BTreeMap<String, String>,
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    let Some(wine) = wine else {
        let command = match target {
            ThirdPartyTarget::Uri(uri) => CommandSpec::new("rundll32.exe")
                .arg("url.dll,FileProtocolHandler")
                .arg(uri),
            ThirdPartyTarget::Exe(_) => {
                let exe = native_ubisoft_exe.context("Program Files directory not found")?;
                CommandSpec::new(exe)
            }
        };
        return Ok(LaunchPlan {
            command: command.envs(env).wrapped(&request.environment.wrappers),
            track_wineserver: false,
            watch: None,
        });
    };
    let mut argv = wine.exec_prefix();
    match target {
        ThirdPartyTarget::Uri(uri) => argv.extend(["start".to_string(), uri]),
        ThirdPartyTarget::Exe(exe) => argv.push(exe),
    }
    let mut argv = argv.into_iter();
    let program = argv
        .next()
        .context("Wine runtime produced an empty launch command")?;
    Ok(LaunchPlan {
        command: CommandSpec::new(program)
            .args(argv)
            .envs(env)
            .wrapped(&request.environment.wrappers),
        track_wineserver: true,
        watch: None,
    })
}

/// Normalize a game title for fuzzy matching across Epic and Ubisoft Connect
/// (stripping trademarks, apostrophes, punctuation, and case).
pub(crate) fn normalize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut in_word = false;
    for ch in title.chars() {
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '®' | '™' | '©') {
            continue;
        }
        if ch.is_alphanumeric() {
            if !in_word && !out.is_empty() {
                out.push(' ');
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            in_word = true;
        } else {
            in_word = false;
        }
    }
    out
}

fn strip_edition_suffix(norm: &str) -> &str {
    for suffix in EDITION_SUFFIXES {
        if let Some(stem) = norm.strip_suffix(suffix) {
            let trimmed = stem.trim_end();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    norm
}

fn is_numeric_product_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_digit())
        && s.parse::<u32>().is_ok_and(|id| id > 0)
}

fn launch_id_from_spec(spec: &LaunchSpec) -> Option<&str> {
    let LaunchSpec::Uri(uri) = spec else {
        return None;
    };
    let rest = uri
        .strip_prefix("uplay://launch/")
        .or_else(|| uri.strip_prefix("UPLAY://launch/"))?;
    let id = rest.split(['/', '?']).next()?;
    is_numeric_product_id(id).then_some(id)
}

fn installed_launch_id(game: &InstalledGame) -> Option<&str> {
    launch_id_from_spec(&game.launch)
        .or_else(|| is_numeric_product_id(&game.id).then_some(game.id.as_str()))
}

/// Match an Epic Ubisoft title against a scanned Ubisoft Connect prefix report,
/// preferring installed titles (and their `launch_id`) over owned-only entries.
pub(crate) fn match_ubisoft_product_id(report: &ScanReport, candidates: &[&str]) -> Option<String> {
    let exact: Vec<String> = candidates
        .iter()
        .map(|t| normalize_title(t))
        .filter(|t| !t.is_empty())
        .collect();
    if exact.is_empty() {
        return None;
    }
    let stems: Vec<&str> = exact.iter().map(|t| strip_edition_suffix(t)).collect();

    for game in &report.games {
        let title = normalize_title(&game.title);
        if exact.iter().any(|c| c == &title)
            && let Some(id) = installed_launch_id(game)
        {
            return Some(id.to_string());
        }
    }
    for game in &report.games {
        let title = normalize_title(&game.title);
        let stem = strip_edition_suffix(&title);
        if stems.contains(&stem)
            && let Some(id) = installed_launch_id(game)
        {
            return Some(id.to_string());
        }
    }
    for owned in &report.owned {
        let title = normalize_title(&owned.title);
        if exact.iter().any(|c| c == &title) && is_numeric_product_id(&owned.id) {
            return Some(owned.id.clone());
        }
    }
    for owned in &report.owned {
        let title = normalize_title(&owned.title);
        let stem = strip_edition_suffix(&title);
        if stems.contains(&stem) && is_numeric_product_id(&owned.id) {
            return Some(owned.id.clone());
        }
    }
    None
}

impl EpicStore {
    /// Re-fetch a single catalog item on demand and persist it into `library.json`,
    /// allowing pre-upgrade cached records (e.g. Ubisoft titles that previously
    /// dropped `GameID`) to recover new custom attributes without a full library wipe.
    async fn refresh_catalog_record(&self, record: &GameRecord) -> Option<Arc<GameRecord>> {
        let (ns, cat_id) = (record.namespace(), record.catalog_item_id());
        if ns.is_empty() || cat_id.is_empty() {
            return None;
        }
        let session = self.session().await.ok()?;
        let client = self.client().await.ok()?;
        let raw = match client.catalog_item(&session, ns, cat_id).await {
            Ok(Some(raw)) => raw,
            Ok(None) => return None,
            Err(e) => {
                tracing::warn!(
                    "refreshing Epic catalog metadata for {}: {e:#}",
                    record.app_name
                );
                return None;
            }
        };
        let metadata = CatalogMetadata::from_value(raw);
        let mut updated = record.clone();
        if !metadata.title.is_empty() {
            updated.app_title = metadata.title.clone();
        }
        updated.metadata = metadata;
        let _guard = self.list_lock.lock().await;
        let layout = self.layout.clone();
        let replacement = updated.clone();
        if let Ok(Ok(records)) = Self::blocking(move || -> Result<Vec<GameRecord>> {
            let mut records = state::read_library(&layout);
            if let Some(slot) = records
                .iter_mut()
                .find(|r| r.app_name == replacement.app_name)
            {
                *slot = replacement;
            } else {
                records.push(replacement);
            }
            state::write_library(&layout, &records)?;
            Ok(records)
        })
        .await
        {
            self.state.write().recompose_from(records.iter());
        }
        Some(Arc::new(updated))
    }

    /// Resolve an Epic Ubisoft title's Ubisoft Connect product ID across 3 tiers:
    /// 1. Cached Epic catalog metadata (`GameID` or `RegistryPath`).
    /// 2. On-demand single-record catalog refresh when online (upgrades stale
    ///    `library.json` caches that previously stripped `GameID`).
    /// 3. Wine prefix scan via [`irori_launchers_data::ubisoft::scan_prefix`],
    ///    matched by normalized game title.
    pub(crate) async fn resolve_ubisoft_launch(
        &self,
        game: &GameInfo,
        record: &GameRecord,
        wine: Option<&WineLaunch>,
        offline: bool,
    ) -> ResolvedUbisoft {
        let mut additional_command_line = record.additional_command_line().map(str::to_string);
        if let Some(id) = record.ubisoft_game_id() {
            return ResolvedUbisoft {
                game_id: Some(id.to_string()),
                additional_command_line,
            };
        }
        if !offline && let Some(fresh) = self.refresh_catalog_record(record).await {
            additional_command_line = fresh.additional_command_line().map(str::to_string);
            if let Some(id) = fresh.ubisoft_game_id() {
                return ResolvedUbisoft {
                    game_id: Some(id.to_string()),
                    additional_command_line,
                };
            }
        }
        if let Some(wine) = wine {
            let prefix = wine.prefix.clone();
            let title = game.title.clone();
            let app_title = record.app_title.clone();
            let scanned = Self::blocking(move || {
                let pfx = wine_prefix_root(&prefix)?;
                let report = irori_launchers_data::ubisoft::scan_prefix(&pfx);
                match_ubisoft_product_id(&report, &[&title, &app_title])
            })
            .await
            .ok()
            .flatten();
            if scanned.is_some() {
                return ResolvedUbisoft {
                    game_id: scanned,
                    additional_command_line,
                };
            }
        }
        ResolvedUbisoft {
            game_id: None,
            additional_command_line,
        }
    }
}
