//! Bounded local directory scanning, ROM sidecar isolation, and reader I/O
//! for [`super`]. Always invoked inside `spawn_blocking`.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameInfo, Runner};

use super::{
    MAX_INAPP_TEXT_BYTES, MAX_MANUALS, ManualDiscovery, ManualEntry, ManualKind, ManualSource,
    ManualTextContent, classify_ext, decode_manual_text_bytes, display_name_of,
    validate_manual_path,
};

/// Maximum filesystem entries inspected during a bounded local directory scan.
const MAX_SCAN_ENTRIES: usize = 500;
/// Maximum directory recursion depth when scanning a game folder.
const MAX_SCAN_DEPTH: usize = 2;

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "redist",
    "_commonredist",
    "commonredist",
    "directx",
    "vcredist",
    "dotnet",
    "logs",
    "log",
    "cache",
    "shaders",
    "shader_cache",
    "saves",
    "save",
    "screenshots",
    "captures",
    "engine",
    "monobleedingedge",
    "bin",
    "lib",
    "plugins",
    "mods",
    "workshop",
    "compatdata",
    "crash",
    "crashes",
    "__macosx",
];

const DOC_DIRS: &[&str] = &[
    "manual",
    "manuals",
    "doc",
    "docs",
    "documentation",
    "goodies",
    "extras",
    "booklet",
    "booklets",
    "support",
    "help",
];

const IMAGE_MANUAL_DIRS: &[&str] = &["manual", "manuals", "refcard", "controls", "map", "maps"];

const DENY_STEM_TOKENS: &[&str] = &[
    "license",
    "licence",
    "eula",
    "copying",
    "legal",
    "privacy",
    "notice",
    "third_party",
    "thirdparty",
    "attributions",
    "credits",
    "changelog",
    "changes",
    "release_notes",
    "releasenotes",
    "whatsnew",
    "steam_appid",
    "goggame",
    "unins",
    "install",
    "setup",
    "manifest",
    "version",
    "crash",
    "debug",
    "error",
    "log",
    "config",
    "settings",
    "redist",
    "patent",
    "warranty",
    "disclaimer",
    "benchmark",
    "trademark",
];

const MANUAL_KEYWORDS: &[&str] = &[
    "manual",
    "handbook",
    "guide",
    "booklet",
    "reference",
    "refcard",
    "quickstart",
    "quick_start",
    "quick_ref",
    "instructions",
    "controls",
    "walkthrough",
    "hint",
    "hints",
    "hintbook",
    "cluebook",
    "compendium",
    "codex",
    "almanac",
    "spellbook",
    "bestiary",
    "strategy",
    "artbook",
    "keycard",
    "map",
];

const IMAGE_KEYWORDS: &[&str] = &["manual", "refcard", "controls", "keycard", "map", "booklet"];

fn normalize_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_sep = false;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            for c in ch.to_lowercase() {
                out.push(c);
            }
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
    }
    out.trim_matches('_').to_owned()
}

fn contains_token(norm: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|tok| {
        if norm == *tok {
            return true;
        }
        if tok.contains('_') {
            return norm.contains(tok);
        }
        norm.split('_')
            .any(|part| part == *tok || part.starts_with(tok))
    })
}

fn is_boilerplate(stem_norm: &str) -> bool {
    stem_norm.is_empty() || contains_token(stem_norm, DENY_STEM_TOKENS)
}

fn is_readme(stem_norm: &str) -> bool {
    stem_norm == "readme"
        || stem_norm == "read_me"
        || stem_norm.starts_with("readme_")
        || stem_norm.starts_with("read_me_")
}

fn should_accept_game_dir_file(
    path: &Path,
    kind: ManualKind,
    in_doc_dir: bool,
    in_image_manual_dir: bool,
    title_norm: &str,
    allow_root_readme: bool,
) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let norm = normalize_stem(stem);
    if is_boilerplate(&norm) {
        return false;
    }
    match kind {
        ManualKind::Pdf | ManualKind::Document => {
            in_doc_dir
                || contains_token(&norm, MANUAL_KEYWORDS)
                || is_readme(&norm)
                || (!title_norm.is_empty() && norm == title_norm)
        }
        ManualKind::Text => {
            contains_token(&norm, MANUAL_KEYWORDS)
                || (is_readme(&norm) && (in_doc_dir || allow_root_readme))
        }
        ManualKind::Image => in_image_manual_dir || contains_token(&norm, IMAGE_KEYWORDS),
    }
}

fn push_validated(
    out: &mut Vec<ManualEntry>,
    seen: &mut HashSet<PathBuf>,
    path: &Path,
    source: ManualSource,
) -> bool {
    if out.len() >= MAX_MANUALS {
        return false;
    }
    let Ok((canonical, kind, size_bytes)) = validate_manual_path(path) else {
        return false;
    };
    if !seen.insert(canonical.clone()) {
        return false;
    }
    out.push(ManualEntry {
        display_name: display_name_of(path),
        path: canonical,
        source,
        kind,
        size_bytes,
    });
    true
}

fn scan_gog_extras_dir(dir: &Path, out: &mut Vec<ManualEntry>, seen: &mut HashSet<PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    while let Some((cur, depth)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&cur) else {
            continue;
        };
        let mut children: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        children.sort();
        for p in children {
            visited += 1;
            if visited > MAX_SCAN_ENTRIES || out.len() >= MAX_MANUALS {
                return;
            }
            if p.is_dir() {
                if depth < MAX_SCAN_DEPTH {
                    stack.push((p, depth + 1));
                }
            } else if classify_ext(&p).is_some() {
                let stem_norm = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(normalize_stem)
                    .unwrap_or_default();
                if !is_boilerplate(&stem_norm) {
                    push_validated(out, seen, &p, ManualSource::GogExtras);
                }
            }
        }
    }
}

fn scan_rom_sidecars(game: &GameInfo, out: &mut Vec<ManualEntry>, seen: &mut HashSet<PathBuf>) {
    let Some(install) = game.install.as_ref() else {
        return;
    };
    let rom_path = Path::new(&install.executable);
    let Some(rom_dir) = rom_path.parent() else {
        return;
    };
    let rom_stem = rom_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(normalize_stem)
        .unwrap_or_default();
    let title_norm = normalize_stem(&game.title);
    if rom_stem.is_empty() && title_norm.is_empty() {
        return;
    }
    let mut candidate_dirs = vec![
        rom_dir.to_path_buf(),
        rom_dir.join("manuals"),
        rom_dir.join("Manuals"),
    ];
    if let Some(parent) = rom_dir.parent() {
        candidate_dirs.push(parent.join("manuals"));
        candidate_dirs.push(parent.join("Manuals"));
        if let Some(sys) = game.system.as_deref().filter(|s| !s.is_empty()) {
            candidate_dirs.push(parent.join("manuals").join(sys));
            candidate_dirs.push(parent.join("Manuals").join(sys));
        }
    }
    let mut scanned_dirs = HashSet::new();
    for dir in candidate_dirs {
        if !dir.is_dir() || !scanned_dirs.insert(dir.clone()) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        files.sort();
        for p in files {
            if out.len() >= MAX_MANUALS {
                return;
            }
            if !p.is_file() || classify_ext(&p).is_none() {
                continue;
            }
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let norm = normalize_stem(stem);
            if (!rom_stem.is_empty() && norm == rom_stem)
                || (!title_norm.is_empty() && norm == title_norm)
            {
                push_validated(out, seen, &p, ManualSource::RomSidecar);
            }
        }
    }
}

fn scan_game_install_dir(
    game: &GameInfo,
    dir: &Path,
    out: &mut Vec<ManualEntry>,
    seen: &mut HashSet<PathBuf>,
) {
    if !dir.is_dir() {
        return;
    }
    let title_norm = normalize_stem(&game.title);
    let allow_root_readme = game.exo_collection.is_some()
        || game.runner() == Runner::Gog
        || game
            .install
            .as_ref()
            .is_some_and(|i| i.is_dosbox || i.scummvm_target.is_some())
        || game
            .system
            .as_deref()
            .is_some_and(|s| matches!(s, "dos" | "scummvm" | "win3x" | "win9x"));

    let mut stack = vec![(dir.to_path_buf(), 0usize, false, false)];
    let mut visited = 0usize;
    while let Some((cur, depth, in_doc, in_img)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&cur) else {
            continue;
        };
        let mut children: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        children.sort();
        for p in children {
            visited += 1;
            if visited > MAX_SCAN_ENTRIES || out.len() >= MAX_MANUALS {
                return;
            }
            if p.is_dir() {
                if depth >= MAX_SCAN_DEPTH {
                    continue;
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                let next_doc = in_doc || DOC_DIRS.contains(&name.as_str());
                let next_img = in_img || IMAGE_MANUAL_DIRS.contains(&name.as_str());
                stack.push((p, depth + 1, next_doc, next_img));
            } else if let Some(kind) = classify_ext(&p)
                && should_accept_game_dir_file(
                    &p,
                    kind,
                    in_doc,
                    in_img,
                    &title_norm,
                    allow_root_readme,
                )
            {
                push_validated(out, seen, &p, ManualSource::GameFolder);
            }
        }
    }
}

/// Core synchronous discovery routine (always invoked via `spawn_blocking`).
pub(crate) fn discover_manuals_sync(
    game: &GameInfo,
    custom_manual: Option<&str>,
    extra_manual: Option<&str>,
    screenscraper_manual: Option<&Path>,
    gog_extras_root: Option<&Path>,
) -> ManualDiscovery {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut missing_custom = None;

    if let Some(raw) = custom_manual.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if !push_validated(&mut out, &mut seen, &p, ManualSource::Custom) {
            missing_custom = Some(p);
        }
    }

    if let Some(raw) = extra_manual.map(str::trim).filter(|s| !s.is_empty()) {
        let src = if game.exo_collection.is_some() {
            ManualSource::Exo
        } else {
            ManualSource::ScreenScraper
        };
        push_validated(&mut out, &mut seen, Path::new(raw), src);
    }

    if let Some(ss) = screenscraper_manual {
        push_validated(&mut out, &mut seen, ss, ManualSource::ScreenScraper);
    }

    if let Some(extras_root) = gog_extras_root {
        let game_extras = extras_root.join(irori_core::paths::sanitize(&game.title));
        scan_gog_extras_dir(&game_extras, &mut out, &mut seen);
    }

    if game.is_installed {
        let is_shared_rom = game.runner() == Runner::Emulation
            && game.exo_collection.is_none()
            && game.system.as_deref() != Some("scummvm");
        if is_shared_rom {
            scan_rom_sidecars(game, &mut out, &mut seen);
        } else if let Some(install_dir) = game.install_path() {
            scan_game_install_dir(game, &install_dir, &mut out, &mut seen);
        }
    }

    out.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| {
                irori_core::game::sort_key(&a.display_name)
                    .cmp(&irori_core::game::sort_key(&b.display_name))
            })
    });
    ManualDiscovery {
        entries: out,
        missing_custom,
    }
}

/// Read up to `MAX_INAPP_TEXT_BYTES` of a validated text manual off-thread.
pub(crate) fn read_manual_text_sync(path: &Path) -> Result<ManualTextContent> {
    let (canonical, kind, size) = validate_manual_path(path)?;
    if kind != ManualKind::Text {
        bail!(
            "Manual is not a plain-text document: {}",
            canonical.display()
        );
    }
    let file = File::open(&canonical)
        .with_context(|| format!("opening manual {}", canonical.display()))?;
    let mut buf = Vec::with_capacity(size.min(MAX_INAPP_TEXT_BYTES) as usize);
    file.take(MAX_INAPP_TEXT_BYTES)
        .read_to_end(&mut buf)
        .with_context(|| format!("reading manual {}", canonical.display()))?;
    Ok(ManualTextContent {
        text: decode_manual_text_bytes(&buf),
        truncated: size > MAX_INAPP_TEXT_BYTES,
    })
}

/// Collect validated sibling image manuals in the same folder when opening a
/// scanned image manual, sorted naturally so the viewer can flip pages.
pub(crate) fn manual_image_siblings_sync(path: &Path) -> Vec<PathBuf> {
    let Ok((canonical, ManualKind::Image, _)) = validate_manual_path(path) else {
        return Vec::new();
    };
    let Some(parent) = canonical.parent() else {
        return vec![canonical];
    };
    let Ok(read) = std::fs::read_dir(parent) else {
        return vec![canonical];
    };
    let mut pages = Vec::new();
    for entry in read.flatten().take(MAX_SCAN_ENTRIES) {
        let p = entry.path();
        if classify_ext(&p) == Some(ManualKind::Image)
            && let Ok((c, ManualKind::Image, _)) = validate_manual_path(&p)
        {
            pages.push(c);
        }
    }
    if !pages.contains(&canonical) {
        pages.push(canonical);
    }
    pages.sort_by(|a, b| {
        irori_core::game::sort_key(&display_name_of(a))
            .cmp(&irori_core::game::sort_key(&display_name_of(b)))
    });
    pages
}
