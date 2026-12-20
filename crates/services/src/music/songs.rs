//! The songs in a game's music folder: which files count, which one is the
//! main song (it plays first), and adding and removing them.
//!
//! The main song is remembered in [`MAIN_FILE`] inside the folder itself,
//! so it travels with the folder when the user copies it. Without it, or
//! when the file it names is gone, the first song by name leads.
//!
//! Everything here touches the disk: call it off the UI thread.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

/// The kinds of file played as music, as the end of their name (lowercase).
/// ffmpeg decodes more, but these are the ones people keep songs in.
pub const SONG_SUFFIXES: &[&str] = &[
    ".mp3", ".ogg", ".opus", ".flac", ".wav", ".m4a", ".aac", ".wma",
];

/// Remembers the main song, by file name.
const MAIN_FILE: &str = "music.json";

/// How many times, and how far apart, removing a song is tried. On Windows
/// a song still being read can't be moved: the music fading out keeps it
/// open for a moment after it was told to stop.
const REMOVE_ATTEMPTS: u32 = 6;
const REMOVE_RETRY: Duration = Duration::from_millis(500);

#[derive(Debug, Default, Serialize, Deserialize)]
struct MainSong {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    main: Option<String>,
}

/// One of a game's songs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    /// Its file name in the game's music folder.
    pub file_name: String,
    /// It plays first.
    pub main: bool,
}

/// Whether `path` names a song file, by its extension.
pub fn is_song(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .is_some_and(|name| SONG_SUFFIXES.iter().any(|s| name.ends_with(s)))
}

/// The song files in `folder`, by name. A missing folder has none.
pub fn songs_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut songs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| is_song(path) && path.is_file())
        .collect();
    songs.sort_by_key(|path| path.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    songs
}

/// The songs in `folder` in the order they are offered: the main song
/// first, then the rest by name.
pub fn playlist(folder: &Path) -> Vec<PathBuf> {
    let mut songs = songs_in(folder);
    if let Some(main) = main_song(folder)
        && let Some(at) = songs.iter().position(|p| file_name(p) == main)
    {
        let song = songs.remove(at);
        songs.insert(0, song);
    }
    songs
}

/// The songs in `folder` as the music dialog lists them.
pub fn list(folder: &Path) -> Vec<Song> {
    playlist(folder)
        .iter()
        .enumerate()
        .map(|(ix, path)| Song {
            file_name: file_name(path),
            main: ix == 0,
        })
        .collect()
}

/// The main song's file name, when one was chosen.
fn main_song(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(MAIN_FILE)).ok()?;
    match serde_json::from_str::<MainSong>(&text) {
        Ok(saved) => saved.main,
        Err(e) => {
            tracing::warn!(
                "game music: unreadable {MAIN_FILE} in {}: {e}",
                folder.display()
            );
            None
        }
    }
}

/// Make `song` (a file name in `folder`) the main song.
pub fn set_main(folder: &Path, song: &str) -> Result<()> {
    let path = song_path(folder, song)?;
    if !path.is_file() {
        bail!("{song} isn't in the game's music folder");
    }
    write_main(folder, Some(song.to_owned()))
}

fn write_main(folder: &Path, main: Option<String>) -> Result<()> {
    let path = folder.join(MAIN_FILE);
    let text = serde_json::to_string_pretty(&MainSong { main })?;
    std::fs::write(&path, text).with_context(|| format!("couldn't write {}", path.display()))
}

/// Copy the songs among `sources` into `folder` (created if needed),
/// leaving the originals where they are. A folder among `sources` gives
/// the songs directly inside it, not its subfolders, so dropping a large
/// folder by mistake copies little. A name already taken gets a number:
/// "Theme (2).mp3". Songs already in `folder` are left alone. Answers how
/// many were copied.
pub fn add(folder: &Path, sources: &[PathBuf]) -> Result<usize> {
    std::fs::create_dir_all(folder)
        .with_context(|| format!("couldn't create {}", folder.display()))?;
    let songs: Vec<PathBuf> = sources
        .iter()
        .flat_map(|source| {
            if source.is_dir() {
                songs_in(source)
            } else if is_song(source) {
                vec![source.clone()]
            } else {
                Vec::new()
            }
        })
        .collect();
    let mut copied = 0;
    for source in &songs {
        if source.parent() == Some(folder) {
            continue;
        }
        let Some(name) = source.file_name() else {
            continue;
        };
        let target = free_name(folder, Path::new(name));
        std::fs::copy(source, &target).with_context(|| {
            format!("couldn't copy {} to {}", source.display(), target.display())
        })?;
        copied += 1;
    }
    Ok(copied)
}

/// `name` in `folder`, numbered until no file has it.
fn free_name(folder: &Path, name: &Path) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    let stem = name
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}){extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

/// Remove `song` (a file name in `folder`) with `trash`, which moves it to
/// the system's trash and answers `false` where there is none; then it is
/// deleted, as it is only Irori's copy. When it was the main song, the next
/// by name leads from now on.
pub fn remove(folder: &Path, song: &str, trash: impl Fn(&Path) -> Result<bool>) -> Result<()> {
    let path = song_path(folder, song)?;
    let mut attempt = 1;
    let trashed = loop {
        match trash(&path) {
            Ok(trashed) => break trashed,
            Err(e) if attempt < REMOVE_ATTEMPTS => {
                tracing::debug!("game music: removing {song} again soon: {e:#}");
                attempt += 1;
                std::thread::sleep(REMOVE_RETRY);
            }
            Err(e) => return Err(e).with_context(|| format!("couldn't remove {song}")),
        }
    };
    if !trashed {
        std::fs::remove_file(&path).with_context(|| format!("couldn't delete {song}"))?;
    }
    if main_song(folder).as_deref() == Some(song) {
        write_main(folder, None)?;
    }
    Ok(())
}

/// `song` in `folder`, refusing anything but a plain file name.
fn song_path(folder: &Path, song: &str) -> Result<PathBuf> {
    if Path::new(song).file_name().and_then(|n| n.to_str()) != Some(song) {
        bail!("{song:?} isn't a song's file name");
    }
    Ok(folder.join(song))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        list(folder).into_iter().map(|s| s.file_name).collect()
    }

    fn touch(folder: &Path, names: &[&str]) {
        for name in names {
            std::fs::write(folder.join(name), b"").unwrap();
        }
    }

    #[test]
    fn only_song_files_count_sorted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        touch(
            dir.path(),
            &["b.OGG", "A.mp3", "cover.jpg", "notes.txt", "c.flac"],
        );
        std::fs::create_dir(dir.path().join("d.mp3")).unwrap();
        assert_eq!(names(dir.path()), ["A.mp3", "b.OGG", "c.flac"]);
        assert!(songs_in(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn the_main_song_leads_and_is_forgotten_when_its_file_goes() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["a.mp3", "b.mp3", "c.mp3"]);
        set_main(dir.path(), "c.mp3").unwrap();
        let songs = list(dir.path());
        assert_eq!(names(dir.path()), ["c.mp3", "a.mp3", "b.mp3"]);
        assert!(songs.first().unwrap().main);
        assert!(songs.iter().skip(1).all(|s| !s.main));

        // Removed some other way: the first by name leads again.
        std::fs::remove_file(dir.path().join("c.mp3")).unwrap();
        assert_eq!(names(dir.path()), ["a.mp3", "b.mp3"]);
        assert!(set_main(dir.path(), "c.mp3").is_err());
    }

    #[test]
    fn adding_copies_songs_without_overwriting_or_moving_them() {
        let source = tempfile::tempdir().unwrap();
        touch(source.path(), &["Theme.mp3", "cover.jpg"]);
        std::fs::write(source.path().join("Theme.mp3"), b"new").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("game");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("Theme.mp3"), b"old").unwrap();

        let sources = [
            source.path().join("Theme.mp3"),
            source.path().join("cover.jpg"),
            folder.join("Theme.mp3"),
        ];
        assert_eq!(add(&folder, &sources).unwrap(), 1);
        assert_eq!(names(&folder), ["Theme (2).mp3", "Theme.mp3"]);
        assert_eq!(std::fs::read(folder.join("Theme.mp3")).unwrap(), b"old");
        assert_eq!(std::fs::read(folder.join("Theme (2).mp3")).unwrap(), b"new");
        assert!(
            source.path().join("Theme.mp3").exists(),
            "the original stays"
        );
    }

    #[test]
    fn a_folder_adds_the_songs_directly_inside_it() {
        let source = tempfile::tempdir().unwrap();
        touch(source.path(), &["a.mp3", "b.flac", "cover.jpg"]);
        let disc2 = source.path().join("Disc 2");
        std::fs::create_dir(&disc2).unwrap();
        touch(&disc2, &["c.mp3"]);
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            add(folder.path(), &[source.path().to_path_buf()]).unwrap(),
            2
        );
        assert_eq!(names(folder.path()), ["a.mp3", "b.flac"]);
    }

    #[test]
    fn removing_the_main_song_hands_the_lead_to_the_next() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["a.mp3", "b.mp3"]);
        set_main(dir.path(), "b.mp3").unwrap();
        // No trash here: the copy is deleted.
        remove(dir.path(), "b.mp3", |_| Ok(false)).unwrap();
        assert_eq!(names(dir.path()), ["a.mp3"]);
        assert!(list(dir.path()).first().unwrap().main);
    }

    #[test]
    fn removing_tries_again_while_the_song_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), &["a.mp3"]);
        let tries = Cell::new(0);
        remove(dir.path(), "a.mp3", |path| {
            tries.set(tries.get() + 1);
            if tries.get() < 2 {
                bail!("in use");
            }
            std::fs::remove_file(path)?;
            Ok(true)
        })
        .unwrap();
        assert_eq!(tries.get(), 2);
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn only_plain_file_names_can_be_removed_or_made_main() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.mp3");
        std::fs::write(&outside, b"").unwrap();
        let folder = dir.path().join("game");
        std::fs::create_dir(&folder).unwrap();
        assert!(remove(&folder, "../outside.mp3", |_| Ok(false)).is_err());
        assert!(set_main(&folder, "../outside.mp3").is_err());
        assert!(outside.exists());
    }
}
