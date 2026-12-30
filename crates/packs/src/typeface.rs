//! Resolve a pack font on the loading worker. No path is passed to GPUI.
//! A trial can release its files without invalidating the prepared payload.
use crate::{
    DiscoveredAssets, FontBudgetDecision, FontInfo, FontSessionBudget, MAX_FONT_FILE_BYTES,
    MAX_FONTS_PER_PACK, PackManifest, font_guard::validate_pack_fonts,
    validate::read_bounded_no_symlink,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub enum Request {
    #[default]
    Inherit,
    Builtin(String),
    Missing,
    File(Arc<Face>),
}

#[derive(Debug)]
pub struct Face {
    info: FontInfo,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Inherit,
    Builtin(String),
    Active(String),
    Unavailable,
    Restart,
}

fn sources(
    root: &Path,
    manifest: &PackManifest,
    assets: &DiscoveredAssets,
) -> Result<Vec<(PathBuf, Arc<Face>)>> {
    let mut paths = Vec::new();
    for path in manifest
        .assets
        .fonts
        .iter()
        .map(Path::new)
        .chain(assets.fonts.iter().map(PathBuf::as_path))
    {
        let clean =
            irori_core_io::archive_guard::relative_entry_path(path).context("unsafe font path")?;
        if !paths.contains(&clean) {
            ensure!(paths.len() < MAX_FONTS_PER_PACK, "too many pack fonts");
            paths.push(clean);
        }
    }
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    ensure!(
        std::fs::symlink_metadata(root)?.is_dir(),
        "invalid font root"
    );
    let mut files = Vec::with_capacity(paths.len());
    for path in &paths {
        let mut file = root.to_owned();
        for part in path.components() {
            file.push(part);
            ensure!(
                !std::fs::symlink_metadata(&file)?.is_symlink(),
                "linked font path"
            );
        }
        files.push(read_bounded_no_symlink(&file, MAX_FONT_FILE_BYTES)?);
    }
    let refs = files.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let infos = validate_pack_fonts(&refs)?;
    Ok(paths
        .into_iter()
        .zip(
            files
                .into_iter()
                .zip(infos)
                .map(|(bytes, info)| Arc::new(Face { bytes, info })),
        )
        .collect())
}

fn preference(m: &PackManifest, tv: bool) -> Option<&str> {
    if tv {
        m.bigpicture.as_ref()?.font.as_deref()
    } else {
        m.desktop.as_ref()?.font.as_deref()
    }
}

fn select(faces: &[(PathBuf, Arc<Face>)], selection: Option<&str>) -> Request {
    let Some(raw) = selection.map(str::trim).filter(|v| !v.is_empty()) else {
        return faces
            .first()
            .map(|(_, f)| Request::File(f.clone()))
            .unwrap_or_default();
    };
    if matches!(raw, "irori" | "system" | "mono" | "serif") {
        return Request::Builtin(raw.to_owned());
    }
    faces
        .iter()
        .find(|(path, face)| {
            path == Path::new(raw)
                || face
                    .info
                    .family_names
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(raw))
        })
        .map_or(Request::Missing, |(_, f)| Request::File(f.clone()))
}

pub fn prepare(
    root: &Path,
    manifest: &PackManifest,
    assets: &DiscoveredAssets,
    tv: bool,
) -> Result<Request> {
    Ok(select(
        &sources(root, manifest, assets)?,
        preference(manifest, tv),
    ))
}

pub(crate) fn inspect(
    root: &Path,
    manifest: &PackManifest,
    assets: &DiscoveredAssets,
) -> Result<[bool; 2]> {
    let faces = sources(root, manifest, assets)?;
    Ok([false, true]
        .map(|tv| !matches!(select(&faces, preference(manifest, tv)), Request::Missing)))
}

impl Request {
    /// The platform add operation can fail. Charge the session only after
    /// success, and never replace a typeface belonging to the operating system.
    pub fn activate(
        &self,
        budget: &mut FontSessionBudget,
        system: &[String],
        add: impl FnOnce(Vec<u8>) -> Result<()>,
    ) -> Status {
        let face = match self {
            Request::Inherit => return Status::Inherit,
            Request::Missing => return Status::Unavailable,
            Request::Builtin(id) => return Status::Builtin(id.clone()),
            Request::File(f) => f,
        };
        let mut next = budget.clone();
        match next.register(&face.info) {
            FontBudgetDecision::AlreadyLoaded => {}
            FontBudgetDecision::RestartRequired(_) => return Status::Restart,
            FontBudgetDecision::Accepted => {
                if face.info.family_names.iter().any(|family| {
                    system
                        .iter()
                        .any(|installed| installed.eq_ignore_ascii_case(family))
                }) {
                    return Status::Unavailable;
                }
                if let Err(e) = add(face.bytes.clone()) {
                    tracing::warn!("registering pack typeface failed: {e}");
                    return Status::Unavailable;
                }
                *budget = next;
            }
        }
        Status::Active(face.info.primary_family.clone())
    }
}

#[cfg(test)]
#[path = "typeface_tests.rs"]
mod tests;
