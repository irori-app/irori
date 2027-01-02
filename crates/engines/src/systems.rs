//! The systems catalog (`assets/engines/systems.json`): every console or
//! platform Irori plays, the files that hold its games, how to recognise them
//! and the BIOS files it needs.
//!
//! Detecting a game file's system uses, in order: the folder it sits in
//! (`…/SNES/…`), its extension when only one system claims it, and the
//! file's header when several do (`.iso`, `.bin`). Disc images of systems
//! whose discs carry a marker file (`PS3_DISC.SFB`) are recognised by it
//! first, wherever they sit.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};

use crate::iso9660;
use crate::sfo;

/// Bytes a header check may look at: enough for every rule in the catalog.
const HEADER_LEN: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderRule {
    pub offset: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ascii: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hex: Option<String>,
}

impl HeaderRule {
    fn bytes(&self) -> Vec<u8> {
        match (&self.ascii, &self.hex) {
            (Some(a), _) => a.as_bytes().to_vec(),
            (None, Some(h)) => hex::decode(h).unwrap_or_default(),
            (None, None) => Vec::new(),
        }
    }

    pub fn matches(&self, header: &[u8]) -> bool {
        let want = self.bytes();
        !want.is_empty()
            && header
                .get(self.offset..self.offset + want.len())
                .is_some_and(|got| got == want.as_slice())
    }
}

/// How many of a system's BIOS files it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BiosRule {
    /// Games play without them; some features need them.
    #[default]
    Optional,
    /// One of the files (usually one per region) is enough.
    AnyOf,
    /// Every file is needed.
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosFile {
    /// The file name engines expect.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Known-good MD5 digests, lower case. Empty when any dump works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub md5: Vec<String>,
    /// For systems whose BIOS files have many names (PlayStation 2): a regex
    /// any of the user's file names may match. `name` then only describes
    /// the file, and a match is linked under its own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Optional relative subdirectory inside `system_directory` where the
    /// engine expects the file (for example `"neocd"` or `"same_cdi/bios"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosSpec {
    #[serde(default)]
    pub rule: BiosRule,
    #[serde(default)]
    pub files: Vec<BiosFile>,
}

/// Why a system's default engine is recommended, mapped to a localized
/// one-line reason in the UI (never hardcoded English prose in JSON).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecommendationReason {
    /// Generic recommendation ("Recommended for {system}").
    #[default]
    Default,
    /// Best hardware accuracy.
    Accuracy,
    /// Broadest game compatibility.
    Compatibility,
    /// Fast and lightweight default.
    Performance,
    /// Most complete standalone feature set.
    Features,
}

impl RecommendationReason {
    pub fn is_default(&self) -> bool {
        *self == Self::Default
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub id: String,
    pub name: String,
    pub short: String,
    pub maker: String,
    pub year: u16,
    /// The system's name in libretro's databases and thumbnail sets.
    #[serde(default)]
    pub libretro: String,
    /// Background and accent colours of the generated cover.
    pub colors: [String; 2],
    /// Game file extensions, lower case, without the dot.
    pub extensions: Vec<String>,
    /// Folder names (lower case) that hold this system's games.
    pub folders: Vec<String>,
    #[serde(default)]
    pub headers: Vec<HeaderRule>,
    /// Headers that mean a file with one of the system's extensions is
    /// something else: DOOM's `IWAD`/`PWAD` data files share the Wii's
    /// `.wad` (#207).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_headers: Vec<HeaderRule>,
    #[serde(default)]
    pub bios: BiosSpec,
    /// Engines that play it, best first (`engine` or `retroarch:<core>`).
    pub engines: Vec<String>,
    /// Localizable category explaining why the lead engine in `engines` is
    /// recommended for this system.
    #[serde(default, skip_serializing_if = "RecommendationReason::is_default")]
    pub recommended_reason: RecommendationReason,
    /// Games come on discs: `.cue` sheets own their `.bin` tracks.
    #[serde(default)]
    pub disc_images: bool,
    /// Games may span several discs, grouped into one entry.
    #[serde(default)]
    pub multi_disc: bool,
    /// Each game is a folder (DOS, ScummVM) rather than one file.
    #[serde(default)]
    pub folder_games: bool,
    /// For folder games: the file inside the folder engines open, first
    /// match wins (`PS3_GAME/USRDIR/EBOOT.BIN`). Empty opens the folder.
    #[serde(default)]
    pub folder_main: Vec<String>,
    /// For folder games: files inside the folder naming the game, the first
    /// that names one wins (`sce_sys/param.json` of PlayStation 5 games,
    /// `PARAM.SFO` of PlayStation 3 and 4 games), read instead of the
    /// folder's name, which is often only a title id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_title: Vec<String>,
    /// For folder games: folder names that belong to the game's own layout
    /// (`PS3_GAME`, `USRDIR`, `sce_sys`) and so never name the game.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_folders: Vec<String>,
    /// For folder games: the extension of a game folder named after its game,
    /// as ES-DE names them (`Disgaea 3 (USA).ps3`). Such a folder's name gives
    /// the title, region and revision, in place of the [`System::folder_title`]
    /// files, whose titles publishers often fill carelessly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_extension: Option<String>,
    /// Files count as this system's games only inside one of its folders
    /// (arcade `.zip` sets, Xbox `.iso` images), never by extension alone.
    #[serde(default)]
    pub folder_only: bool,
    /// Files at the root of an ISO 9660 image that mark a disc of this
    /// system (`PS3_DISC.SFB`, `UMD_DATA.BIN`). Such an image is the
    /// system's game wherever it sits, `folder_only` systems included, and
    /// one inside a folder-games system's folder is a game of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disc_files: Vec<String>,
}

impl System {
    pub fn has_extension(&self, ext: &str) -> bool {
        self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
    }

    /// Whether `name` (a file name, not a full path) ends with one of this
    /// system's extensions, including compound extensions like `iso.gz`.
    /// Compound archives such as `.tar.gz` never match.
    pub fn matches_file_name(&self, name: &str) -> bool {
        if is_compound_archive(name) {
            return false;
        }
        self.extensions.iter().any(|ext| has_suffix_ext(name, ext))
    }

    /// Whether a folder called `name` belongs to a game's own layout.
    pub fn is_layout_folder(&self, name: &str) -> bool {
        self.layout_folders
            .iter()
            .any(|f| f.eq_ignore_ascii_case(name))
    }

    /// The folder name `name` without the system's
    /// [`System::folder_extension`], when it ends with it: the name of the
    /// game the folder holds.
    pub fn named_folder_stem<'a>(&self, name: &'a str) -> Option<&'a str> {
        let ext = self.folder_extension.as_deref()?;
        let (stem, found) = name.rsplit_once('.')?;
        (found.eq_ignore_ascii_case(ext) && !stem.trim().is_empty()).then_some(stem)
    }

    /// Whether `path` may be a disc image this system recognises by its
    /// [`System::disc_files`] (judged by the extension only).
    pub fn takes_disc_image(&self, path: &Path) -> bool {
        !self.disc_files.is_empty()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| self.has_extension(e) && needs_sniff(&e.to_ascii_lowercase()))
    }

    pub fn needs_bios(&self) -> bool {
        self.bios.rule != BiosRule::Optional && !self.bios.files.is_empty()
    }

    /// The primary recommended engine for this system on the current host:
    /// the first non-experimental choice that Irori can install here, else
    /// the first non-experimental choice, else the first choice.
    pub fn recommended_engine(&self) -> Option<crate::EngineRef> {
        self.recommended_engine_for(crate::Host::current(), crate::flatpak::is_available())
    }

    /// Deterministic host-aware version of [`System::recommended_engine`].
    pub fn recommended_engine_for(
        &self,
        host: crate::Host,
        has_flatpak: bool,
    ) -> Option<crate::EngineRef> {
        let choices = crate::choices_for(&self.id);
        crate::pick_recommended(&choices, host, has_flatpak)
    }

    /// Whether `choice` is the recommended engine for this system on the
    /// current host.
    pub fn is_recommended_choice(&self, choice: &crate::EngineRef) -> bool {
        self.recommended_engine().as_ref() == Some(choice)
    }

    /// The recommendation reason for `choice` on this system: returns
    /// [`System::recommended_reason`] when `choice` is the catalog lead
    /// engine, else [`RecommendationReason::Default`] so host fallbacks use
    /// the generic `"Recommended for {system}"` template.
    pub fn recommendation_reason_for(&self, choice: &crate::EngineRef) -> RecommendationReason {
        let lead = self
            .engines
            .first()
            .and_then(|e| crate::EngineRef::parse(e));
        if lead.as_ref() == Some(choice) {
            self.recommended_reason
        } else {
            RecommendationReason::Default
        }
    }
}

#[derive(Debug, Deserialize)]
struct Catalog {
    systems: Vec<System>,
}

static SYSTEMS: Lazy<Vec<System>> = Lazy::new(|| {
    let Some(raw) = crate::unpack_systems_json() else {
        tracing::error!("could not decompress bundled systems catalog");
        return Vec::new();
    };
    match irori_core_io::json_store::from_str::<Catalog>(&raw) {
        Ok(catalog) => catalog.systems,
        Err(e) => {
            tracing::error!("bundled systems catalog does not parse: {e}");
            Vec::new()
        }
    }
});

/// Every system, in catalog order.
pub fn all() -> &'static [System] {
    &SYSTEMS
}

pub fn get(id: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.id == id)
}

/// Precomputed normalized folder-name index (ids, explicit aliases, system
/// names, libretro database names, and `<maker> <alias>` combinations).
static FOLDER_INDEX: Lazy<HashMap<String, &'static System>> = Lazy::new(|| {
    let mut map: HashMap<String, &'static System> = HashMap::new();
    // Pass 1: explicit ids, folders, display names, and libretro names.
    for system in SYSTEMS.iter() {
        map.entry(normalize_folder(&system.id)).or_insert(system);
        for folder in &system.folders {
            let norm = normalize_folder(folder);
            if !norm.is_empty() {
                map.entry(norm).or_insert(system);
            }
        }
        let name_norm = normalize_folder(&system.name);
        if !name_norm.is_empty() {
            map.entry(name_norm).or_insert(system);
        }
        if !system.libretro.is_empty() {
            let lr_norm = normalize_folder(&system.libretro);
            if !lr_norm.is_empty() {
                map.entry(lr_norm).or_insert(system);
            }
        }
    }
    // Pass 2: `<maker> <alias>` combinations (Redump / No-Intro folder layouts).
    for system in SYSTEMS.iter() {
        if system.maker.eq_ignore_ascii_case("various") {
            continue;
        }
        let maker = normalize_folder(&system.maker);
        if maker.is_empty() {
            continue;
        }
        let aliases = std::iter::once(system.id.as_str())
            .chain(std::iter::once(system.name.as_str()))
            .chain(system.folders.iter().map(String::as_str));
        for alias in aliases {
            let norm = normalize_folder(alias);
            if !norm.is_empty() {
                map.entry(format!("{maker} {norm}")).or_insert(system);
            }
        }
    }
    map
});

/// The system whose folder name `name` is, if any.
pub fn by_folder(name: &str) -> Option<&'static System> {
    let key = normalize_folder(name);
    FOLDER_INDEX.get(&key).copied()
}

/// Lower case, with `_`, `.`, `-`, `/`, and `&` read as spaces and runs of
/// spaces collapsed.
fn normalize_folder(name: &str) -> String {
    name.to_lowercase()
        .replace(['_', '.', '-', '/', '&'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `name` ends with `.{ext}` (ASCII case-insensitive), with at least
/// one character before the dot so dotfiles like `.iso.gz` never match.
fn has_suffix_ext(name: &str, ext: &str) -> bool {
    let needed = ext.len() + 1;
    let Some(split) = name.len().checked_sub(needed) else {
        return false;
    };
    if split == 0 {
        return false;
    }
    let Some(tail) = name.get(split..) else {
        return false;
    };
    tail.strip_prefix('.')
        .is_some_and(|rest| rest.eq_ignore_ascii_case(ext))
}

/// Whether `name` has a compound archive suffix (`.tar.gz`, `.tar.xz`,
/// `.tar.bz2`, `.tar.zst`, and similar `.tar.*` compressed tarballs) that is a
/// general-purpose archive rather than a console ROM.
pub fn is_compound_archive(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let is_compressed = matches!(ext.len(), 1..=4)
        && [
            "gz", "xz", "bz2", "bz", "zst", "zstd", "lz", "lzma", "lz4", "br", "lzo", "z",
        ]
        .iter()
        .any(|c| ext.eq_ignore_ascii_case(c));
    is_compressed
        && stem
            .len()
            .checked_sub(4)
            .and_then(|i| stem.get(i..))
            .is_some_and(|tail| tail.eq_ignore_ascii_case(".tar"))
}

/// Systems claiming the extension `ext` on its own (not the systems that
/// need their folder).
pub fn by_extension(ext: &str) -> Vec<&'static System> {
    SYSTEMS
        .iter()
        .filter(|s| !s.folder_only && s.has_extension(ext))
        .collect()
}

/// Systems claiming a file named `name` on its own (not the systems that need
/// their folder), matching single and compound extensions such as `iso.gz`
/// while rejecting compound archives such as `.tar.gz`.
pub fn by_file_name(name: &str) -> Vec<&'static System> {
    if is_compound_archive(name) {
        return Vec::new();
    }
    SYSTEMS
        .iter()
        .filter(|s| !s.folder_only && s.matches_file_name(name))
        .collect()
}

/// The system of the game file at `path`. `folder_hint` is a system already
/// known from a parent folder; it wins when it accepts the extension.
pub fn detect(path: &Path, folder_hint: Option<&'static System>) -> Option<&'static System> {
    let file_name = path.file_name()?.to_string_lossy();
    if is_compound_archive(&file_name) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    // A disc's own marker file (`PS3_DISC.SFB`, `UMD_DATA.BIN`) says more than
    // the folder it was put in.
    if let Some(system) = disc_system(path) {
        return Some(system);
    }
    if let Some(hint) = folder_hint
        && (hint.matches_file_name(&file_name) || matches!(ext.as_str(), "zip" | "7z"))
    {
        return (!refuses(hint, path)).then_some(hint);
    }
    if matches!(ext.as_str(), "zip" | "7z") {
        return crate::disc_detect::detect_archive(path, &ext);
    }
    let candidates = by_file_name(&file_name);
    let picked = match candidates.as_slice() {
        [] => None,
        [one] if one.headers.is_empty() || !needs_sniff(&ext) => Some(*one),
        _ => {
            let from_header = read_header(path).ok().and_then(|header| {
                crate::disc_detect::detect_rvz_wia(&header)
                    .filter(|s| candidates.contains(s))
                    .or_else(|| match_header_candidates(&candidates, &header))
            });
            from_header
                .or_else(|| crate::disc_detect::detect_disc(path, &ext))
                .or_else(|| {
                    // PC Engine CD discs often sit inside a `TurboGrafx 16` / `PC Engine` folder.
                    if folder_hint.is_some_and(|h| h.id == "pce")
                        && let Some(pcecd) = get("pcecd")
                        && pcecd.matches_file_name(&file_name)
                    {
                        return Some(pcecd);
                    }
                    // A single claimant without a matching header is still
                    // the best guess.
                    (candidates.len() == 1)
                        .then(|| candidates.first().copied())
                        .flatten()
                })
        }
    }?;
    (!refuses(picked, path)).then_some(picked)
}

/// Return the candidate whose header rule matches `header`, preferring the
/// longest matching byte sequence (so `"SEGA 32X"` beats `"SEGA"`).
pub(crate) fn match_header_candidates(
    candidates: &[&'static System],
    header: &[u8],
) -> Option<&'static System> {
    candidates
        .iter()
        .copied()
        .filter_map(|s| {
            let best_len = s
                .headers
                .iter()
                .filter(|r| r.matches(header))
                .map(|r| r.bytes().len())
                .max()?;
            Some((best_len, s))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, s)| s)
}

/// Whether the file at `path` starts with one of `system`'s
/// [`System::not_headers`]. Opens the file only for a system that has some;
/// an unreadable file isn't refused.
fn refuses(system: &System, path: &Path) -> bool {
    !system.not_headers.is_empty()
        && read_header(path)
            .is_ok_and(|header| system.not_headers.iter().any(|r| r.matches(&header)))
}

/// Generic extensions that many systems share; their header or disc contents decide.
pub(crate) fn needs_sniff(ext: &str) -> bool {
    matches!(
        ext,
        "iso" | "bin" | "img" | "rvz" | "wia" | "gcz" | "chd" | "cue" | "rom"
    )
}

/// The system whose marker file sits at the root of the disc image at
/// `path` ([`System::disc_files`]). Opens the file only when its extension
/// is one such a system takes.
pub fn disc_system(path: &Path) -> Option<&'static System> {
    let claimants: Vec<&'static System> = SYSTEMS
        .iter()
        .filter(|s| s.takes_disc_image(path))
        .collect();
    if claimants.is_empty() {
        return None;
    }
    let root = iso9660::Image::open(path)?.root()?;
    claimants.into_iter().find(|s| {
        s.disc_files
            .iter()
            .any(|marker| root.iter().any(|e| e.name.eq_ignore_ascii_case(marker)))
    })
}

/// The title the disc image at `path` gives itself through the system's
/// [`System::folder_title`] files, read inside the image. Blocking.
pub fn image_title(system: &System, path: &Path) -> Option<String> {
    let mut image = iso9660::Image::open(path)?;
    system.folder_title.iter().find_map(|rel| {
        let entry = image.find(rel)?;
        let bytes = image.read(&entry, TITLE_FILE_MAX)?;
        title_of(rel, &bytes)
    })
}

/// The title in the title file `rel` (by its name) holding `bytes`.
fn title_of(rel: &str, bytes: &[u8]) -> Option<String> {
    let name = Path::new(rel).file_name()?.to_str()?.to_ascii_lowercase();
    match name.as_str() {
        "param.json" => title_of_param_json(std::str::from_utf8(bytes).ok()?),
        "param.sfo" => sfo::title(bytes),
        _ => None,
    }
}

/// Whether the game folder `folder` holds data for another game rather than
/// a game (a PlayStation 3 patch or add-on in `dev_hdd0/game`, whose
/// `PARAM.SFO` category is `GD`). Blocking.
pub fn folder_is_game_data(system: &System, folder: &Path) -> bool {
    system.folder_title.iter().any(|rel| {
        let path = folder.join(rel);
        rel.to_ascii_lowercase().ends_with("param.sfo")
            && std::fs::metadata(&path).is_ok_and(|m| m.len() <= TITLE_FILE_MAX)
            && std::fs::read(&path)
                .ok()
                .and_then(|b| sfo::string(&b, "CATEGORY"))
                .is_some_and(|c| c == "GD")
    })
}

fn read_header(path: &Path) -> Result<Vec<u8>> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut buf = vec![0u8; HEADER_LEN];
    let mut filled = 0;
    while filled < buf.len() {
        let n = file.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

/// Title files bigger than this are not what they claim to be.
const TITLE_FILE_MAX: u64 = 1 << 20;

/// The title the game folder `folder` gives itself through the system's
/// [`System::folder_title`] files, the first that names one. Files bigger
/// than [`TITLE_FILE_MAX`] are skipped unread. None for a folder named after
/// its game ([`System::named_folder_stem`]): its name says more. Blocking.
pub fn folder_title(system: &System, folder: &Path) -> Option<String> {
    if folder
        .file_name()
        .is_some_and(|n| system.named_folder_stem(&n.to_string_lossy()).is_some())
    {
        return None;
    }
    system.folder_title.iter().find_map(|rel| {
        let path = folder.join(rel);
        if std::fs::metadata(&path).ok()?.len() > TITLE_FILE_MAX {
            return None;
        }
        title_of(rel, &std::fs::read(&path).ok()?)
    })
}

/// The title in a PlayStation 5 `param.json`: the entry of
/// `localizedParameters` named by `defaultLanguage` (inside it or at the top
/// level), else `en-US`, else the first language listed.
pub fn title_of_param_json(text: &str) -> Option<String> {
    let json: serde_json::Value = irori_core_io::json_store::from_str(text).ok()?;
    let langs = json.get("localizedParameters")?.as_object()?;
    let default = langs
        .get("defaultLanguage")
        .or_else(|| json.get("defaultLanguage"))
        .and_then(|v| v.as_str());
    let title_in = |lang: &serde_json::Value| {
        lang.get("titleName")
            .and_then(|t| t.as_str())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    default
        .and_then(|d| langs.get(d))
        .and_then(title_in)
        .or_else(|| langs.get("en-US").and_then(title_in))
        .or_else(|| langs.values().filter(|v| v.is_object()).find_map(title_in))
}

/// Whether `path` has a console disc or playlist extension that is never a
/// host PC executable (used to auto-switch single-file imports to Emulator mode
/// even when the exact console cannot be deduced without a folder hint).
pub fn is_console_disc_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "chd"
            | "cue"
            | "rvz"
            | "wia"
            | "gcz"
            | "wbfs"
            | "cso"
            | "pbp"
            | "gdi"
            | "cdi"
            | "iso"
            | "m3u"
    )
}

/// Detect which emulated system a user-picked file or folder belongs to,
/// excluding plain host executables. `is_dos_folder` lets callers plug in
/// DOS-folder detection for directories that lack a console marker file.
/// Blocking; call off the UI thread.
pub fn detect_picked_path(
    path: &Path,
    is_dos_folder: impl FnOnce(&Path) -> bool,
) -> Option<&'static System> {
    if std::fs::metadata(path).ok()?.is_dir() {
        for sys in all() {
            if sys
                .folder_main
                .iter()
                .chain(&sys.folder_title)
                .any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
        }
        return is_dos_folder(path).then(|| get("dos")).flatten();
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    const NON_ROM: &[&str] = &[
        "exe", "com", "bat", "cmd", "ps1", "vbs", "sh", "appimage", "msi", "lnk", "desktop", "app",
    ];
    if NON_ROM.contains(&ext.as_str()) {
        return None;
    }
    let folder_hint = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| by_folder(&n.to_string_lossy()));
    detect(path, folder_hint)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod wave1_tests;
#[cfg(test)]
mod wave2_tests;
#[cfg(test)]
mod wave3_tests;
