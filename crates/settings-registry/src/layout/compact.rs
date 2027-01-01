//! Adjacent independent controls, after platform and visibility filtering.
use crate::{FieldKind, FieldSpec};
const GROUPS: &[&[&str]] = &[
    &[
        "startInConsoleMode",
        "iroriUi.bigPictureInGameMode",
        "iroriUi.bigPictureOnController",
    ],
    &["iroriAchievementNotices", "iroriAchievementToast.overGame"],
    &[
        "iroriUi.libraryBackground",
        "iroriUi.libraryBackgroundPicture",
    ],
    &[
        "addDesktopShortcuts",
        "addStartMenuShortcuts",
        "addSteamShortcuts",
    ],
    &["iroriUi.quickLaunchShortcut", "panel.quick_launch"],
    &["iroriBigPicture.sounds", "iroriBigPicture.soundVolume"],
    &["iroriBigPicture.idleMinutes", "iroriBigPicture.idleScreen"],
    &[
        "iroriAmbientMedia.gamePreviews",
        "iroriAmbientMedia.previewDelayMs",
    ],
    &[
        "iroriAmbientMedia.previewSound",
        "iroriAmbientMedia.previewVolume",
    ],
    &[
        "iroriAmbientMedia.collectionMusic",
        "iroriAmbientMedia.themeMusic",
    ],
    &["iroriUi.showAgeRatings", "iroriUi.ageRatingBoard"],
    &["autoInstallDxvk", "iroriDxvkVersion"],
    &["autoInstallVkd3d", "iroriVkd3dVersion"],
    &["iroriUseDxmt", "iroriDxmtVersion"],
    &["eacRuntime", "battlEyeRuntime"],
];

// Preserve the first visible member's position, including when platform filters
// leave only one destination. The executable icon belongs after the destinations.
pub fn groups<'a>(
    fields: &'a [&'static FieldSpec],
) -> impl Iterator<Item = &'a [&'static FieldSpec]> {
    fields.chunk_by(|a, b| {
        GROUPS
            .iter()
            .any(|g| g.contains(&a.path) && g.contains(&b.path))
    })
}

// Version controls need room for long component names and per-game overrides.
pub fn version_switch(path: &str) -> bool {
    matches!(
        path,
        "autoInstallDxvk" | "autoInstallVkd3d" | "iroriUseDxmt"
    )
}

/// Preferred allocation in rems before wrapping a group.
pub fn basis(f: &FieldSpec) -> f32 {
    let path = f.path;
    match f.kind {
        FieldKind::Toggle if version_switch(path) => 12.,
        FieldKind::Toggle => 10.,
        FieldKind::Text(_) if f.path == "iroriUi.libraryBackgroundPicture" => 16.,
        FieldKind::Text(_) => 9.,
        FieldKind::Choice(_) => 12.,
        FieldKind::Custom(crate::CustomKind::ToolVersion(_) | crate::CustomKind::DxmtVersion) => {
            12.
        }
        _ => 14.,
    }
}
