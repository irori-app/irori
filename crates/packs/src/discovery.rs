//! Folder-convention asset auto-discovery for declarative packs.
//!
//! Pack authors drop files into conventional folders without manual JSON
//! mappings:
//! - `wallpaper.{webp,png,jpg,jpeg,gif}`
//! - `preview.{webp,png,jpg}`
//! - `icons/<lucide-name>.svg`
//! - `icons/stores/<id>.svg`
//! - `icons/systems/<id>.svg`
//! - `icons/brand/{mark,wordmark,protondb}.svg`
//! - `glyphs/<family>/<button>.{svg,png}`
//! - `sounds/<cue>.wav` (Irori native names and Steam Deck AudioLoader names)
//! - `sounds/intro.wav`
//! - `sounds/ambient.{ogg,opus,flac,mp3,wav}`
//! - `fonts/*.{ttf,otf}`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

/// Canonical Big Picture UI sound cue slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundCue {
    Move,
    Bump,
    Confirm,
    Back,
    Tab,
    MenuOpen,
    MenuClose,
    KeyboardOpen,
    KeyboardKey,
    KeyboardBackspace,
    Toggle,
    Launch,
}

impl SoundCue {
    /// All supported navigation sound cue slots.
    pub const ALL: [SoundCue; 12] = [
        SoundCue::Move,
        SoundCue::Bump,
        SoundCue::Confirm,
        SoundCue::Back,
        SoundCue::Tab,
        SoundCue::MenuOpen,
        SoundCue::MenuClose,
        SoundCue::KeyboardOpen,
        SoundCue::KeyboardKey,
        SoundCue::KeyboardBackspace,
        SoundCue::Toggle,
        SoundCue::Launch,
    ];

    /// Ordered candidate filenames (Irori native names first, then Steam Deck
    /// AudioLoader names), matching `crates/ui-bigpicture/src/nav_sound_pack.rs`.
    pub fn candidate_filenames(self) -> &'static [&'static str] {
        match self {
            SoundCue::Move => &["move.wav", "deck_ui_navigation.wav", "nav.wav"],
            SoundCue::Bump => &[
                "bump.wav",
                "deck_ui_bumper_end_02.wav",
                "deck_ui_bumper_end_01.wav",
            ],
            SoundCue::Confirm => &[
                "confirm.wav",
                "deck_ui_misc_01.wav",
                "deck_ui_default_activation.wav",
            ],
            SoundCue::Back => &[
                "back.wav",
                "deck_ui_misc_08.wav",
                "deck_ui_side_menu_fly_out.wav",
            ],
            SoundCue::Tab => &["tab.wav", "deck_ui_tab_transition_01.wav"],
            SoundCue::MenuOpen => &[
                "open.wav",
                "menu-open.wav",
                "deck_ui_show_modal.wav",
                "deck_ui_side_menu_fly_in.wav",
            ],
            SoundCue::MenuClose => &[
                "close.wav",
                "menu-close.wav",
                "deck_ui_hide_modal.wav",
                "deck_ui_side_menu_fly_out.wav",
            ],
            SoundCue::KeyboardOpen => &["kb-open.wav", "open.wav", "deck_ui_show_modal.wav"],
            SoundCue::KeyboardKey => &["kb-key.wav", "deck_ui_typing.wav", "move.wav"],
            SoundCue::KeyboardBackspace => {
                &["kb-back.wav", "deck_ui_bumper_end_02.wav", "back.wav"]
            }
            SoundCue::Toggle => &[
                "toggle.wav",
                "deck_ui_switch_toggle_on.wav",
                "deck_ui_misc_01.wav",
            ],
            SoundCue::Launch => &["launch.wav", "deck_ui_launch_game.wav", "confirm.wav"],
        }
    }
}

/// Discovered SVG icons grouped by overlay namespace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredIcons {
    /// `icons/<lucide-name>.svg`
    pub lucide: BTreeMap<String, PathBuf>,
    /// `icons/stores/<id>.svg`
    pub stores: BTreeMap<String, PathBuf>,
    /// `icons/systems/<id>.svg`
    pub systems: BTreeMap<String, PathBuf>,
    /// `icons/consoles/<id>.svg`
    #[serde(default)]
    pub consoles: BTreeMap<String, PathBuf>,
    /// `icons/brand/{mark,wordmark,protondb}.svg`
    pub brand: BTreeMap<String, PathBuf>,
}

impl DiscoveredIcons {
    pub fn is_empty(&self) -> bool {
        self.lucide.is_empty()
            && self.stores.is_empty()
            && self.systems.is_empty()
            && self.consoles.is_empty()
            && self.brand.is_empty()
    }

    pub fn total_count(&self) -> usize {
        self.lucide.len()
            + self.stores.len()
            + self.systems.len()
            + self.consoles.len()
            + self.brand.len()
    }

    /// Iterate over every discovered SVG icon relative path.
    pub fn all_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.lucide
            .values()
            .chain(self.stores.values())
            .chain(self.systems.values())
            .chain(self.consoles.values())
            .chain(self.brand.values())
    }
}

/// Discovered audio assets under `sounds/`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSounds {
    /// Resolved navigation cue slots (Irori native names preferred over AudioLoader names).
    pub cues: BTreeMap<SoundCue, PathBuf>,
    /// Every `.wav` file under `sounds/` other than `intro.wav` (for security validation).
    pub wav_cues: Vec<PathBuf>,
    /// `sounds/intro.wav`
    pub intro: Option<PathBuf>,
    /// `sounds/ambient.{ogg,opus,flac,mp3,wav}`
    pub ambient: Option<PathBuf>,
}

impl DiscoveredSounds {
    pub fn has_any(&self) -> bool {
        !self.cues.is_empty()
            || !self.wav_cues.is_empty()
            || self.intro.is_some()
            || self.ambient.is_some()
    }
}

/// Complete set of conventional pack assets discovered from a directory or file list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredAssets {
    pub wallpaper: Option<PathBuf>,
    pub preview: Option<PathBuf>,
    pub icons: DiscoveredIcons,
    /// `glyphs/<family>/<button>.{svg,png}` mapped as `family -> button -> rel_path`.
    pub glyphs: BTreeMap<String, BTreeMap<String, PathBuf>>,
    pub sounds: DiscoveredSounds,
    /// `fonts/*.{ttf,otf}` in deterministic sorted order.
    pub fonts: Vec<PathBuf>,
}

/// Compact summary of discovered assets included in `ValidationReport`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredSummary {
    pub has_wallpaper: bool,
    pub has_preview: bool,
    pub icon_count: usize,
    pub glyph_count: usize,
    pub sound_cue_count: usize,
    pub has_intro_sound: bool,
    pub has_ambient_sound: bool,
    pub font_count: usize,
}

impl DiscoveredAssets {
    pub fn summary(&self) -> DiscoveredSummary {
        let glyph_count: usize = self.glyphs.values().map(BTreeMap::len).sum();
        DiscoveredSummary {
            has_wallpaper: self.wallpaper.is_some(),
            has_preview: self.preview.is_some(),
            icon_count: self.icons.total_count(),
            glyph_count,
            sound_cue_count: self.sounds.cues.len(),
            has_intro_sound: self.sounds.intro.is_some(),
            has_ambient_sound: self.sounds.ambient.is_some(),
            font_count: self.fonts.len(),
        }
    }

    pub fn has_glyphs(&self) -> bool {
        self.glyphs.values().any(|m| !m.is_empty())
    }

    /// Walk `pack_dir` without following symlinks and auto-discover conventional assets.
    pub fn discover_dir(pack_dir: &Path) -> Result<Self> {
        let root_meta = std::fs::symlink_metadata(pack_dir)
            .with_context(|| format!("inspect pack directory {}", pack_dir.display()))?;
        if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
            bail!(
                "pack path {} is a symlink or not a directory",
                pack_dir.display()
            );
        }

        let mut rel_files = Vec::new();
        collect_rel_files(pack_dir, Path::new(""), 0, &mut rel_files)?;
        rel_files.sort();
        Ok(Self::from_relative_paths(
            rel_files.iter().map(PathBuf::as_path),
        ))
    }

    /// Classify a list of pack-relative file paths into conventional asset slots.
    pub fn from_relative_paths<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut all: Vec<PathBuf> = paths
            .into_iter()
            .filter_map(irori_core_io::archive_guard::relative_entry_path)
            .collect();
        all.sort();

        let mut out = Self::default();
        let mut sound_files_by_lower: BTreeMap<String, PathBuf> = BTreeMap::new();

        for rel in &all {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
            classify_path(&parts, rel, &mut out, &mut sound_files_by_lower);
        }

        // Resolve canonical cues in priority order (Irori native names first, then AudioLoader).
        for cue in SoundCue::ALL {
            for candidate in cue.candidate_filenames() {
                if let Some(found) = sound_files_by_lower.get(*candidate) {
                    out.sounds.cues.insert(cue, found.clone());
                    break;
                }
            }
        }

        out.sounds.wav_cues.sort();
        out.fonts.sort();
        out
    }
}

const MAX_WALK_DEPTH: usize = 8;

fn collect_rel_files(
    root: &Path,
    rel_prefix: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<()> {
    if depth > MAX_WALK_DEPTH {
        bail!("pack directory nesting exceeds maximum depth of {MAX_WALK_DEPTH}");
    }
    let current = root.join(rel_prefix);
    let entries = std::fs::read_dir(&current)
        .with_context(|| format!("read directory {}", current.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("read entry in {}", current.display()))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta =
            std::fs::symlink_metadata(&path).with_context(|| format!("stat {}", path.display()))?;
        if meta.file_type().is_symlink() {
            bail!(
                "symlinks are forbidden inside declarative packs: {}",
                path.display()
            );
        }
        let child_rel = rel_prefix.join(&name);
        if meta.file_type().is_dir() {
            collect_rel_files(root, &child_rel, depth + 1, out)?;
        } else if meta.file_type().is_file() {
            out.push(child_rel);
        }
    }
    Ok(())
}

fn classify_path(
    parts: &[String],
    rel: &Path,
    out: &mut DiscoveredAssets,
    sound_files_by_lower: &mut BTreeMap<String, PathBuf>,
) {
    match parts {
        [file] => classify_root_file(file, rel, out),
        [dir, file] => match dir.as_str() {
            "icons" => {
                if let Some(stem) = strip_ext_ci(file, "svg") {
                    out.icons.lucide.insert(stem.to_string(), rel.to_path_buf());
                }
            }
            "sounds" => classify_sound_file(file, rel, out, sound_files_by_lower),
            "fonts"
                if strip_ext_ci(file, "ttf").is_some() || strip_ext_ci(file, "otf").is_some() =>
            {
                out.fonts.push(rel.to_path_buf());
            }
            _ => {}
        },
        [dir, sub, file] => match dir.as_str() {
            "icons" => classify_nested_icon(sub, file, rel, out),
            "glyphs" => classify_glyph(sub, file, rel, out),
            _ => {}
        },
        _ => {}
    }
}

fn classify_root_file(file: &str, rel: &Path, out: &mut DiscoveredAssets) {
    let lower = file.to_ascii_lowercase();
    let wallpaper_prio = |name: &str| match name {
        "wallpaper.webp" => Some(0u8),
        "wallpaper.png" => Some(1),
        "wallpaper.jpg" => Some(2),
        "wallpaper.jpeg" => Some(3),
        "wallpaper.gif" => Some(4),
        _ => None,
    };
    if let Some(prio) = wallpaper_prio(&lower) {
        let replace = out.wallpaper.as_ref().is_none_or(|existing| {
            let cur_name = existing
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            prio < wallpaper_prio(&cur_name).unwrap_or(u8::MAX)
        });
        if replace {
            out.wallpaper = Some(rel.to_path_buf());
        }
    }

    let preview_prio = |name: &str| match name {
        "preview.webp" => Some(0u8),
        "preview.png" => Some(1),
        "preview.jpg" => Some(2),
        _ => None,
    };
    if let Some(prio) = preview_prio(&lower) {
        let replace = out.preview.as_ref().is_none_or(|existing| {
            let cur_name = existing
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            prio < preview_prio(&cur_name).unwrap_or(u8::MAX)
        });
        if replace {
            out.preview = Some(rel.to_path_buf());
        }
    }
}

fn classify_nested_icon(sub: &str, file: &str, rel: &Path, out: &mut DiscoveredAssets) {
    let Some(stem) = strip_ext_ci(file, "svg") else {
        return;
    };
    match sub {
        "stores" => {
            out.icons.stores.insert(stem.to_string(), rel.to_path_buf());
        }
        "systems" => {
            out.icons
                .systems
                .insert(stem.to_string(), rel.to_path_buf());
        }
        "consoles" => {
            out.icons
                .consoles
                .insert(stem.to_string(), rel.to_path_buf());
        }
        "brand" if matches!(stem, "mark" | "wordmark" | "protondb") => {
            out.icons.brand.insert(stem.to_string(), rel.to_path_buf());
        }
        _ => {}
    }
}

fn classify_glyph(family: &str, file: &str, rel: &Path, out: &mut DiscoveredAssets) {
    let (stem, is_svg) = if let Some(s) = strip_ext_ci(file, "svg") {
        (s, true)
    } else if let Some(s) = strip_ext_ci(file, "png") {
        (s, false)
    } else {
        return;
    };
    let family_map = out.glyphs.entry(family.to_ascii_lowercase()).or_default();
    let key = stem.to_ascii_lowercase();
    // Prefer vector `.svg` over raster `.png` when both exist for the same button.
    if is_svg || !family_map.contains_key(&key) {
        family_map.insert(key, rel.to_path_buf());
    }
}

fn classify_sound_file(
    file: &str,
    rel: &Path,
    out: &mut DiscoveredAssets,
    sound_files_by_lower: &mut BTreeMap<String, PathBuf>,
) {
    let lower = file.to_ascii_lowercase();
    if lower == "intro.wav" {
        out.sounds.intro = Some(rel.to_path_buf());
        return;
    }
    let ambient_prio = |name: &str| match name {
        "ambient.opus" => Some(0u8),
        "ambient.ogg" => Some(1),
        "ambient.flac" => Some(2),
        "ambient.mp3" => Some(3),
        "ambient.wav" => Some(4),
        _ => None,
    };
    if let Some(prio) = ambient_prio(&lower) {
        let replace = out.sounds.ambient.as_ref().is_none_or(|existing| {
            let cur = existing
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            prio < ambient_prio(&cur).unwrap_or(u8::MAX)
        });
        if replace {
            out.sounds.ambient = Some(rel.to_path_buf());
        }
        return;
    }
    if lower.ends_with(".wav") {
        sound_files_by_lower.insert(lower, rel.to_path_buf());
        out.sounds.wav_cues.push(rel.to_path_buf());
    }
}

fn strip_ext_ci<'a>(file: &'a str, ext: &str) -> Option<&'a str> {
    let dot_idx = file.rfind('.')?;
    let suffix = file.get(dot_idx + 1..)?;
    if suffix.eq_ignore_ascii_case(ext) {
        let stem = file.get(..dot_idx)?;
        (!stem.is_empty()).then_some(stem)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_all_conventional_folders_and_audioloader_cues() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for rel in [
            "wallpaper.webp",
            "wallpaper.png",
            "preview.png",
            "icons/play.svg",
            "icons/stores/steam.svg",
            "icons/systems/snes.svg",
            "icons/brand/mark.svg",
            "icons/brand/wordmark.svg",
            "icons/brand/protondb.svg",
            "glyphs/xbox/a.svg",
            "glyphs/xbox/a.png",
            "glyphs/playstation/cross.png",
            "sounds/move.wav",
            "sounds/deck_ui_misc_01.wav",
            "sounds/intro.wav",
            "sounds/ambient.ogg",
            "fonts/EmberSans.ttf",
            "fonts/EmberMono.otf",
        ] {
            let full = root.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"stub").unwrap();
        }

        let found = DiscoveredAssets::discover_dir(root).unwrap();
        assert_eq!(found.wallpaper, Some(PathBuf::from("wallpaper.webp")));
        assert_eq!(found.preview, Some(PathBuf::from("preview.png")));
        assert_eq!(
            found.icons.lucide.get("play"),
            Some(&PathBuf::from("icons/play.svg"))
        );
        assert_eq!(
            found.icons.stores.get("steam"),
            Some(&PathBuf::from("icons/stores/steam.svg"))
        );
        assert_eq!(
            found.icons.systems.get("snes"),
            Some(&PathBuf::from("icons/systems/snes.svg"))
        );
        assert_eq!(found.icons.brand.len(), 3);
        // SVG takes precedence over PNG for same glyph.
        assert_eq!(
            found.glyphs["xbox"]["a"],
            PathBuf::from("glyphs/xbox/a.svg")
        );
        assert_eq!(
            found.glyphs["playstation"]["cross"],
            PathBuf::from("glyphs/playstation/cross.png")
        );
        assert_eq!(
            found.sounds.cues.get(&SoundCue::Move),
            Some(&PathBuf::from("sounds/move.wav"))
        );
        // AudioLoader fallback resolved for Confirm and Toggle.
        assert_eq!(
            found.sounds.cues.get(&SoundCue::Confirm),
            Some(&PathBuf::from("sounds/deck_ui_misc_01.wav"))
        );
        assert_eq!(found.sounds.intro, Some(PathBuf::from("sounds/intro.wav")));
        assert_eq!(
            found.sounds.ambient,
            Some(PathBuf::from("sounds/ambient.ogg"))
        );
        assert_eq!(found.fonts.len(), 2);
    }
}
