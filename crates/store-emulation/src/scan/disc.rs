//! Disc-image track parsing, playlist generation, and DOS executable discovery.

use std::path::{Path, PathBuf};

use super::{extension, is_dos_helper, is_dos_program, stem_of};

/// The program that starts the DOS game in `folder`: its DOSBox config if it
/// has one, else the one program that isn't an installer, preferring one
/// named like the folder.
pub fn dos_program(folder: &Path) -> Option<PathBuf> {
    fn programs(dir: &Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        out.sort();
        out
    }
    let top = programs(folder);
    if let Some(conf) = top.iter().find(|p| extension(p).as_deref() == Some("conf")) {
        return Some(conf.clone());
    }
    let wanted = folder
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let pick = |list: &[PathBuf]| -> Option<PathBuf> {
        let runnable: Vec<&PathBuf> = list
            .iter()
            .filter(|p| is_dos_program(p) && !is_dos_helper(p))
            .collect();
        runnable
            .iter()
            .find(|p| {
                let s = stem_of(p).to_lowercase();
                !s.is_empty() && (wanted.starts_with(&s) || s.starts_with(&wanted))
            })
            .or_else(|| {
                runnable
                    .iter()
                    .find(|p| extension(p).as_deref() != Some("bat"))
            })
            .or(runnable.first())
            .map(|p| (*p).clone())
    };
    pick(&top).or_else(|| {
        top.iter()
            .filter(|p| p.is_dir())
            .find_map(|sub| pick(&programs(sub)))
    })
}

/// Join a relative track/playlist reference onto `dir`, normalising `/` and
/// `\` separators and dropping redundant `.` segments so lookups match paths
/// produced by `read_dir` across platforms.
fn join_owned_rel(dir: &Path, entry: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    for part in entry.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        path.push(part);
    }
    path
}

/// Track files a cue sheet lists.
pub(super) fn cue_tracks(cue: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(cue) else {
        return Vec::new();
    };
    let dir = cue.parent().unwrap_or(Path::new("."));
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix("FILE ")?;
            let name = match rest.strip_prefix('"') {
                Some(r) => r.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            Some(join_owned_rel(dir, name))
        })
        .collect()
}

/// Track files a Dreamcast `.gdi` lists: after the track count, one line per
/// track of `number start type sector-size file offset`, the file quoted when
/// its name holds spaces.
pub(super) fn gdi_tracks(gdi: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(gdi) else {
        return Vec::new();
    };
    let dir = gdi.parent().unwrap_or(Path::new("."));
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut rest = line.trim();
            // Number, start sector, type and sector size come first.
            for _ in 0..4 {
                rest = rest.split_once(char::is_whitespace)?.1.trim_start();
            }
            let name = match rest.strip_prefix('"') {
                Some(r) => r.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            (!name.is_empty()).then(|| join_owned_rel(dir, name))
        })
        .collect()
}

/// Files an `.m3u` playlist lists (stripping optional RetroArch `|label` suffixes).
pub(crate) fn playlist_entries(m3u: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(m3u) else {
        return Vec::new();
    };
    let dir = m3u.parent().unwrap_or(Path::new("."));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split('|').next().unwrap_or(l).trim())
        .filter(|l| !l.is_empty())
        .map(|l| join_owned_rel(dir, l))
        .collect()
}

pub(super) fn write_playlist(dir: &Path, app_name: &str, discs: &[PathBuf]) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{app_name}.m3u"));
    let text: String = discs.iter().map(|d| format!("{}\n", d.display())).collect();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        irori_core_io::json_store::write_bytes(&path, text.as_bytes()).ok()?;
    }
    Some(path)
}
