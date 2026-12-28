//! Pure GOG redistributable manifest and prefix setup command planning helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use irori_core::cmd_spec::split_windows_args;

use crate::api;
use crate::build;
use crate::installed::InstalledRecord;
use crate::manifest::{self, language_name};
use crate::wine::to_windows_path;

/// Script interpreter id, always required.
pub const ISI: &str = "ISI";

/// A redistributable of GOG's dependency repository.
pub type RedistDepot = irori_gog_api::content::DependencyDepot;

/// What is downloaded of the redistributables (`.irori-redist.json`).
/// Earlier versions' gogdl file (`.gogdl-redist-manifest`) reads as one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RedistRecord {
    #[serde(deserialize_with = "de_id")]
    pub build_id: String,
    pub depots: Vec<RedistDepot>,
    #[serde(alias = "HGLInstalled")]
    pub installed: Vec<String>,
}

fn de_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(api::id_string(&Value::deserialize(d)?))
}

impl RedistRecord {
    pub fn depot(&self, id: &str) -> Option<&RedistDepot> {
        self.depots.iter().find(|d| d.dependency_id == id)
    }
}

/// `ISI` plus every dependency of the build records in `builds_dir`.
pub fn required_redist_list(builds_dir: &Path) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    out.insert(ISI.into());
    for r in build::read_all(builds_dir) {
        out.extend(r.dependencies());
    }
    out.into_iter().collect()
}

/// Ids whose installers are not downloaded yet (only Galaxy-hosted ones count).
pub fn missing_redist(record: &RedistRecord, wanted: &[String]) -> Vec<String> {
    wanted
        .iter()
        .filter(|id| {
            record.depot(id).is_some_and(RedistDepot::is_global) && !record.installed.contains(id)
        })
        .cloned()
        .collect()
}

/// Command line of a redistributable installer.
pub fn redist_command(redist_dir: &Path, depot: &RedistDepot) -> Option<(String, Vec<String>)> {
    if depot.executable.path.is_empty() {
        return None;
    }
    let exe = redist_dir
        .join(&depot.executable.path)
        .to_string_lossy()
        .into_owned();
    let args = split_windows_args(&depot.executable.arguments);
    if depot.dependency_id == "PHYSXLEGACY" {
        let mut a = vec!["/i".to_string(), exe];
        a.extend(args);
        a.push("/qb".into());
        Some(("msiexec".into(), a))
    } else {
        Some((exe, args))
    }
}

/// One Windows command of a game's setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupCommand {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

/// Inputs of [`setup_commands`].
pub struct SetupInputs<'a> {
    pub manifest: &'a Value,
    pub rec: &'a InstalledRecord,
    pub support_dir: &'a Path,
    pub redist_dir: &'a Path,
}

/// The setup executables of a game, from its build meta (v1 support
/// commands, v2 ScriptInterpreter or per-product temp executables).
pub fn setup_commands(i: &SetupInputs<'_>) -> Vec<SetupCommand> {
    let m = i.manifest;
    let rec = i.rec;
    let deps = manifest::manifest_dependencies(m);
    let scummvm = deps.iter().any(|d| d.eq_ignore_ascii_case("scummvm"));
    let win = |p: &Path| {
        if scummvm {
            p.to_string_lossy().into_owned()
        } else {
            to_windows_path(p)
        }
    };
    let game_dir = win(&rec.path());
    let support_win = win(i.support_dir);
    let install_lang = rec
        .language
        .clone()
        .filter(|l| !l.is_empty() && l != "undefined");
    let lang_name = install_lang.as_deref().and_then(language_name);
    let lang_code = install_lang.clone().unwrap_or_else(|| "en-US".into());
    let build_id = rec.build_id().unwrap_or_default().to_string();
    let relevant = |pid: &str| pid == rec.app_name || rec.installed_dlcs.iter().any(|d| d == pid);
    let tail = [
        "/nodesktopshorctut".to_string(),
        "/nodesktopshortcut".to_string(),
    ];
    let mut out = Vec::new();

    if m.get("version").and_then(Value::as_u64) == Some(1) {
        if !i.support_dir.is_dir() {
            return out;
        }
        let l = lang_name
            .map(str::to_string)
            .or(install_lang.clone())
            .unwrap_or_else(|| "English".into())
            .to_lowercase();
        let wanted_code = irori_gog_api::languages::code(&lang_code).unwrap_or(&lang_code);
        for cmd in m
            .pointer("/product/support_commands")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let langs: Vec<&str> = cmd
                .get("languages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if !langs.iter().any(|lang| {
                irori_gog_api::languages::matches(lang, wanted_code)
                    || lang.eq_ignore_ascii_case(wanted_code)
            }) {
                continue;
            }
            let game_id = cmd.get("gameID").map(api::id_string).unwrap_or_default();
            let Some(exe) = cmd
                .get("executable")
                .and_then(Value::as_str)
                .map(|s| s.trim_start_matches(['/', '\\']))
                .and_then(|s| irori_depot::path::normalize(s).ok())
            else {
                continue;
            };
            let mut args = vec![
                "/VERYSILENT".into(),
                format!("/DIR={game_dir}"),
                format!("/Language={l}"),
                format!("/LANG={l}"),
                format!(
                    "/ProductId={}",
                    if game_id.is_empty() {
                        &rec.app_name
                    } else {
                        &game_id
                    }
                ),
                "/galaxyclient".into(),
                format!(
                    "/buildId={}",
                    m.pointer("/product/timestamp")
                        .map(api::id_string)
                        .unwrap_or_default()
                ),
                format!("/versionName={}", rec.version),
            ];
            args.extend(tail.iter().cloned());
            out.push(SetupCommand {
                exe: irori_depot::path::join(&i.support_dir.join(&game_id), &exe),
                args,
            });
        }
        return out;
    }

    let products = m
        .get("products")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if m.get("scriptInterpreter")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        if !i.support_dir.is_dir() {
            return out;
        }
        let isi = i
            .redist_dir
            .join("__redist")
            .join("ISI")
            .join("scriptinterpreter.exe");
        let l = lang_name.unwrap_or("English");
        for p in &products {
            let pid = p.get("productId").map(api::id_string).unwrap_or_default();
            if !relevant(&pid) {
                continue;
            }
            let mut args = vec![
                "/VERYSILENT".into(),
                format!("/DIR={game_dir}"),
                format!("/Language={l}"),
                format!("/LANG={l}"),
                format!("/ProductId={pid}"),
                "/galaxyclient".into(),
                format!("/buildId={build_id}"),
                format!("/versionName={}", rec.version),
                format!("/lang-code={lang_code}"),
                format!("/supportDir={support_win}"),
            ];
            args.extend(tail.iter().cloned());
            out.push(SetupCommand {
                exe: isi.clone(),
                args,
            });
        }
    } else {
        let l = lang_name.unwrap_or("English").to_lowercase();
        for p in &products {
            let pid = p.get("productId").map(api::id_string).unwrap_or_default();
            let exe = p
                .get("temp_executable")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !relevant(&pid) || exe.is_empty() {
                continue;
            }
            let mut args = vec![
                "/VERYSILENT".into(),
                format!("/DIR={game_dir}"),
                format!("/Language={l}"),
                format!("/LANG={l}"),
                format!("/lang-code={lang_code}"),
                format!("/ProductId={pid}"),
                "/galaxyclient".into(),
                format!("/buildId={build_id}"),
                format!("/versionName={}", rec.version),
            ];
            args.extend(tail.iter().cloned());
            out.push(SetupCommand {
                exe: i.support_dir.join(&pid).join(exe),
                args,
            });
        }
    }
    out
}

/// What has been set up in one prefix.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrefixSetup {
    /// `app → "<build>|<install path>"` of the last completed game setup.
    pub games: BTreeMap<String, String>,
    /// Redistributables installed into the prefix.
    pub redist: BTreeSet<String>,
    /// GalaxyCommunication service registered.
    pub comet: bool,
}

/// Key that changes whenever a game's setup must run again.
pub fn setup_key(rec: &InstalledRecord) -> String {
    format!(
        "{}|{}",
        rec.build_id().unwrap_or(&rec.version),
        rec.install_path
    )
}
