use super::*;
use crate::validate::read_bounded_no_symlink;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MAX_DRAFT: usize = 12 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    draft: Draft,
    controls: BTreeMap<Target, String>,
    files: Vec<Resource>,
    allow_remix: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Resource {
    kind: Media,
    credit: String,
    license: String,
    data: String,
}

impl Design {
    pub(super) fn check(&self) -> Result<()> {
        let d = &self.draft;
        ensure!(
            d.name.is_empty() || super::super::label(&d.name, 60),
            "name"
        );
        d.desktop.check()?;
        d.screen.check()?;
        for s in [&d.desktop.seed, &d.screen.seed] {
            for color in [
                &s.background,
                &s.surface,
                &s.accent,
                &s.foreground,
                s.effective_highlight(),
            ] {
                ensure!(
                    color.len() == 7
                        && color.starts_with('#')
                        && color.bytes().skip(1).all(|v| v.is_ascii_hexdigit()),
                    "color"
                );
            }
        }
        ensure!(
            self.controls
                .iter()
                .all(|(&k, v)| k != Target::Setting && super::super::label(v, 60)),
            "invalid option"
        );
        let mut paths = HashSet::new();
        ensure!(
            self.files.iter().all(|a| paths.insert(a.kind().path())),
            "duplicate resource"
        );
        Ok(())
    }

    /// A user-chosen project file is distinct from a release. No paths, user
    /// profile, original settings or undo history are included.
    pub fn save_new(&self, path: &Path) -> Result<()> {
        self.check()?;
        let saved = Saved {
            version: 1,
            draft: self.draft.clone(),
            controls: self.controls.clone(),
            allow_remix: self.allow_remix,
            files: self
                .files
                .iter()
                .map(|a| Resource {
                    kind: a.kind(),
                    credit: a.credit().into(),
                    license: a.license().into(),
                    data: STANDARD.encode(&a.data),
                })
                .collect(),
        };
        let bytes = serde_json::to_vec(&saved)?;
        ensure!(bytes.len() <= MAX_DRAFT, "draft too large");
        super::super::transfer::save_new(path, &bytes)
    }

    /// Choosing a draft does not authorize redistributing the included media.
    /// A caller can always open just the visual settings and replace the files.
    pub fn load(path: &Path, include_licensed_files: bool) -> Result<Self> {
        let bytes = read_bounded_no_symlink(path, MAX_DRAFT)?;
        let raw: Saved = serde_json::from_slice(&bytes)?;
        ensure!(raw.version == 1, "unsupported draft");
        ensure!(raw.files.len() <= 5, "too many files");
        let mut d = Self::new(raw.draft);
        d.controls = raw.controls;
        d.allow_remix = raw.allow_remix;
        if include_licensed_files {
            for file in raw.files {
                ensure!(
                    file.data.len() <= file.kind.limit().div_ceil(3) * 4,
                    "resource too large"
                );
                d.files.push(Attachment::checked(
                    file.kind,
                    STANDARD.decode(file.data)?,
                    &file.credit,
                    &file.license,
                )?);
            }
        }
        d.check()?;
        Ok(d)
    }
}
