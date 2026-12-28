//! No implicit file lookup. Each attachment contains the bytes currently being
//! reviewed. Editing or replacing a file on disk cannot alter those bytes.
use super::label;
use crate::{PackManifest, WavKind, archive::MAX_ASSET_BYTES, validate::read_bounded_no_symlink};
use anyhow::{Context as _, Result, ensure};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Media {
    Wallpaper,
    Font,
    PlayIcon,
    AcceptGlyph,
    MoveCue,
}

impl Media {
    pub fn path(self) -> &'static str {
        match self {
            Self::Wallpaper => "wallpaper.png",
            Self::Font => "fonts/display.ttf",
            Self::PlayIcon => "icons/play.svg",
            Self::AcceptGlyph => "glyphs/xbox/a.svg",
            Self::MoveCue => "sounds/move.wav",
        }
    }

    pub(super) fn limit(self) -> usize {
        match self {
            Self::Wallpaper => MAX_ASSET_BYTES as usize,
            Self::Font => crate::MAX_FONT_FILE_BYTES,
            Self::PlayIcon | Self::AcceptGlyph => crate::MAX_SVG_BYTES,
            Self::MoveCue => WavKind::Cue.max_bytes(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    kind: Media,
    credit: String,
    license: String,
    pub(super) data: Arc<[u8]>,
}

impl Attachment {
    /// User-chosen file only. Run on a worker after a positive rights decision.
    pub fn read(
        kind: Media,
        path: &Path,
        credit: &str,
        license: &str,
        may_redistribute: bool,
    ) -> Result<Self> {
        ensure!(may_redistribute, "confirm redistribution rights");
        Self::checked(
            kind,
            read_bounded_no_symlink(path, kind.limit())?,
            credit,
            license,
        )
    }

    pub(super) fn checked(
        kind: Media,
        mut bytes: Vec<u8>,
        credit: &str,
        license: &str,
    ) -> Result<Self> {
        ensure!(
            label(credit, 96) && label(license, 64),
            "license and credits"
        );
        ensure!(bytes.len() <= kind.limit(), "asset too large");
        match kind {
            Media::Wallpaper => bytes = crate::submission::preview(&bytes)?,
            Media::PlayIcon | Media::AcceptGlyph => {
                crate::validate_svg_bytes(&bytes)?;
                let document = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
                // Source editor metadata can carry account names and paths.
                for node in document.descendants() {
                    ensure!(
                        !node.is_comment()
                            && !node.is_pi()
                            && (!node.is_text() || node.text().is_none_or(|s| s.trim().is_empty()))
                            && !matches!(
                                node.tag_name().name(),
                                "metadata" | "namedview" | "script"
                            ),
                        "use plain SVG without metadata"
                    );
                    ensure!(
                        node.attributes()
                            .all(|attr| !attr.value().contains(['/', '\\', ':'])),
                        "use plain SVG without links"
                    );
                }
            }
            Media::Font => {
                crate::validate_font_bytes(&bytes)?;
                ensure!(bytes.starts_with(&[0, 1, 0, 0]), "choose a TrueType font");
            }
            Media::MoveCue => {
                let meta = crate::validate_wav_bytes(&bytes, WavKind::Cue)?;
                // Only a canonical, metadata-free PCM header and sample buffer.
                ensure!(
                    bytes.get(12..20) == Some(b"fmt \x10\0\0\0")
                        && bytes.get(36..40) == Some(b"data")
                        && bytes.len() == 44 + meta.data_bytes as usize,
                    "export plain PCM without metadata"
                );
            }
        }
        ensure!(bytes.len() <= kind.limit(), "asset too large");
        Ok(Self {
            kind,
            credit: credit.trim().to_owned(),
            license: license.trim().to_owned(),
            data: bytes.into(),
        })
    }

    pub fn kind(&self) -> Media {
        self.kind
    }
    pub fn credit(&self) -> &str {
        &self.credit
    }
    pub fn license(&self) -> &str {
        &self.license
    }
    pub fn size(&self) -> usize {
        self.data.len()
    }
}

pub(super) fn declare(m: &mut PackManifest, attachments: &[Attachment]) -> Result<()> {
    let mut credits = BTreeMap::new();
    for file in attachments {
        let path = file.kind.path();
        let old = credits.insert(path, json!({"license":file.license,"credit":file.credit}));
        ensure!(old.is_none(), "duplicate media");
        match file.kind {
            Media::Wallpaper => {
                let image = || crate::WallpaperSpec::Image {
                    path: path.into(),
                    fit: Some("cover".into()),
                    opacity: None,
                    blur_px: None,
                    dim: None,
                };
                if let Some(d) = &mut m.desktop {
                    d.wallpaper = Some(image());
                }
                if let Some(b) = &mut m.bigpicture {
                    b.background = Some(image());
                }
            }
            Media::Font => {
                m.assets.fonts.push(path.into());
                if let Some(d) = &mut m.desktop {
                    d.font = Some(path.into());
                }
                if let Some(b) = &mut m.bigpicture {
                    b.font = Some(path.into());
                }
            }
            Media::PlayIcon => {
                m.desktop.as_ref().context("play icon needs Desktop")?;
            }
            Media::AcceptGlyph | Media::MoveCue => {
                m.bigpicture
                    .as_ref()
                    .context("glyphs and sounds need Big Screen")?;
            }
        }
    }
    if !credits.is_empty() {
        m.extra.insert("asset_credits".into(), json!(credits));
    }
    Ok(())
}
