//! Dry-run backup previews and save-folder resolution via Ludusavi.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;

use crate::client::{FileReport, Ludusavi, Operation, Shared, parse_operation};
use crate::custom::CustomConfig;

/// The folders a command reads or writes besides Ludusavi's own.
pub(crate) fn shared<'a>(
    wine_prefix: Option<&'a Path>,
    folder: Option<&'a Path>,
) -> Vec<Shared<'a>> {
    let prefix = wine_prefix.map(|path| Shared {
        path,
        create: false,
    });
    let folder = folder.map(|path| Shared { path, create: true });
    prefix.into_iter().chain(folder).collect()
}

pub(crate) fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

impl Ludusavi {
    /// Preview which save files Ludusavi finds for `title` without writing any
    /// backup.
    pub async fn preview_backup(
        &self,
        title: &str,
        wine_prefix: Option<&Path>,
        cancel: CancellationToken,
    ) -> Result<Operation> {
        self.preview_backup_with_config(title, wine_prefix, None, cancel)
            .await
    }

    /// Preview which save files Ludusavi finds for `title`, optionally reading
    /// a temporary configuration folder (holding `customGames` folders) and
    /// sharing extra directories with a Flatpak Ludusavi.
    pub async fn preview_backup_with_config(
        &self,
        title: &str,
        wine_prefix: Option<&Path>,
        custom: Option<CustomConfig<'_>>,
        cancel: CancellationToken,
    ) -> Result<Operation> {
        let mut args = os(&["backup", "--api", "--preview"]);
        if let Some(prefix) = wine_prefix {
            args.push("--wine-prefix".into());
            args.push(prefix.into());
        }
        args.push("--".into());
        args.push(title.into());
        let mut shared_paths = shared(wine_prefix, None);
        let spec = match custom {
            Some(cfg) => {
                for dir in cfg.shared {
                    shared_paths.push(Shared {
                        path: dir.as_path(),
                        create: false,
                    });
                }
                shared_paths.push(Shared {
                    path: cfg.dir,
                    create: false,
                });
                self.spec_with_config(cfg.dir, args, &shared_paths)
            }
            None => self.spec(args, &shared_paths),
        };
        let json = self.call_spec(spec, Some(cancel)).await?;
        parse_operation(&json, title)
    }
}

/// Pick the best save directory from Ludusavi's reported save files.
///
/// Computes the deepest common parent directory across non-ignored files. If
/// files span unrelated roots (e.g. both Documents and ProgramData so the
/// common ancestor collapses to a drive root or home folder), falls back to
/// the parent directory of the largest reported file.
pub fn common_save_dir(files: &[FileReport]) -> Option<PathBuf> {
    let mut candidates: Vec<(PathBuf, u64)> = files
        .iter()
        .filter(|f| !f.ignored && !f.path.trim().is_empty())
        .filter_map(|f| {
            let parent = Path::new(&f.path).parent()?;
            if parent.as_os_str().is_empty() {
                return None;
            }
            Some((parent.to_path_buf(), f.bytes))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }

    let mut common: Vec<Component<'_>> = candidates[0].0.components().collect();
    for (dir, _) in &candidates[1..] {
        let mut matched = 0usize;
        for (a, b) in common.iter().zip(dir.components()) {
            if component_eq(a, &b) {
                matched += 1;
            } else {
                break;
            }
        }
        common.truncate(matched);
    }

    let normal_depth = common
        .iter()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normal_depth >= 3 || candidates.len() == 1 {
        let path: PathBuf = common.into_iter().collect();
        if !path.as_os_str().is_empty() {
            return Some(path);
        }
    }

    // Disjoint save roots: open the directory holding the largest save file.
    candidates.sort_by_key(|c| std::cmp::Reverse(c.1));
    Some(candidates.remove(0).0)
}

fn component_eq(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) {
        match (a, b) {
            (Component::Normal(x), Component::Normal(y)) => x
                .to_string_lossy()
                .eq_ignore_ascii_case(&y.to_string_lossy()),
            (Component::Prefix(x), Component::Prefix(y)) => x
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&y.as_os_str().to_string_lossy()),
            _ => a == b,
        }
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Change;

    fn file(path: &str, bytes: u64, ignored: bool) -> FileReport {
        FileReport {
            path: path.into(),
            bytes,
            change: Change::New,
            failed: false,
            ignored,
            error: None,
        }
    }

    #[test]
    fn empty_and_ignored_files_return_none() {
        assert_eq!(common_save_dir(&[]), None);
        assert_eq!(
            common_save_dir(&[file("/home/u/.local/share/Game/save.dat", 10, true)]),
            None
        );
    }

    #[test]
    fn single_file_returns_its_parent_folder() {
        let dir = common_save_dir(&[file("/home/u/Saves/Game/slot1.sav", 512, false)]);
        assert_eq!(dir, Some(PathBuf::from("/home/u/Saves/Game")));
    }

    #[test]
    fn nested_subfolders_collapse_to_deepest_common_save_root() {
        let dir = common_save_dir(&[
            file("/home/u/Saves/Game/Slot1/data.sav", 100, false),
            file("/home/u/Saves/Game/Slot2/data.sav", 200, false),
        ]);
        assert_eq!(dir, Some(PathBuf::from("/home/u/Saves/Game")));
    }

    #[test]
    fn disjoint_roots_fall_back_to_largest_save_folder() {
        let dir = common_save_dir(&[
            file("/etc/game/config.ini", 32, false),
            file("/home/u/.local/share/MyGame/Saves/main.sav", 4096, false),
        ]);
        assert_eq!(
            dir,
            Some(PathBuf::from("/home/u/.local/share/MyGame/Saves"))
        );
    }
}
