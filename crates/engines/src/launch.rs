//! Turning a game file into the command that plays it: pick the engine's
//! installation, link the system's BIOS files where the engine looks, write
//! RetroArch's settings, and expand the manifest's launch template.
//!
//! The result is a plain [`CommandSpec`]; the services layer spawns and
//! tracks it like any other game, so wrappers, playtime, logs and the
//! failed-start sheet all apply.

mod mame_core;
mod scummvm;

pub use scummvm::ScummvmLaunch;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use serde_json::Value;

use crate::bios::BiosIndex;
use crate::discovery::{Installation, Origin};
use crate::host::{Host, Os};
use crate::manifest::{Arg, EngineKind, EngineManifest, Source, WorkingDir};

/// The engine (or the core, or the pinned version) a game needs is not
/// installed. The UI offers to install it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct EngineMissing {
    pub engine: String,
    pub name: String,
    pub core: Option<String>,
    /// The version the game is pinned to, when that is what is missing.
    pub pinned: Option<String>,
}

impl fmt::Display for EngineMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.core, &self.pinned) {
            (Some(core), _) => write!(f, "The {core} core of {} is not installed", self.name),
            (None, Some(v)) => write!(
                f,
                "This game is set to use {} {v}, which is not installed any more",
                self.name
            ),
            (None, None) => write!(f, "{} is not installed", self.name),
        }
    }
}

impl EngineMissing {
    pub fn of(error: &anyhow::Error) -> Option<&EngineMissing> {
        error.downcast_ref()
    }
}

/// The engine a game needs cannot run on this computer, so installing it
/// would not help. The UI explains why instead of offering an install.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct EngineUnavailable {
    pub engine: String,
    pub name: String,
    pub reason: Unavailable,
}

/// Why an engine can't run here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// Irori has no build of it for this computer. `hosts` are the
    /// computers it has builds for (`linux-x86_64`, …).
    NoBuild { hosts: Vec<String> },
    /// The processor lacks features the engine's games use (`avx2`, …).
    Processor { missing: Vec<String> },
}

impl fmt::Display for EngineUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reason {
            Unavailable::NoBuild { hosts } if hosts.is_empty() => {
                write!(f, "Irori can't download {} for this computer", self.name)
            }
            Unavailable::NoBuild { hosts } => write!(
                f,
                "{} is not available for this computer; it runs on {}",
                self.name,
                hosts.join(", ")
            ),
            Unavailable::Processor { missing } => write!(
                f,
                "{} games need a processor with {}, which this one lacks",
                self.name,
                missing.join(", ")
            ),
        }
    }
}

impl EngineUnavailable {
    pub fn of(error: &anyhow::Error) -> Option<&EngineUnavailable> {
        error.downcast_ref()
    }

    /// The error for `manifest` when Irori can't download it for `host`.
    pub fn no_build(manifest: &EngineManifest, host: Host) -> Option<Self> {
        if manifest.downloadable_on(host) {
            return None;
        }
        let mut hosts: Vec<String> = manifest
            .sources
            .iter()
            .filter_map(|s| match s {
                Source::Github { assets, .. }
                | Source::Gitlab { assets, .. }
                | Source::Forgejo { assets, .. }
                | Source::Buildbot { assets, .. }
                | Source::Page { assets, .. } => Some(assets.keys().cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        hosts.sort();
        hosts.dedup();
        Some(Self {
            engine: manifest.id.clone(),
            name: manifest.name.clone(),
            reason: Unavailable::NoBuild { hosts },
        })
    }
}

/// A system's games need BIOS files the user hasn't provided. The UI
/// offers to choose the BIOS folder and shows what is needed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{name} games need a startup file from your console (BIOS): {}", files.join(", "))]
pub struct BiosMissing {
    pub system: String,
    pub name: String,
    /// The file names that would do.
    pub files: Vec<String>,
}

impl BiosMissing {
    pub fn of(error: &anyhow::Error) -> Option<&BiosMissing> {
        error.downcast_ref()
    }

    /// The error for `system` when its required BIOS is missing from
    /// `index`.
    pub fn check(system: &crate::System, index: &BiosIndex) -> Result<(), BiosMissing> {
        let status = crate::bios::status(system, index);
        if status.state != crate::bios::SystemState::Missing {
            return Ok(());
        }
        Err(BiosMissing {
            system: system.id.clone(),
            name: system.name.clone(),
            files: status.files.into_iter().map(|f| f.name).collect(),
        })
    }

    /// The error for `system` when the required BIOS for `manifest` is
    /// missing from `index` (respecting any per-engine
    /// [`crate::BiosLayout::system_bios`]).
    pub fn check_for_engine(
        system: &crate::System,
        manifest: &EngineManifest,
        index: &BiosIndex,
    ) -> Result<(), BiosMissing> {
        let status = crate::bios::status_for_engine(system, manifest, index, None);
        if status.state != crate::bios::SystemState::Missing {
            return Ok(());
        }
        Err(BiosMissing {
            system: system.id.clone(),
            name: system.name.clone(),
            files: status.files.into_iter().map(|f| f.name).collect(),
        })
    }
}

/// Whether Irori manages BIOS files for this launch and should gate startup on
/// [`BiosMissing`].
///
/// External/custom installations (`Origin::Custom`, `Origin::Windows`,
/// `Origin::System`, `Origin::App`, `Origin::Flatpak`), user-added custom
/// manifests, `"Use the emulator's own settings"`, and engines without a
/// managed BIOS directory handle their own BIOS/firmware.
pub fn should_check_bios(
    manifest: &EngineManifest,
    installation: &Installation,
    own_settings: bool,
    os: Os,
) -> bool {
    if own_settings || manifest.custom || installation.origin != Origin::Managed {
        return false;
    }
    manifest.kind == EngineKind::Retroarch || manifest.bios_dir.get(os).is_some()
}

/// The installation to use: the game's pin when set, else the engine's
/// default, else the best one found.
pub fn resolve<'a>(
    manifest: &EngineManifest,
    installs: &'a [Installation],
    pin: Option<&str>,
    preferred: Option<&str>,
) -> Result<&'a Installation, EngineMissing> {
    let missing = |pinned: Option<String>| EngineMissing {
        engine: manifest.id.clone(),
        name: manifest.name.clone(),
        core: None,
        pinned,
    };
    if let Some(pin) = pin.filter(|p| !p.is_empty()) {
        return installs.iter().find(|i| i.id() == pin).ok_or_else(|| {
            missing(Some(
                pin.strip_prefix("managed:").unwrap_or(pin).to_string(),
            ))
        });
    }
    preferred
        .and_then(|p| installs.iter().find(|i| i.id() == p))
        .or_else(|| installs.first())
        .ok_or_else(|| missing(None))
}

/// A game an engine plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFile {
    /// The file to open (a ROM, a disc's `.cue`/`.m3u`, a DOS program) or,
    /// for folder games, the game's folder.
    pub path: PathBuf,
    pub system: String,
    /// Optional ScummVM target metadata for launching directly by target.
    pub scummvm: Option<ScummvmLaunch>,
}

/// Everything [`command`] needs.
pub struct LaunchInput<'a> {
    pub manifest: &'a EngineManifest,
    pub installation: &'a Installation,
    pub game: &'a GameFile,
    /// The libretro core, for RetroArch.
    pub core: Option<&'a str>,
    /// Option values (see [`EngineManifest::option_values`]).
    pub values: &'a BTreeMap<String, Value>,
    pub bios: &'a BiosIndex,
    /// Use the engine's own settings instead of the ones Irori manages.
    pub own_settings: bool,
}

/// Build the command. Blocking: links files and writes settings.
pub fn command(input: &LaunchInput) -> Result<CommandSpec> {
    let LaunchInput {
        manifest,
        installation,
        game,
        core,
        values,
        bios,
        own_settings,
    } = *input;
    let (os, rom_dir) = (Os::current(), scummvm::rom_dir_for(manifest.kind, game));
    let (home, user_home) = (
        crate::dirs::home(&manifest.id),
        dirs::home_dir().unwrap_or_default(),
    );
    let (flatpak_app_root, flatpak_data, flatpak_config) =
        flatpak_sandbox_dirs(installation, &user_home);
    let engine_dir = installation
        .dir
        .clone()
        .or_else(|| installation.program.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let vars = Vars {
        rom: mame_core::content(core, game, &rom_dir, &home)?,
        rom_dir: rom_dir.display().to_string(),
        rom_dir_name: rom_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        home: user_home.display().to_string(),
        engine_home: home.display().to_string(),
        engine_dir: engine_dir.display().to_string(),
        xdg_data: xdg_data(),
        xdg_config: xdg_config(),
        flatpak_data,
        flatpak_config,
    };

    // Folders the Flatpak sandbox must see (read-write and read-only).
    let (mut shared_rw, mut shared_ro) = (vec![rom_dir.clone()], Vec::new());
    let system = crate::systems::get(&game.system)
        .with_context(|| format!("Irori does not know the system {}", game.system))?;
    let (mut args, mut portable_env) = (Vec::<OsString>::new(), BTreeMap::<String, String>::new());
    match manifest.kind {
        EngineKind::Retroarch => {
            let core = core.context("RetroArch needs a core for this system")?;
            let core_path =
                crate::retroarch::core_for(core, installation).ok_or_else(|| EngineMissing {
                    engine: manifest.id.clone(),
                    name: manifest.name.clone(),
                    core: Some(core.to_string()),
                    pinned: None,
                })?;
            let report = if own_settings && crate::retroarch::is_users_own(installation) {
                crate::bios::LinkReport::default()
            } else {
                crate::bios::link_with_layout(
                    system,
                    bios,
                    &crate::dirs::system(),
                    &manifest.bios_layout,
                )?
            };
            args.extend(crate::retroarch::config_args(
                installation,
                values,
                own_settings,
                &home,
                report.linked == 0,
            )?);
            args.extend(["-L".into(), core_path.into_os_string()]);
            let cores = crate::retroarch::cores_dir();
            shared_rw.extend([home.clone(), crate::dirs::system(), cores]);
            shared_ro.extend(report.source_dirs);
        }
        _ => {
            let prepared = crate::portable::prepare(
                manifest,
                installation,
                &engine_dir,
                &home,
                own_settings,
                os,
            )?;
            args.extend(prepared.args);
            portable_env = prepared.env;
            if let Some(dir) = resolve_bios_dir(manifest, installation, os, &vars) {
                let report =
                    crate::bios::link_with_layout(system, bios, &dir, &manifest.bios_layout)?;
                if installation.origin == Origin::Flatpak && report.linked > 0 {
                    if flatpak_app_root
                        .as_deref()
                        .is_none_or(|root| !dir.starts_with(root))
                    {
                        shared_rw.push(dir);
                    }
                    shared_ro.extend(report.source_dirs);
                }
            }
        }
    }

    // An option limited to other hosts doesn't apply here: neither branch of
    // its condition is taken (DeSmuME's full-screen flag exists on Windows
    // only, and its Linux build refuses unknown flags).
    let applicable: BTreeMap<String, Value> = values
        .iter()
        .filter(|(id, _)| {
            manifest.option(id).is_none_or(|o| {
                o.visible_when.hosts.is_empty() || o.visible_when.hosts.contains(&os)
            })
        })
        .map(|(id, v)| (id.clone(), v.clone()))
        .collect();
    expand_args(&manifest.launch.args, &applicable, &vars, &mut args);
    let has_rom = manifest
        .launch
        .args
        .iter()
        .any(|a| matches!(a, Arg::Plain(s) if s.contains("{rom")));
    match manifest.kind {
        EngineKind::Dosbox => {
            let ext = game
                .path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase());
            if ext.as_deref() == Some("conf") {
                let conf_flag = if manifest.id == "dosbox-x" {
                    "-conf"
                } else {
                    "--conf"
                };
                args.extend([conf_flag.into(), game.path.clone().into_os_string()]);
            } else {
                args.push(game.path.clone().into_os_string());
                if flag(values, "exit_on_quit") && !game.path.is_dir() {
                    args.push("-exit".into());
                }
            }
        }
        EngineKind::Scummvm => {
            scummvm::append_args(
                game,
                &rom_dir,
                installation,
                os,
                &vars,
                &mut args,
                &mut shared_rw,
            );
        }
        EngineKind::Mame => {
            let machine = game
                .path
                .file_stem()
                .context("the game file has no name")?
                .to_os_string();
            args.extend(["-rompath".into(), rom_dir.clone().into_os_string(), machine]);
        }
        EngineKind::Retroarch | EngineKind::Standalone => {
            if !has_rom {
                args.push(game.path.clone().into_os_string());
            }
        }
        // The converted program is the game; it takes no game file.
        EngineKind::Relinker => {}
    }

    if manifest.kind == EngineKind::Relinker {
        let out = crate::relink::output(&manifest.id, game);
        if !out.program.is_file() {
            bail!("{} has not converted this game yet", manifest.name);
        }
        let mut spec = CommandSpec::new(&out.program).args(args);
        for (k, v) in &manifest.launch.env {
            spec = spec.env(k.clone(), vars.expand(v));
        }
        spec.cwd = Some(out.dir);
        return Ok(spec);
    }

    let mut spec = match installation.origin {
        Origin::Flatpak => {
            let id = installation
                .flatpak
                .clone()
                .context("the Flatpak has no application id")?;
            anyhow::ensure!(
                crate::flatpak::is_valid_app_id(&id),
                "invalid Flatpak application id: {id}"
            );
            let spec = append_flatpak_filesystems(
                CommandSpec::new("flatpak").arg("run"),
                flatpak_app_root.as_deref(),
                &mut shared_rw,
                &mut shared_ro,
            );
            spec.arg(id).args(args)
        }
        _ => CommandSpec::new(program_of(&installation.program)?).args(args),
    };
    for (k, v) in portable_env {
        spec = spec.env(k, v);
    }
    for (k, v) in &manifest.launch.env {
        spec = spec.env(k.clone(), vars.expand(v));
    }
    std::fs::create_dir_all(&home).with_context(|| format!("creating {}", home.display()))?;
    spec.cwd = Some(working_dir(manifest, installation, game, rom_dir));
    Ok(spec)
}

/// The folder the engine starts in ([`WorkingDir`]).
fn working_dir(
    manifest: &EngineManifest,
    installation: &Installation,
    game: &GameFile,
    rom_dir: PathBuf,
) -> PathBuf {
    match (manifest.launch.working_dir, installation.program.parent()) {
        (WorkingDir::Program, Some(dir)) if dir.is_dir() => dir.to_path_buf(),
        _ => scummvm::launch_cwd(manifest.kind, game, rom_dir),
    }
}

/// `$XDG_DATA_HOME`, else `~/.local/share`.
pub(crate) fn xdg_data() -> String {
    std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_default()
                .join(".local/share")
                .display()
                .to_string()
        })
}

/// `$XDG_CONFIG_HOME`, else `~/.config`.
pub(crate) fn xdg_config() -> String {
    std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_default()
                .join(".config")
                .display()
                .to_string()
        })
}

/// Sandbox data and config folders (`~/.var/app/<app_id>/{data,config}`) for
/// a Flatpak installation, plus the app root directory.
pub(crate) fn flatpak_sandbox_dirs(
    installation: &Installation,
    home: &Path,
) -> (Option<PathBuf>, String, String) {
    if installation.origin != Origin::Flatpak {
        return (None, String::new(), String::new());
    }
    let Some(id) = installation
        .flatpak
        .as_deref()
        .filter(|id| crate::flatpak::is_valid_app_id(id))
    else {
        return (None, String::new(), String::new());
    };
    if home.as_os_str().is_empty() {
        return (None, String::new(), String::new());
    }
    let app_root = home.join(".var/app").join(id);
    let data = app_root.join("data").display().to_string();
    let config = app_root.join("config").display().to_string();
    (Some(app_root), data, config)
}

/// Resolve the BIOS directory to link into for `manifest` and `installation`.
///
/// For Flatpak installs, uses [`EngineManifest::flatpak_bios_dir`] when set,
/// otherwise remaps Linux XDG host paths (`{xdg_data}`, `{xdg_config}`,
/// `{home}/.local/share`, `{home}/.config`) into `~/.var/app/<app_id>/...`.
pub(crate) fn resolve_bios_dir(
    manifest: &EngineManifest,
    installation: &Installation,
    os: Os,
    vars: &Vars,
) -> Option<PathBuf> {
    let expanded = if installation.origin == Origin::Flatpak {
        if vars.flatpak_data.is_empty() {
            return None;
        }
        if let Some(template) = manifest.flatpak_bios_dir.as_deref() {
            vars.expand(template)
        } else {
            let template = manifest.bios_dir.get(os).as_deref()?;
            if template.contains("{engine_dir}") {
                return None;
            }
            vars.expand(&remap_flatpak_bios_template(template))
        }
    } else {
        let template = manifest.bios_dir.get(os).as_deref()?;
        if !matches!(
            installation.origin,
            Origin::Managed | Origin::ExternalPortable
        ) && template.contains("{engine_dir}")
        {
            return None;
        }
        vars.expand(template)
    };
    let dir = PathBuf::from(expanded);
    (!dir.as_os_str().is_empty()).then_some(dir)
}

fn remap_flatpak_bios_template(template: &str) -> String {
    let remapped = if let Some(rest) = template.strip_prefix("{home}/.local/share")
        && (rest.is_empty() || rest.starts_with('/'))
    {
        format!("{{flatpak_data}}{rest}")
    } else if let Some(rest) = template.strip_prefix("{home}/.config")
        && (rest.is_empty() || rest.starts_with('/'))
    {
        format!("{{flatpak_config}}{rest}")
    } else {
        template.to_string()
    };
    remapped
        .replace("{xdg_data}", "{flatpak_data}")
        .replace("{xdg_config}", "{flatpak_config}")
}

/// Attach minimal, non-overlapping `--filesystem` flags for a Flatpak launch:
/// skips empty paths and paths already inside `~/.var/app/<app_id>`, emits RW
/// grants first, and drops RO grants already covered by an RW grant.
pub(crate) fn append_flatpak_filesystems(
    mut spec: CommandSpec,
    app_root: Option<&Path>,
    shared_rw: &mut Vec<PathBuf>,
    shared_ro: &mut Vec<PathBuf>,
) -> CommandSpec {
    let in_sandbox = |d: &Path| app_root.is_some_and(|root| d.starts_with(root));
    shared_rw.retain(|d| !d.as_os_str().is_empty() && !in_sandbox(d));
    shared_rw.sort();
    shared_rw.dedup();

    let rw_canon: Vec<PathBuf> = shared_rw
        .iter()
        .map(|d| std::fs::canonicalize(d).unwrap_or_else(|_| d.clone()))
        .collect();

    shared_ro.retain(|d| {
        if d.as_os_str().is_empty() || in_sandbox(d) {
            return false;
        }
        let canon = std::fs::canonicalize(d).unwrap_or_else(|_| d.clone());
        !shared_rw.iter().any(|rw| d.starts_with(rw))
            && !rw_canon.iter().any(|rw| canon.starts_with(rw))
    });
    shared_ro.sort();
    shared_ro.dedup();

    for dir in shared_rw.iter() {
        spec = spec.arg(format!("--filesystem={}", dir.display()));
    }
    for dir in shared_ro.iter() {
        spec = spec.arg(format!("--filesystem={}:ro", dir.display()));
    }
    spec
}

/// The executable of `program`: itself, or the binary of an app bundle.
pub(crate) fn program_of(program: &Path) -> Result<PathBuf> {
    if program.extension().is_some_and(|e| e == "app") {
        if cfg!(target_os = "macos") {
            return irori_core::platform::bundle_executable(program);
        }
        bail!("{} is a macOS app", program.display());
    }
    Ok(program.to_path_buf())
}

fn flag(values: &BTreeMap<String, Value>, id: &str) -> bool {
    values.get(id).and_then(Value::as_bool).unwrap_or(false)
}

pub(crate) struct Vars {
    pub(crate) rom: String,
    pub(crate) rom_dir: String,
    /// The game folder's own name: a PS Vita game's title id, which Vita3K
    /// runs an installed game by.
    pub(crate) rom_dir_name: String,
    pub(crate) home: String,
    pub(crate) engine_home: String,
    pub(crate) engine_dir: String,
    pub(crate) xdg_data: String,
    pub(crate) xdg_config: String,
    pub(crate) flatpak_data: String,
    pub(crate) flatpak_config: String,
}

impl Vars {
    pub(crate) fn expand(&self, s: &str) -> String {
        s.replace("{rom_dir_name}", &self.rom_dir_name)
            .replace("{rom_dir}", &self.rom_dir)
            .replace("{rom}", &self.rom)
            .replace("{engine_home}", &self.engine_home)
            .replace("{engine_dir}", &self.engine_dir)
            .replace("{flatpak_data}", &self.flatpak_data)
            .replace("{flatpak_config}", &self.flatpak_config)
            .replace("{xdg_data}", &self.xdg_data)
            .replace("{xdg_config}", &self.xdg_config)
            .replace("{home}", &self.home)
    }
}

fn expand_args(
    template: &[Arg],
    values: &BTreeMap<String, Value>,
    vars: &Vars,
    out: &mut Vec<OsString>,
) {
    for arg in template {
        match arg {
            Arg::Plain(s) => {
                let mut text = vars.expand(s);
                for (id, value) in values {
                    let key = format!("{{opt.{id}}}");
                    if text.contains(&key) {
                        let v = match value {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        text = text.replace(&key, &v);
                    }
                }
                out.push(text.into());
            }
            Arg::When { when, args } if flag(values, when) => expand_args(args, values, vars, out),
            Arg::Unless { unless, args }
                if values.contains_key(unless) && !flag(values, unless) =>
            {
                expand_args(args, values, vars, out)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
