//! Folder shuffle queue, saved playback positions, and path display helpers.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services::CategoryRef;

pub(super) use irori_core::game::FolderQueue;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BgmSource {
    Collection(CategoryRef),
    Global,
    Theme(GameId),
}

impl BgmSource {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Collection(CategoryRef::Manual(n)) => format!("col:m:{n}"),
            Self::Collection(CategoryRef::Smart(id)) => format!("col:s:{id}"),
            Self::Global => "global".into(),
            Self::Theme(id) => format!("theme:{}", id.key()),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct SavedPos {
    pub(super) track: PathBuf,
    pub(super) offset: Duration,
    pub(super) duration: Option<Duration>,
}

/// Format a path's display name (filename or folder name).
pub fn display_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|n| SharedString::from(n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| SharedString::from(path.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_queue_never_repeats_last_track_across_reshuffle() {
        let tracks: Vec<PathBuf> = (0..3).map(|i| PathBuf::from(format!("/{i}.mp3"))).collect();
        let mut q = FolderQueue::new(tracks);
        let mut prev = None;
        for _ in 0..30 {
            let cur = q.next_track().unwrap();
            assert_ne!(prev.as_ref(), Some(&cur));
            prev = Some(cur);
        }
    }
}
