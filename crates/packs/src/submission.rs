//! Offline creator-to-maintainer handoff. A packet is never trusted catalog
//! data. Reviewers verify ownership and sign releases outside the client.
use crate::{
    AddonKind, RevocationEntry, RevocationSeverity, RevokedVersions, ValidationProfile, archive,
    catalog::types::ReleaseDetails, cli::CliOutput, crypto::sha256_hex, is_valid_hub_pack_id,
    validate::read_bounded_no_symlink,
};
use anyhow::{Context as _, Result, bail, ensure};
use image::{ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{Cursor, Read as _, Write as _},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_PREVIEW: usize = 4 * 1024 * 1024;
const MAX_METADATA: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    author: String,
    license: String,
    compatibility: String,
    changes: String,
    dependencies: Vec<String>,
    #[serde(default)]
    permission_purpose: String,
}

fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

pub(crate) fn attribution(author: &str, license: &str) -> Result<()> {
    crate::public_text::field("author", author)?;
    crate::public_text::field("license", license)?;
    ensure!(
        plain(author, 128)
            && !matches!(
                author.trim().to_ascii_lowercase().as_str(),
                "unknown" | "todo"
            ),
        "author: supply a public name of at most 128 bytes"
    );
    ensure!(
        plain(license, 160)
            && !matches!(
                license.trim().to_ascii_lowercase().as_str(),
                "none" | "unknown" | "todo"
            ),
        "license: include a license identifier"
    );
    Ok(())
}

impl Metadata {
    fn check(&self, id: &str, kind: AddonKind) -> Result<ReleaseDetails> {
        for (name, value) in [
            ("changes", &self.changes),
            ("permission_purpose", &self.permission_purpose),
        ] {
            crate::public_text::field(name, value)?;
        }
        attribution(&self.author, &self.license)?;
        ensure!(
            !self.changes.trim().is_empty(),
            "changes: explain this release"
        );
        ensure!(
            plain(&self.compatibility, 256)
                && self.compatibility.contains(|c: char| c.is_ascii_digit()),
            "compatibility: include an Irori version requirement such as >=1.6.8"
        );
        semver::VersionReq::parse(&self.compatibility)
            .context("compatibility: invalid Irori version requirement")?;
        ensure!(
            kind == AddonKind::Pack || !self.permission_purpose.trim().is_empty(),
            "permission_purpose: explain the extension's access or state that it needs none"
        );
        let mut seen = std::collections::BTreeSet::new();
        for dep in &self.dependencies {
            crate::catalog::requirements::dependency(id, dep, &mut seen)?;
        }
        let details = ReleaseDetails {
            license: self.license.clone(),
            compatibility: self.compatibility.clone(),
            changes: self.changes.clone(),
            dependencies: self.dependencies.clone(),
            permission_purpose: self.permission_purpose.clone(),
        };
        ensure!(
            details.is_valid(),
            "release text exceeds the catalog limits or contains invalid characters"
        );
        Ok(details)
    }
}

/// Decode a bounded static image and encode pixels only. Never include EXIF,
/// original filenames, trailing bytes or executable/vector content.
pub(crate) fn preview(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
        ),
        "preview: supply a PNG, JPEG or WebP image"
    );
    let mut limits = Limits::default();
    limits.max_alloc = Some(48 * 1024 * 1024);
    limits.max_image_width = Some(2560);
    limits.max_image_height = Some(1600);
    reader.limits(limits);
    let image = reader
        .decode()
        .context("preview: decode failed or dimensions exceed 2560 by 1600")?;
    ensure!(
        image.width() >= 320 && image.height() >= 180,
        "preview: provide at least 320 by 180 pixels"
    );
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png)?;
    let bytes = out.into_inner();
    ensure!(
        bytes.len() <= MAX_PREVIEW,
        "preview: use a smaller image to fit 4 MiB"
    );
    Ok(bytes)
}

/// A validated offline handoff. Confirmation binds the user-visible review
/// to this immutable package and image.
pub struct Packet {
    review: Value,
    files: Vec<(&'static str, Vec<u8>)>,
}

fn identity(kind: AddonKind, id: &str, version: &str) -> Result<()> {
    let ok = match kind {
        AddonKind::Pack => is_valid_hub_pack_id(id),
        AddonKind::Extension => {
            plain(id, 128)
                && id.contains('.')
                && !id.starts_with("local.")
                && id.split('.').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                })
        }
    };
    ensure!(
        ok,
        "id: use a public reverse-DNS ID without the local. prefix"
    );
    semver::Version::parse(version).context("version: use a semantic release version")?;
    Ok(())
}

fn withdrawal(kind: AddonKind, id: &str, version: &str, reason: &str) -> Result<Packet> {
    identity(kind, id, version)?;
    ensure!(
        plain(reason, 512),
        "reason: supply a single public line of at most 512 bytes"
    );
    let notice = RevocationEntry {
        id: id.into(),
        versions: RevokedVersions::List(vec![version.into()]),
        severity: RevocationSeverity::Advisory,
        reason: reason.into(),
    };
    Ok(Packet {
        review: json!({"schema":1,"action":"withdraw","kind":kind,"notice":notice}),
        files: vec![],
    })
}

fn release(
    kind: AddonKind,
    [archive_path, metadata_path, image_path]: [&str; 3],
    validate_ext: fn(&[u8]) -> Result<()>,
) -> Result<Packet> {
    let metadata: Metadata = serde_json::from_slice(&read_bounded_no_symlink(
        Path::new(metadata_path),
        MAX_METADATA,
    )?)
    .context("release.json: check publication fields")?;
    let limit = match kind {
        AddonKind::Pack => archive::MAX_PACK_UNPACKED_BYTES as usize,
        AddonKind::Extension => 4 * 1024 * 1024 + 128 * 1024,
    };
    let bytes = read_bounded_no_symlink(Path::new(archive_path), limit)?;
    release_bytes(
        kind,
        metadata,
        bytes,
        Some(Path::new(image_path)),
        validate_ext,
    )
}

/// Build the same immutable review packet as the CLI from an already tested extension.
/// Only the explicit save action writes a file. No upload or authentication is performed.
pub fn extension_review(
    bytes: Vec<u8>,
    metadata: Value,
    image: &Path,
    validate: fn(&[u8]) -> Result<()>,
) -> Result<Packet> {
    ensure!(
        bytes.len() <= 4 * 1024 * 1024 + 128 * 1024,
        "extension exceeds download limit"
    );
    let meta: Metadata = serde_json::from_value(metadata)?;
    release_bytes(AddonKind::Extension, meta, bytes, Some(image), validate)
}

impl crate::share::Export {
    /// Use the completed archive and its embedded illustration. No upload,
    /// filesystem lookups or account identity are implied by this action.
    pub fn prepare_submission(
        &self,
        author: String,
        license: String,
        compatibility: String,
        changes: String,
    ) -> Result<Packet> {
        let metadata = Metadata {
            author,
            license,
            compatibility,
            changes,
            dependencies: Vec::new(),
            permission_purpose: String::new(),
        };
        release_bytes(AddonKind::Pack, metadata, self.bytes.to_vec(), None, |_| {
            bail!("expected theme")
        })
    }
}

fn release_bytes(
    kind: AddonKind,
    metadata: Metadata,
    bytes: Vec<u8>,
    image_path: Option<&Path>,
    validate_ext: fn(&[u8]) -> Result<()>,
) -> Result<Packet> {
    let (manifest_name, file_name) = match kind {
        AddonKind::Pack => ("manifest.json", "package.irori-pack.zip"),
        AddonKind::Extension => ("extension.json", "package.irori-ext.zip"),
    };
    match kind {
        AddonKind::Pack => {
            let report = archive::validate_reader(
                Cursor::new(&bytes),
                bytes.len() as u64,
                ValidationProfile::HubStrict,
            )?;
            if let Some(d) = report
                .diagnostics
                .iter()
                .find(|d| d.severity == crate::DiagnosticSeverity::Error)
            {
                bail!("{} {}: {}", d.code, d.field_path, d.message)
            }
        }
        AddonKind::Extension => validate_ext(&bytes)?,
    }
    let mut zip = ZipArchive::new(Cursor::new(&bytes))?;
    let mut fields = Vec::new();
    zip.by_name(manifest_name)?
        .take(crate::MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut fields)?;
    ensure!(
        fields.len() <= crate::MAX_MANIFEST_BYTES,
        "{manifest_name} exceeds the limit"
    );
    let manifest: Value = serde_json::from_slice(&fields)?;
    let field = |key: &str| manifest.get(key).and_then(Value::as_str);
    let id = field("id").context("manifest.id: missing ID")?;
    let version = field("version").context("manifest.version: missing release version")?;
    identity(kind, id, version)?;
    let name = field("name").context("manifest.name: missing title")?;
    ensure!(plain(name, 256), "manifest.name: invalid public name");
    for (key, provided) in [("author", &metadata.author), ("license", &metadata.license)] {
        if let Some(v) = field(key).filter(|v| !v.is_empty()) {
            ensure!(
                v == provided,
                "release.json {key} does not match {manifest_name}"
            );
        }
    }
    let details = metadata.check(id, kind)?;
    let picture = if let Some(path) = image_path {
        preview(&read_bounded_no_symlink(path, MAX_PREVIEW)?)?
    } else {
        let mut image = Vec::new();
        zip.by_name("preview.png")?
            .take(MAX_PREVIEW as u64 + 1)
            .read_to_end(&mut image)?;
        ensure!(image.len() <= MAX_PREVIEW, "preview too large");
        preview(&image)?
    };
    let files = zip
        .file_names()
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    for file in &files {
        ensure!(
            plain(file, 512)
                && !file.split('/').any(|part| part.starts_with('.'))
                && !matches!(
                    file.rsplit('.')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "pem" | "key" | "p12" | "pfx" | "env"
                ),
            "package contains a hidden, private or invalid file: {file:?}"
        );
    }
    let review = json!({"schema":1,"action":"release","kind":kind,"id":id,"version":version,"name":name,"author":metadata.author,"details":details,
       "package":file_name,"size_bytes":bytes.len(),"sha256":sha256_hex(&bytes),"files":files,
       "preview_sha256":sha256_hex(&picture),"targets":manifest.get("targets"),"permissions":manifest.get("permissions")});
    Ok(Packet {
        review,
        files: vec![(file_name, bytes), ("preview.png", picture)],
    })
}

impl Packet {
    pub fn preview_png(&self) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(name, _)| *name == "preview.png")
            .map(|(_, bytes)| bytes.as_slice())
    }

    pub fn review(&self) -> &Value {
        &self.review
    }

    pub fn confirmation(&self) -> Result<String> {
        Ok(sha256_hex(&serde_json::to_vec_pretty(&self.review)?))
    }

    pub fn save_new(&self, dest: &Path, confirmed: &str) -> Result<()> {
        let review = serde_json::to_string_pretty(&self.review)?;
        ensure!(
            confirmed == sha256_hex(review.as_bytes()),
            "review changed or confirmation does not match. Run without --confirm and check the new review"
        );
        let parent = dest
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
        {
            let mut zip = ZipWriter::new(stage.as_file_mut());
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("review.json", opts)?;
            zip.write_all(review.as_bytes())?;
            for (name, data) in &self.files {
                zip.start_file(*name, opts)?;
                zip.write_all(data)?;
            }
            zip.finish()?.sync_all()?;
        }
        stage
            .persist_noclobber(dest)
            .with_context(|| format!("use a new review packet path: {}", dest.display()))?;

        Ok(())
    }

    fn finish(self, options: &[String]) -> Result<CliOutput> {
        let review = serde_json::to_string_pretty(&self.review)?;
        let digest = sha256_hex(review.as_bytes());
        let stdout = match options {
            [] => format!(
                "{review}\nReview every listed file, permission and redistribution right. No files sent.\nRepeat with --confirm {digest} --output FILE to write a review packet.\n"
            ),
            [flag, confirmed, out, destination] if flag == "--confirm" && out == "--output" => {
                let dest = Path::new(destination);
                self.save_new(dest, confirmed)?;
                format!(
                    "Review packet written to {}. Submit it for maintainer review. No files sent.\n",
                    dest.display()
                )
            }
            _ => bail!("review first, then use --confirm DIGEST --output FILE"),
        };
        Ok(CliOutput {
            exit_code: 0,
            stdout,
            stderr: String::new(),
        })
    }
}

/// The shell supplies extension validation to keep the two runtimes separate.
pub fn run(
    args: &[String],
    kind: AddonKind,
    validate_ext: fn(&[u8]) -> Result<()>,
) -> Result<CliOutput> {
    let [action, a, b, c, options @ ..] = args else {
        bail!("expected submit ZIP RELEASE.json PREVIEW or withdraw ID VERSION REASON")
    };
    let packet = match action.as_str() {
        "submit" => release(kind, [a, b, c], validate_ext)?,
        "withdraw" => withdrawal(kind, a, b, c)?,
        _ => bail!("expected submit or withdraw"),
    };
    packet.finish(options)
}

#[cfg(test)]
#[path = "submission_tests.rs"]
mod tests;
