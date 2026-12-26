//! Mounted-drive and configured-library-folder probing for the 10-foot file picker.

use std::path::PathBuf;

use gpui_kit::SharedString;
use irori_ui::models;

#[derive(Debug, Clone)]
pub(crate) struct DriveChoice {
    pub(crate) label: SharedString,
    pub(crate) path: PathBuf,
    pub(crate) free: Option<u64>,
}

/// Deduplicated list of `first` followed by all configured library folders.
pub(in crate::view) fn configured_install_folders(
    first: PathBuf,
    cx: &gpui_kit::App,
) -> Vec<PathBuf> {
    let app = &models(cx).settings.read(cx).app;
    let mut configured = vec![first];
    for f in &app.library_folders {
        let p = irori_core::paths::expand_home(&f.path);
        if !configured.contains(&p) {
            configured.push(p);
        }
    }
    configured
}

/// Probe configured library folders and optionally extra mounted drives.
pub(in crate::view) fn probe_drive_choices_with_extras(
    configured: Vec<PathBuf>,
    include_extras: bool,
) -> Vec<DriveChoice> {
    let probe = irori_services::drives::probe_install_drives(&configured);
    let mut out: Vec<_> = configured
        .into_iter()
        .enumerate()
        .map(|(ix, path)| DriveChoice {
            label: probe
                .configured_labels
                .get(ix)
                .and_then(|l| l.clone())
                .unwrap_or_else(|| path.display().to_string())
                .into(),
            free: probe
                .configured_space
                .get(ix)
                .and_then(|s| s.map(|(f, _)| f)),
            path,
        })
        .collect();
    if include_extras {
        out.extend(probe.extras.into_iter().map(|extra| DriveChoice {
            label: extra.disk_label.into(),
            path: PathBuf::from(extra.suggested_base),
            free: Some(extra.free),
        }));
    }
    out
}

/// Probe configured library folders and extra mounted drives.
pub(in crate::view) fn probe_drive_choices(configured: Vec<PathBuf>) -> Vec<DriveChoice> {
    probe_drive_choices_with_extras(configured, true)
}
