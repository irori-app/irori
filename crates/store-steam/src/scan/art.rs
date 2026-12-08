use std::path::{Path, PathBuf};

use super::LocalArt;

/// File names Steam uses for each image, best first.
const COVER_NAMES: [&str; 3] = [
    "library_600x900_2x.jpg",
    "library_600x900.jpg",
    "library_capsule.jpg",
];
const HERO_NAMES: [&str; 1] = ["library_hero.jpg"];
const LOGO_NAMES: [&str; 1] = ["logo.png"];
const HEADER_NAMES: [&str; 2] = ["library_header.jpg", "header.jpg"];

/// The cached art of `app_id`. Blocking: one folder listing per app.
pub(crate) fn local_art(steam_dir: &Path, app_id: &str) -> LocalArt {
    let root = steam_dir.join("appcache").join("librarycache").join(app_id);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return LocalArt::default();
    };
    // (name, modified, path) of every image in the folder and one level down.
    let mut files: Vec<(String, std::time::SystemTime, PathBuf)> = Vec::new();
    let mut add = |path: PathBuf| {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return;
        };
        let modified = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        files.push((name, modified, path));
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            for inner in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                add(inner.path());
            }
        } else {
            add(path);
        }
    }
    // The newest file of the best-ranked name: Steam leaves older versions
    // of an image behind when it fetches a new one.
    let pick = |names: &[&str]| {
        names.iter().find_map(|wanted| {
            files
                .iter()
                .filter(|(name, _, _)| name == wanted)
                .max_by_key(|(_, modified, _)| *modified)
                .map(|(_, _, path)| path.clone())
        })
    };
    LocalArt {
        cover: pick(&COVER_NAMES),
        hero: pick(&HERO_NAMES),
        logo: pick(&LOGO_NAMES),
        header: pick(&HEADER_NAMES),
    }
}
