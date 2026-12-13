//! Engine manifests: what an engine is, where it comes from on each OS, how
//! it starts a game and which options it offers. Manifests are data
//! (`assets/engines/<id>.json`, built in) plus optional user overrides in
//! `<config>/engines/<id>.json`, merged key by key over the built-in one.
//!
//! The launch template is a list of arguments. A plain string is one
//! argument after placeholder expansion (`{rom}`, `{rom_dir}`, `{opt.<id>}`);
//! `{"if": "<option>", "args": [...]}` adds its arguments only while a toggle
//! option is on (`"unless"` while it is off). Nothing else is evaluated: a
//! manifest cannot run code.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::host::{Host, Os};
use crate::portable::PortableLayout;
use crate::systems::BiosSpec;

/// How an engine is driven beyond its launch template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    /// One program that takes the game file on its command line.
    #[default]
    Standalone,
    /// RetroArch: a front end that loads one libretro core per system.
    Retroarch,
    /// DOSBox: mounts the game folder and runs its program.
    Dosbox,
    /// ScummVM: detects the game in its folder.
    Scummvm,
    /// MAME: runs a machine by its short name from a ROM folder.
    Mame,
    /// A converter (AnyPS5's relinker): turns the game into a program of
    /// this computer once, which then runs on its own.
    Relinker,
}

/// One way to get or find an engine, in priority order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Source {
    /// Releases on GitHub; `assets` maps a host key (`linux-x86_64`,
    /// `macos-aarch64`, `windows-x86_64`) to a regex matching the asset name.
    #[serde(rename_all = "camelCase")]
    Github {
        repo: String,
        assets: BTreeMap<String, String>,
        /// Regex of an asset holding SHA-256 sums, when the project
        /// publishes one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checksums: Option<String>,
        /// More assets of the same release a host needs (a program's
        /// runtime libraries), by host key. They unpack into the same
        /// folder; a release missing one is skipped.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        extra_assets: BTreeMap<String, Vec<String>>,
    },
    /// The libretro buildbot: versions are the folders of `index` matching
    /// `version_pattern`; `assets` maps a host key to a path template under
    /// `index` with `{version}`.
    #[serde(rename_all = "camelCase")]
    Buildbot {
        index: String,
        version_pattern: String,
        assets: BTreeMap<String, String>,
    },
    /// A download page: `assets` maps a host key to a regex finding the
    /// download link in the page, with a `version` group.
    Page {
        url: String,
        assets: BTreeMap<String, String>,
        /// Prefix for links that are relative to the site.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    /// A Flatpak application on Linux (detected if installed, and installable
    /// from Flathub when no managed build exists for the host).
    Flatpak { id: String },
    /// Program names searched on `PATH`.
    Path { names: Vec<String> },
    /// A macOS app bundle in `/Applications` or `~/Applications`.
    MacApp { bundle: String },
    /// Known Windows install locations (`%VAR%` expanded).
    Windows { paths: Vec<String> },
}

impl Source {
    /// Whether Irori downloads and manages this source.
    pub fn is_managed(&self) -> bool {
        matches!(
            self,
            Source::Github { .. } | Source::Buildbot { .. } | Source::Page { .. }
        )
    }

    /// The host-specific asset pattern of a managed source.
    pub fn asset_for(&self, host: Host) -> Option<&str> {
        let assets = match self {
            Source::Github { assets, .. }
            | Source::Buildbot { assets, .. }
            | Source::Page { assets, .. } => assets,
            _ => return None,
        };
        assets.get(&host.key()).map(String::as_str)
    }

    /// Patterns of the further assets `host` needs beside the main one.
    pub fn extras_for(&self, host: Host) -> &[String] {
        match self {
            Source::Github { extra_assets, .. } => extra_assets
                .get(&host.key())
                .map(Vec::as_slice)
                .unwrap_or_default(),
            _ => &[],
        }
    }
}

/// One element of a launch template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Arg {
    Plain(String),
    When {
        #[serde(rename = "if")]
        when: String,
        args: Vec<Arg>,
    },
    Unless {
        unless: String,
        args: Vec<Arg>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchTemplate {
    pub args: Vec<Arg>,
    /// Extra environment variables (placeholders expanded).
    pub env: BTreeMap<String, String>,
}

/// The kind of an engine option, mapped onto the settings form's kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    Toggle,
    Choice,
    Text,
}

/// When an option is shown. The only visibility rule an option has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visibility {
    /// Hosts (`linux`, `macos`, `windows`) the option applies on; empty for all.
    pub hosts: Vec<Os>,
    /// Shown only while this other option has this value.
    pub option: Option<String>,
    pub is: Option<Value>,
}

impl Visibility {
    /// Whether the option shows on `os` with the other options at `values`.
    pub fn visible(&self, os: Os, values: &BTreeMap<String, Value>) -> bool {
        if !self.hosts.is_empty() && !self.hosts.contains(&os) {
            return false;
        }
        match (&self.option, &self.is) {
            (Some(option), Some(is)) => values.get(option) == Some(is),
            _ => true,
        }
    }
}

/// One engine option. Its label and help are translation keys derived from
/// its id (`manage.engines.option.<id>.label` / `.help`), shared by every
/// engine offering the same option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineOption {
    pub id: String,
    pub kind: OptionKind,
    pub default: Value,
    #[serde(default)]
    pub advanced: bool,
    /// Allowed values of a choice option; `""` means "the engine's default".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default)]
    pub visible_when: Visibility,
}

/// A libretro core offered through RetroArch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Core {
    pub id: String,
    pub name: String,
    pub license: String,
    pub systems: Vec<String>,
}

/// Program names to look for in a managed install, per OS. A name may end in
/// `.app` (a bundle) or contain one `*`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerOs<T> {
    pub linux: T,
    pub macos: T,
    pub windows: T,
}

impl<T> PerOs<T> {
    pub fn get(&self, os: Os) -> &T {
        match os {
            Os::Linux => &self.linux,
            Os::Macos => &self.macos,
            Os::Windows => &self.windows,
        }
    }
}

/// How an engine arranges BIOS files inside its `biosDir` compared to
/// `systems.json`'s default (RetroArch) layout.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BiosLayout {
    /// Ignore `BiosFile::subdir` declared on the system (those subdirs are
    /// usually RetroArch core conventions such as `"dc"` for `naomi`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_system_subdir: bool,
    /// Relative subdirectory inside `biosDir` for a given system id (for
    /// example `"segacd": "Mega CD"`). Overrides the system file's `subdir`
    /// for that system; an empty string places files at the `biosDir` root.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub system_subdirs: BTreeMap<String, String>,
    /// Rename expected BIOS filenames for this engine: maps a canonical
    /// `BiosFile::name` (matched ASCII case-insensitively) to the relative
    /// path (`"bios.us.rom"` or `"Mega CD/bios.us.rom"`) this engine expects.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_names: BTreeMap<String, String>,
    /// Per-system BIOS spec override when an engine expects a different BIOS
    /// rule or file list than `System::bios`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub system_bios: BTreeMap<String, BiosSpec>,
}

impl BiosLayout {
    pub fn is_default(&self) -> bool {
        !self.ignore_system_subdir
            && self.system_subdirs.is_empty()
            && self.file_names.is_empty()
            && self.system_bios.is_empty()
    }

    /// Look up an engine-specific target filename for `canonical_name`
    /// (exact match first, then ASCII case-insensitive).
    pub fn file_name_for(&self, canonical_name: &str) -> Option<&str> {
        self.file_names
            .get(canonical_name)
            .or_else(|| {
                self.file_names
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(canonical_name))
                    .map(|(_, v)| v)
            })
            .map(String::as_str)
    }
}

/// Whether `rel` is a safe non-empty relative path containing only normal
/// path components (no leading `/`, no `..`, no `.`, no Windows backslashes).
pub(crate) fn is_safe_relative_path(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\\') {
        return false;
    }
    let path = Path::new(rel);
    !path.is_absolute()
        && path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Everything Irori knows about one engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineManifest {
    pub id: String,
    pub name: String,
    /// SPDX id or a short description of the licence.
    pub license: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub kind: EngineKind,
    /// Systems the engine plays (ids from the systems catalog).
    pub systems: Vec<String>,
    pub sources: Vec<Source>,
    #[serde(default)]
    pub binaries: PerOs<Vec<String>>,
    #[serde(default)]
    pub launch: LaunchTemplate,
    #[serde(default)]
    pub options: Vec<EngineOption>,
    /// Where the engine looks for BIOS files, per OS (placeholders
    /// expanded). Irori links the user's files there before a launch.
    /// Engines configured by Irori (RetroArch) have none.
    #[serde(default)]
    pub bios_dir: PerOs<Option<String>>,
    /// Where a Flatpak installation of this engine looks for BIOS files
    /// inside its sandbox (`{flatpak_data}`, `{flatpak_config}`, `{home}`).
    /// When omitted, `biosDir.linux` XDG paths are automatically remapped
    /// into `~/.var/app/<app_id>/{data,config}` for Flatpak launches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatpak_bios_dir: Option<String>,
    /// Per-engine BIOS layout overrides (ignoring RetroArch subdirs,
    /// per-system subdirs, filename remapping, or per-system BIOS specs).
    #[serde(default, skip_serializing_if = "BiosLayout::is_default")]
    pub bios_layout: BiosLayout,
    /// A file whose presence beside the program makes the engine keep its
    /// settings in its own folder, per OS.
    #[serde(default)]
    pub portable_marker: PerOs<Option<String>>,
    /// How managed installations isolate persistent user data in
    /// `<data>/engines/home/<id>/` across upgrades and removals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portable_layout: Option<PortableLayout>,
    /// The key or buttons that leave a game, shown once per engine.
    #[serde(default)]
    pub exit_hotkey: String,
    /// The engine is experimental: shown with a warning, never recommended.
    #[serde(default)]
    pub experimental: bool,
    /// The engine is closed-source (proprietary / freeware binaries without
    /// open source code). Shown with a clear indicator in the UI.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed_source: bool,
    /// x86-64 processor features the engine's games use without checking
    /// (`avx2`, `bmi2`, …). A game doesn't start on a processor lacking one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cpu_features: Vec<String>,
    /// Libretro cores (RetroArch only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cores: Vec<Core>,
    /// The user added this emulator on the Emulators page ([`crate::custom`]):
    /// Irori wrote its file and may change or remove it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom: bool,
}

impl EngineManifest {
    /// Parse a manifest and check the parts serde cannot.
    pub fn parse(json: &str) -> Result<Self> {
        let manifest: Self =
            irori_core::json_store::from_str(json).context("invalid engine manifest")?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            bail!(
                "engine id {:?} must be lower-case letters, digits and dashes",
                self.id
            );
        }
        let ids: Vec<&str> = self.options.iter().map(|o| o.id.as_str()).collect();
        for option in &self.options {
            if option.kind == OptionKind::Choice && option.choices.is_empty() {
                bail!("{}: choice option {} has no choices", self.id, option.id);
            }
            if let Some(other) = &option.visible_when.option
                && !ids.contains(&other.as_str())
            {
                bail!(
                    "{}: option {} depends on unknown option {other}",
                    self.id,
                    option.id
                );
            }
        }
        fn check(args: &[Arg], ids: &[&str], engine: &str) -> Result<()> {
            for arg in args {
                match arg {
                    Arg::Plain(_) => {}
                    Arg::When { when: id, args } | Arg::Unless { unless: id, args } => {
                        if !ids.contains(&id.as_str()) {
                            bail!("{engine}: launch template uses unknown option {id}");
                        }
                        check(args, ids, engine)?;
                    }
                }
            }
            Ok(())
        }
        check(&self.launch.args, &ids, &self.id)?;
        for source in &self.sources {
            let patterns: Vec<&String> = match source {
                Source::Github {
                    assets,
                    extra_assets,
                    ..
                } => assets
                    .values()
                    .chain(extra_assets.values().flatten())
                    .collect(),
                Source::Page { assets, .. } => assets.values().collect(),
                Source::Buildbot {
                    version_pattern, ..
                } => vec![version_pattern],
                _ => Vec::new(),
            };
            for pattern in patterns {
                regex::Regex::new(pattern)
                    .with_context(|| format!("{}: bad pattern {pattern}", self.id))?;
            }
        }
        for (sys, sub) in &self.bios_layout.system_subdirs {
            if !sub.is_empty() && !is_safe_relative_path(sub) {
                bail!(
                    "{}: biosLayout.systemSubdirs[{sys:?}] has unsafe path {sub:?}",
                    self.id
                );
            }
        }
        for (src, dst) in &self.bios_layout.file_names {
            if !is_safe_relative_path(dst) {
                bail!(
                    "{}: biosLayout.fileNames[{src:?}] has unsafe path {dst:?}",
                    self.id
                );
            }
        }
        for (sys, spec) in &self.bios_layout.system_bios {
            for file in &spec.files {
                if file.pattern.is_none() && !is_safe_relative_path(&file.name) {
                    bail!(
                        "{}: biosLayout.systemBios[{sys:?}] file {:?} has unsafe name",
                        self.id,
                        file.name
                    );
                }
                if let Some(sub) = file.subdir.as_deref()
                    && !sub.is_empty()
                    && !is_safe_relative_path(sub)
                {
                    bail!(
                        "{}: biosLayout.systemBios[{sys:?}] file {:?} has unsafe subdir {sub:?}",
                        self.id,
                        file.name
                    );
                }
                if let Some(pattern) = file.pattern.as_deref() {
                    regex::Regex::new(pattern).with_context(|| {
                        format!(
                            "{}: biosLayout.systemBios[{sys:?}] bad pattern {pattern}",
                            self.id
                        )
                    })?;
                }
            }
        }
        if let Some(layout) = &self.portable_layout {
            layout.validate(&self.id)?;
        }
        Ok(())
    }

    pub fn option(&self, id: &str) -> Option<&EngineOption> {
        self.options.iter().find(|o| o.id == id)
    }

    /// Option values with defaults filled in for options not in `set`.
    pub fn option_values(&self, set: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
        self.options
            .iter()
            .map(|o| {
                let value = set
                    .get(&o.id)
                    .filter(|v| o.accepts(v))
                    .cloned()
                    .unwrap_or_else(|| o.default.clone());
                (o.id.clone(), value)
            })
            .collect()
    }

    /// Cores that play `system`, in manifest order (the first is the default).
    pub fn cores_for(&self, system: &str) -> Vec<&Core> {
        self.cores
            .iter()
            .filter(|c| c.systems.iter().any(|s| s == system))
            .collect()
    }

    pub fn core(&self, id: &str) -> Option<&Core> {
        self.cores.iter().find(|c| c.id == id)
    }

    /// Whether Irori can download this engine for `host`.
    pub fn downloadable_on(&self, host: Host) -> bool {
        self.sources.iter().any(|s| s.asset_for(host).is_some())
    }

    /// The primary Flatpak application ID declared by this manifest, if any.
    pub fn flatpak_id(&self) -> Option<&str> {
        self.sources.iter().find_map(|s| match s {
            Source::Flatpak { id } => Some(id.as_str()),
            _ => None,
        })
    }

    /// Whether Irori can install this engine from Flathub on `host` when
    /// `has_flatpak` is true and no direct portable download is available.
    pub fn installable_via_flatpak(&self, host: Host, has_flatpak: bool) -> bool {
        host.os == Os::Linux
            && has_flatpak
            && !self.downloadable_on(host)
            && self.flatpak_id().is_some()
    }

    /// Whether Irori can install this engine in one click on `host`
    /// (via a managed download or Flathub when `has_flatpak` is true).
    pub fn installable_on(&self, host: Host, has_flatpak: bool) -> bool {
        self.downloadable_on(host) || self.installable_via_flatpak(host, has_flatpak)
    }

    /// Whether this engine is closed-source: either marked explicitly via
    /// `closedSource: true` or declared with a closed-source license string
    /// (`"Freeware"`, `"Proprietary"`, `"Closed-source"`).
    pub fn is_closed_source(&self) -> bool {
        self.closed_source
            || self.license.eq_ignore_ascii_case("freeware")
            || self.license.eq_ignore_ascii_case("proprietary")
            || self.license.eq_ignore_ascii_case("closed-source")
    }

    /// Systems for which this engine is the recommended default on the
    /// current host.
    pub fn recommended_systems(&self) -> Vec<&'static crate::System> {
        self.recommended_systems_for(Host::current(), crate::flatpak::is_available())
    }

    /// Deterministic host-aware version of [`EngineManifest::recommended_systems`].
    pub fn recommended_systems_for(
        &self,
        host: Host,
        has_flatpak: bool,
    ) -> Vec<&'static crate::System> {
        crate::systems::all()
            .iter()
            .filter(|s| {
                s.recommended_engine_for(host, has_flatpak)
                    .is_some_and(|r| r.engine == self.id)
            })
            .collect()
    }
}

impl EngineOption {
    /// Whether `value` is of the option's kind (and an allowed choice).
    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            OptionKind::Toggle => value.is_boolean(),
            OptionKind::Text => value.is_string(),
            OptionKind::Choice => value
                .as_str()
                .is_some_and(|v| self.choices.iter().any(|c| c == v)),
        }
    }
}

/// Merge `patch` into `base` key by key (RFC 7396): objects merge, `null`
/// removes a key, anything else replaces.
pub fn merge_patch(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                if value.is_null() {
                    base.remove(key);
                } else {
                    merge_patch(base.entry(key.clone()).or_insert(Value::Null), value);
                }
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

#[cfg(test)]
mod tests;
