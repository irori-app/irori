//! Folder shuffle queue, saved playback positions, and path display helpers.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::SharedString;
use irori_core::GameId;
use irori_services::CategoryRef;

pub(super) use irori_core::game::FolderQueue;

use super::MusicSourceKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BgmSource {
    Collection(CategoryRef),
    Global,
    Theme(GameId),
    PackAmbient(String),
}

impl BgmSource {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Collection(CategoryRef::Manual(n)) => format!("col:m:{n}"),
            Self::Collection(CategoryRef::Smart(id)) => format!("col:s:{id}"),
            Self::Global => "global".into(),
            Self::Theme(id) => format!("theme:{}", id.key()),
            Self::PackAmbient(id) => format!("pack_ambient:{id}"),
        }
    }

    pub(super) fn kind(&self) -> MusicSourceKind {
        match self {
            Self::Theme(id) => MusicSourceKind::Theme(id.clone()),
            Self::Collection(_) => MusicSourceKind::Collection,
            Self::Global => MusicSourceKind::Global,
            Self::PackAmbient(_) => MusicSourceKind::PackAmbient,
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
