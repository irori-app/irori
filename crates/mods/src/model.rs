//! What `mods.json` holds: a game's mods in load order and how they apply.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A named mod setup profile (enabled set, load order, plugin order, and per-file exclusions).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub enabled: Vec<String>,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub disabled_files: BTreeMap<String, Vec<String>>,
    /// Bethesda plugin load order isolated to this profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_order: Vec<String>,
}

/// A game's mods. Order is load order: a mod later in the list wins a file
/// that several mods provide.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModList {
    #[serde(default, skip_serializing_if = "crate::groups::Groups::is_empty")]
    pub groups: crate::groups::Groups,
    #[serde(default)]
    pub method: DeployMethod,
    #[serde(default)]
    pub mods: Vec<ModEntry>,
    /// The Thunderstore community the user chose for this game, when the
    /// detected one is wrong or missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thunderstore_community: Option<String>,
    /// The Nexus Mods game (`skyrimspecialedition`) the user chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nexus_domain: Option<String>,
    /// The GameBanana game id the user or lookup chose for this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamebanana_game_id: Option<u64>,
    /// Active profile id (`None` uses the implicit default state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    /// Saved profiles for quick switching / export / import.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<ModProfile>,
    /// Relative paths excluded from deployment per mod id (lowercase `/`-normalized).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub disabled_files: BTreeMap<String, Vec<String>>,
    /// Bethesda plugin load order set by LOOT. Empty: plugins load in the
    /// mods' order. Which mod overwrites whose files is `mods` alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_order: Vec<String>,
    /// Linux opt-in: create sibling lowercase case-alias symlinks beside
    /// deployed mod folders and remove them automatically on undeploy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub case_alias_symlinks: bool,
    /// External modding tools configured to run in this game's prefix while
    /// mods are deployed (e.g. Pandora, PGPatcher, DynDOLOD, xEdit, BodySlide).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ModTool>,
    /// Explicit mod loader selection for Unity games (`Off`, `BepInEx`, or
    /// `MelonLoader`). `None` preserves automatic detection from enabled mods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unity_loader: Option<UnityModLoader>,
}

impl ModList {
    pub fn get(&self, id: &str) -> Option<&ModEntry> {
        self.mods.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ModEntry> {
        self.mods.iter_mut().find(|m| m.id == id)
    }

    /// The installed mod that came from the same place as `source`: that very
    /// file, else any version of the mod (not one of its additional files).
    pub fn find_source(&self, source: &ModSource) -> Option<&ModEntry> {
        let key = source.key()?;
        self.mods.iter().find(|m| m.source == *source).or_else(|| {
            self.mods
                .iter()
                .find(|m| !m.addon && m.source.key().as_ref() == Some(&key))
        })
    }

    /// The installed mod that installing `entry` replaces. An additional
    /// file only replaces itself, never the mod it belongs to.
    pub fn replaced_by(&self, entry: &ModEntry) -> Option<&ModEntry> {
        if entry.addon {
            self.mods.iter().find(|m| m.source == entry.source)
        } else {
            self.find_source(&entry.source)
        }
    }

    pub fn any_enabled(&self) -> bool {
        self.mods.iter().any(|m| m.enabled)
    }

    /// Put the mods in the order of `ids`. Ids it doesn't name keep their
    /// relative order after the named ones; unknown ids are ignored.
    pub fn reorder(&mut self, ids: &[String]) {
        let mut ordered = Vec::with_capacity(self.mods.len());
        for id in ids {
            if let Some(ix) = self.mods.iter().position(|m| &m.id == id) {
                ordered.push(self.mods.remove(ix));
            }
        }
        ordered.append(&mut self.mods);
        self.mods = ordered;
    }

    /// Move the mod `id` to position `to` (clamped). Returns whether it moved.
    pub fn move_to(&mut self, id: &str, to: usize) -> bool {
        let Some(from) = self.mods.iter().position(|m| m.id == id) else {
            return false;
        };
        let to = to.min(self.mods.len() - 1);
        if from == to {
            return false;
        }
        let entry = self.mods.remove(from);
        self.mods.insert(to, entry);
        true
    }
}

/// Selected mod loader for a Unity game (`Off`, `BepInEx`, or `MelonLoader`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnityModLoader {
    Off,
    BepInEx,
    MelonLoader,
}

/// How mods are applied while the game runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeployMethod {
    /// An overlay where the system offers one (Linux with
    /// `fuse-overlayfs`), else links.
    #[default]
    Auto,
    /// Always mount mods with `fuse-overlayfs` VFS (fails if unavailable).
    Vfs,
    /// Prefer hardlinks (falling back to symlink/copy across volumes).
    /// Legacy `"links"` values deserialize here.
    #[serde(alias = "links")]
    Hardlinks,
    /// Prefer symbolic links (falling back to copy where unsupported).
    Symlinks,
}

/// Built-in presets for external modding tools run inside a game's prefix.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModToolPreset {
    Pandora,
    PgPatcher,
    DynDolod,
    XEdit,
    BodySlide,
    #[default]
    Custom,
}

impl ModToolPreset {
    /// Every preset in display order.
    pub const ALL: &'static [Self] = &[
        Self::Pandora,
        Self::PgPatcher,
        Self::DynDolod,
        Self::XEdit,
        Self::BodySlide,
        Self::Custom,
    ];

    pub fn default_name(self) -> &'static str {
        match self {
            Self::Pandora => "Pandora",
            Self::PgPatcher => "PGPatcher",
            Self::DynDolod => "DynDOLOD",
            Self::XEdit => "xEdit",
            Self::BodySlide => "BodySlide",
            Self::Custom => "Custom Tool",
        }
    }

    /// Winetricks / protontricks verbs typically required by this preset in Wine/Proton.
    pub fn required_verbs(self) -> &'static [&'static str] {
        match self {
            Self::Pandora | Self::PgPatcher => &["dotnetdesktop8", "vcrun2022"],
            Self::DynDolod | Self::XEdit | Self::BodySlide => &["vcrun2022"],
            Self::Custom => &[],
        }
    }
}

/// An external modding tool configured for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModTool {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub preset: ModToolPreset,
    pub executable: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    /// Optional explicit winetricks/protontricks verbs overriding the preset defaults.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_verbs: Vec<String>,
}

impl ModTool {
    /// Effective runtime verbs to verify before launching this tool in Wine/Proton.
    pub fn effective_verbs(&self) -> Vec<String> {
        if !self.required_verbs.is_empty() {
            return self.required_verbs.clone();
        }
        self.preset
            .required_verbs()
            .iter()
            .map(|v| (*v).to_string())
            .collect()
    }

    /// Stable mod name used when promoting this tool's `.written` output.
    pub fn output_mod_name(&self) -> String {
        format!("{} Output", self.name.trim())
    }
}

/// One installed mod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
    /// Folder name under the game's mod folder (see [`is_valid_id`]).
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub source: ModSource,
    /// Another file of a mod, such as a patch, installed beside its main one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub addon: bool,
    pub enabled: bool,
    /// RFC 3339.
    #[serde(default)]
    pub installed_at: String,
    /// Bytes on disk.
    #[serde(default)]
    pub size: u64,
    /// Number of files.
    #[serde(default)]
    pub files: usize,
    /// Thunderstore packages this one needs, as `Namespace-Name`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
    /// Deploy this mod's files directly into the game root instead of a data subdir.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deploy_to_root: bool,
    /// Subfolder prefix stripped when `deploy_to_root` was enabled (e.g. `"Data"`),
    /// kept so toggling `deploy_to_root` back off restores the original layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_strip_prefix: Option<String>,
}

/// Where a mod came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ModSource {
    /// A file the user picked.
    #[serde(rename_all = "camelCase")]
    Archive { file_name: String },
    #[serde(rename_all = "camelCase")]
    Thunderstore {
        community: String,
        namespace: String,
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    Nexus {
        domain: String,
        mod_id: u64,
        file_id: u64,
    },
    #[serde(rename_all = "camelCase")]
    GameBanana {
        game_id: u64,
        mod_id: u64,
        file_id: u64,
    },
    #[serde(rename_all = "camelCase")]
    SteamWorkshop { app_id: u32, published_file_id: u64 },
    /// Generated files promoted from `.written/` after running an external mod tool.
    #[serde(rename_all = "camelCase")]
    ToolOutput { tool_name: String },
}

impl ModSource {
    /// The mod's page on its site.
    pub fn page_url(&self) -> Option<String> {
        match self {
            ModSource::Archive { .. } | ModSource::ToolOutput { .. } => None,
            ModSource::Thunderstore {
                community,
                namespace,
                name,
            } => Some(format!(
                "https://thunderstore.io/c/{community}/p/{namespace}/{name}/"
            )),
            ModSource::Nexus { domain, mod_id, .. } => {
                Some(format!("https://www.nexusmods.com/{domain}/mods/{mod_id}"))
            }
            ModSource::GameBanana { mod_id, .. } => {
                Some(format!("https://gamebanana.com/mods/{mod_id}"))
            }
            ModSource::SteamWorkshop {
                published_file_id, ..
            } => Some(format!(
                "https://steamcommunity.com/sharedfiles/filedetails/?id={published_file_id}"
            )),
        }
    }

    /// What makes two installs the same mod (a newer version replaces the
    /// older one); `None` for archives, which may be anything.
    pub fn key(&self) -> Option<String> {
        match self {
            ModSource::Archive { .. } => None,
            ModSource::Thunderstore {
                namespace, name, ..
            } => Some(format!("ts:{}-{}", namespace, name).to_ascii_lowercase()),
            ModSource::Nexus { domain, mod_id, .. } => Some(format!("nexus:{domain}:{mod_id}")),
            ModSource::GameBanana { mod_id, .. } => Some(format!("gb:{mod_id}")),
            ModSource::SteamWorkshop {
                app_id,
                published_file_id,
            } => Some(format!("workshop:{app_id}:{published_file_id}")),
            ModSource::ToolOutput { tool_name } => {
                Some(format!("tool:{}", tool_name.trim().to_ascii_lowercase()))
            }
        }
    }
}

/// Whether `id` can name a mod folder: lower-case letters, digits and `-`,
/// so it never collides with `mods.json` or the dot folders beside it.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A fresh id for a mod called `name`: its slug plus a random suffix.
pub(crate) fn new_id(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "mod" } else { slug };
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    format!("{slug}-{}", suffix.get(..6).unwrap_or(&suffix))
}
