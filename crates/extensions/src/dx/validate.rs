//! Validation for unpacked extension directories and `.irori-ext.zip` archives.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard::zip_entry_path;
use serde::{Deserialize, Serialize};
use url::Url;
use zip::ZipArchive;

use super::{MAX_EXT_ARCHIVE_ENTRIES, MAX_EXT_ARCHIVE_UNPACKED_BYTES};
use crate::consent::{
    MAX_EXTENSION_BUNDLE_BYTES, MAX_EXTENSION_MANIFEST_BYTES, sha256_hex, validate_manifest_basics,
    validate_relative_entry_path,
};
use crate::ext_host::ExtensionManifest;
use crate::host_api::http::validate_declared_origin;
use crate::host_api::{ConfinedFsCapability, ConfinedFsPolicy};

const KNOWN_UI_SLOTS: &[&str] = &[
    "game_card_badge",
    "game_page_section",
    "sidebar_page",
    "bigpicture_shelf",
    "bp_overlay",
];

/// Diagnostic severity emitted by `handle_ext_check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtDiagnosticSeverity {
    Error,
    Warning,
}

/// One validation finding for `extension.json`, its bundle, or archive layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtDiagnostic {
    pub severity: ExtDiagnosticSeverity,
    pub field_path: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub suggestion: String,
    pub code: String,
    pub message: String,
}

/// Structured report emitted by `handle_ext_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtValidationReport {
    pub ext_id: Option<String>,
    pub version: Option<String>,
    pub bundle_sha256: Option<String>,
    pub hub_strict: bool,
    pub diagnostics: Vec<ExtDiagnostic>,
}

impl ExtValidationReport {
    pub fn is_ok(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|d| d.severity == ExtDiagnosticSeverity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == ExtDiagnosticSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == ExtDiagnosticSeverity::Warning)
            .count()
    }
}

/// Validate an unpacked extension directory.
pub fn validate_extension_dir(dir: &Path, hub_strict: bool) -> ExtValidationReport {
    let mut diagnostics = Vec::new();
    let mut report = ExtValidationReport {
        ext_id: None,
        version: None,
        bundle_sha256: None,
        hub_strict,
        diagnostics: Vec::new(),
    };

    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        diagnostics.push(err_diag(
            "dir",
            "missing_dir",
            "extension directory not found",
        ));
        report.diagnostics = diagnostics;
        return report;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        diagnostics.push(err_diag(
            "dir",
            "symlink_rejected",
            "extension directory must not be a symlink",
        ));
        report.diagnostics = diagnostics;
        return report;
    }

    let manifest_path = dir.join("extension.json");
    let manifest_bytes = match read_regular_bounded(&manifest_path, MAX_EXTENSION_MANIFEST_BYTES) {
        Ok(b) => b,
        Err(e) => {
            diagnostics.push(err_diag(
                "extension.json",
                "manifest_read",
                format!("{e:#}"),
            ));
            report.diagnostics = diagnostics;
            return report;
        }
    };

    let manifest: ExtensionManifest = match serde_json::from_slice(&manifest_bytes) {
        Ok(m) => m,
        Err(e) => {
            diagnostics.push(err_diag(
                "extension.json",
                "manifest_parse",
                format!("invalid JSON: {e}"),
            ));
            report.diagnostics = diagnostics;
            return report;
        }
    };

    let raw_manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).unwrap_or(serde_json::Value::Null);
    report.ext_id = Some(manifest.id.clone());
    report.version = Some(manifest.version.clone());
    validate_manifest_semantics(&manifest, hub_strict, &mut diagnostics);

    let mut bundle_text: Option<String> = None;
    match validate_relative_entry_path(Path::new(&manifest.entry)) {
        Ok(rel) => {
            let entry_path = dir.join(&rel);
            match read_regular_bounded(&entry_path, MAX_EXTENSION_BUNDLE_BYTES) {
                Ok(bundle_bytes) => {
                    bundle_text = std::str::from_utf8(&bundle_bytes).ok().map(str::to_owned);
                    validate_bundle_bytes(
                        &manifest.entry,
                        &bundle_bytes,
                        &mut report,
                        &mut diagnostics,
                    );
                }
                Err(e) => {
                    diagnostics.push(err_diag(&manifest.entry, "bundle_read", format!("{e:#}")));
                }
            }
        }
        Err(e) => {
            diagnostics.push(err_diag("entry", "invalid_entry_path", format!("{e:#}")));
        }
    }
    super::lint::lint_manifest_and_bundle(&raw_manifest, bundle_text.as_deref(), &mut diagnostics);

    if let Err(e) = check_no_symlinks_in_tree(dir) {
        diagnostics.push(err_diag("dir", "symlink_rejected", format!("{e:#}")));
    }

    report.diagnostics = diagnostics;
    report
}

/// Validate a packaged `.irori-ext.zip` archive without extracting it to disk.
pub fn validate_extension_zip(
    archive_path: &Path,
    hub_strict: bool,
) -> Result<ExtValidationReport> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("open extension archive {}", archive_path.display()))?;
    check_zip_reader(file, hub_strict)
}

pub(super) fn check_zip_reader(
    file: impl Read + std::io::Seek,
    hub_strict: bool,
) -> Result<ExtValidationReport> {
    let mut zip = ZipArchive::new(file).context("parse extension zip archive")?;
    let mut diagnostics = Vec::new();
    let mut report = ExtValidationReport {
        ext_id: None,
        version: None,
        bundle_sha256: None,
        hub_strict,
        diagnostics: Vec::new(),
    };

    if zip.len() > MAX_EXT_ARCHIVE_ENTRIES {
        diagnostics.push(err_diag(
            "archive",
            "too_many_entries",
            format!(
                "archive has {} entries, exceeding limit of {MAX_EXT_ARCHIVE_ENTRIES}",
                zip.len()
            ),
        ));
        report.diagnostics = diagnostics;
        return Ok(report);
    }

    let Some(files) = read_zip_entries(&mut zip, &mut diagnostics)? else {
        report.diagnostics = diagnostics;
        return Ok(report);
    };

    let Some(manifest_bytes) = files.get("extension.json") else {
        diagnostics.push(err_diag(
            "extension.json",
            "missing_manifest",
            "archive is missing extension.json",
        ));
        report.diagnostics = diagnostics;
        return Ok(report);
    };
    if manifest_bytes.len() > MAX_EXTENSION_MANIFEST_BYTES {
        diagnostics.push(err_diag(
            "extension.json",
            "manifest_too_large",
            format!("extension.json exceeds {MAX_EXTENSION_MANIFEST_BYTES} bytes"),
        ));
        report.diagnostics = diagnostics;
        return Ok(report);
    }
    let manifest: ExtensionManifest = match serde_json::from_slice(manifest_bytes) {
        Ok(m) => m,
        Err(e) => {
            diagnostics.push(err_diag(
                "extension.json",
                "manifest_parse",
                format!("invalid JSON: {e}"),
            ));
            report.diagnostics = diagnostics;
            return Ok(report);
        }
    };

    let raw_manifest: serde_json::Value =
        serde_json::from_slice(manifest_bytes).unwrap_or(serde_json::Value::Null);
    report.ext_id = Some(manifest.id.clone());
    report.version = Some(manifest.version.clone());
    validate_manifest_semantics(&manifest, hub_strict, &mut diagnostics);

    let mut bundle_text: Option<String> = None;
    match validate_relative_entry_path(Path::new(&manifest.entry)) {
        Ok(rel) => {
            let key = rel.to_string_lossy().replace('\\', "/");
            match files.get(&key) {
                Some(bundle_bytes) => {
                    bundle_text = std::str::from_utf8(bundle_bytes).ok().map(str::to_owned);
                    validate_bundle_bytes(&key, bundle_bytes, &mut report, &mut diagnostics);
                }
                None => {
                    diagnostics.push(err_diag(
                        &key,
                        "missing_bundle",
                        "declared entry bundle is missing from archive",
                    ));
                }
            }
        }
        Err(e) => {
            diagnostics.push(err_diag("entry", "invalid_entry_path", format!("{e:#}")));
        }
    }
    super::lint::lint_manifest_and_bundle(&raw_manifest, bundle_text.as_deref(), &mut diagnostics);

    report.diagnostics = diagnostics;
    Ok(report)
}

/// Check the exact frozen bytes included in a creator review packet.
pub fn check_submission(bytes: &[u8]) -> Result<()> {
    let report = check_zip_reader(std::io::Cursor::new(bytes), true)?;
    if !report.is_ok() {
        bail!("{}", format_human_ext_report(&report));
    }
    Ok(())
}

fn read_zip_entries<R: Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) -> Result<Option<BTreeMap<String, Vec<u8>>>> {
    let mut seen_lower = HashSet::new();
    let mut total_unpacked: u64 = 0;
    let mut files = BTreeMap::new();

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("read zip entry")?;
        let raw_name = entry.name().ok().map(|s| s.into_owned());
        let label = raw_name.as_deref().unwrap_or("<non-utf8>");
        if entry.is_symlink() {
            diagnostics.push(err_diag(
                label,
                "symlink_rejected",
                "archive must not contain symlinks",
            ));
            continue;
        }
        let Some(rel) = zip_entry_path(entry.enclosed_name(), raw_name.as_deref()) else {
            diagnostics.push(err_diag(
                label,
                "unsafe_path",
                "archive entry path escapes root or is invalid",
            ));
            continue;
        };
        let norm = rel.to_string_lossy().replace('\\', "/");
        let lower = norm.to_ascii_lowercase();
        if !seen_lower.insert(lower) {
            diagnostics.push(err_diag(
                &norm,
                "duplicate_entry",
                "duplicate or case-colliding archive entry",
            ));
            continue;
        }
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::new();
        let remaining = MAX_EXT_ARCHIVE_UNPACKED_BYTES.saturating_sub(total_unpacked);
        entry
            .by_ref()
            .take(remaining.saturating_add(1))
            .read_to_end(&mut buf)
            .with_context(|| format!("read zip entry `{norm}`"))?;
        total_unpacked = total_unpacked.saturating_add(buf.len() as u64);
        if total_unpacked > MAX_EXT_ARCHIVE_UNPACKED_BYTES {
            diagnostics.push(err_diag(
                "archive",
                "size_exceeded",
                format!("unpacked archive exceeds {MAX_EXT_ARCHIVE_UNPACKED_BYTES} byte limit"),
            ));
            return Ok(None);
        }
        files.insert(norm, buf);
    }
    Ok(Some(files))
}

fn validate_bundle_bytes(
    field_path: &str,
    bundle_bytes: &[u8],
    report: &mut ExtValidationReport,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    if bundle_bytes.len() > MAX_EXTENSION_BUNDLE_BYTES {
        diagnostics.push(err_diag(
            field_path,
            "bundle_too_large",
            format!("entry bundle exceeds {MAX_EXTENSION_BUNDLE_BYTES} bytes"),
        ));
    } else if bundle_bytes.is_empty() {
        diagnostics.push(err_diag(
            field_path,
            "empty_bundle",
            "entry JS bundle must not be empty",
        ));
    } else if let Ok(src) = std::str::from_utf8(bundle_bytes) {
        if field_path.to_ascii_lowercase().ends_with(".ts")
            && let Err(e) = super::compile_extension_source(field_path, src)
        {
            diagnostics.push(err_diag(
                field_path,
                "ts_syntax",
                format!("TypeScript stripping failed: {e:#}"),
            ));
        }
        report.bundle_sha256 = Some(sha256_hex(bundle_bytes));
    } else {
        diagnostics.push(err_diag(
            field_path,
            "invalid_utf8",
            "entry JS/TS bundle must be valid UTF-8",
        ));
    }
}

fn validate_manifest_semantics(
    manifest: &ExtensionManifest,
    hub_strict: bool,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    if let Err(e) = validate_manifest_basics(manifest) {
        diagnostics.push(err_diag(
            "extension.json",
            "invalid_manifest",
            format!("{e:#}"),
        ));
    }
    if hub_strict {
        if !manifest.id.contains('.') || manifest.id.starts_with("local.") {
            diagnostics.push(err_diag(
                "id",
                "hub_id_format",
                "hub extensions must use a reverse-DNS id (e.g. `community.my-ext`) and not start with `local.`",
            ));
        }
        if !is_basic_semver(&manifest.version) {
            diagnostics.push(err_diag(
                "version",
                "hub_semver",
                "hub extensions must use MAJOR.MINOR.PATCH semver",
            ));
        }
    }

    for host in &manifest.permissions.hosts {
        if let Err(e) = validate_declared_origin(std::slice::from_ref(host), host) {
            diagnostics.push(err_diag(
                "permissions.hosts",
                "invalid_host",
                format!("host `{host}` rejected: {e}"),
            ));
        } else if let Ok(u) = Url::parse(host)
            && (u.path() != "/" && !u.path().is_empty() || u.query().is_some())
        {
            diagnostics.push(warn_diag(
                "permissions.hosts",
                "host_origin_only",
                format!("host permission `{host}` should specify an origin only (https://host)"),
            ));
        }
    }

    for slot in &manifest.permissions.ui_slots {
        if !KNOWN_UI_SLOTS.contains(&slot.as_str())
            && !slot
                .strip_prefix("slot:")
                .is_some_and(crate::ui_slot::UiSlotKind::is_valid_named_id)
        {
            diagnostics.push(err_diag(
                "permissions.ui_slots",
                "unknown_ui_slot",
                format!("unknown ui_slot `{slot}`"),
            ));
        }
    }

    let fs_cap = ConfinedFsCapability::new(ConfinedFsPolicy::with_roots(
        dirs::home_dir(),
        irori_core::Paths::try_get()
            .map(|p| {
                vec![
                    p.config.clone(),
                    p.data.clone(),
                    p.cache.clone(),
                    p.state_dir(),
                ]
            })
            .unwrap_or_default(),
    ));
    for root in &manifest.permissions.fs_read_roots {
        if let Err(e) = fs_cap.validate_root(Path::new(root)) {
            diagnostics.push(err_diag(
                "permissions.fs_read_roots",
                "forbidden_fs_root",
                format!("fs_read_root `{root}` rejected: {e:#}"),
            ));
        }
    }
}

pub(super) fn read_regular_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    let meta =
        std::fs::symlink_metadata(path).with_context(|| format!("inspect {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        bail!(
            "{} must be a regular file (symlinks rejected)",
            path.display()
        );
    }
    if meta.len() as usize > max_bytes {
        bail!("{} exceeds {max_bytes} byte limit", path.display());
    }
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut data)
        .with_context(|| format!("read {}", path.display()))?;
    if data.len() > max_bytes {
        bail!("{} exceeds {max_bytes} byte limit", path.display());
    }
    Ok(data)
}

fn check_no_symlinks_in_tree(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let ftype = entry.file_type()?;
        if ftype.is_symlink() {
            bail!("symlink rejected: {}", entry.path().display());
        }
        if ftype.is_dir() {
            check_no_symlinks_in_tree(&entry.path())?;
        }
    }
    Ok(())
}

fn is_basic_semver(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    let Some(patch) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && !major.is_empty()
        && !minor.is_empty()
        && !patch.is_empty()
        && major.bytes().all(|b| b.is_ascii_digit())
        && minor.bytes().all(|b| b.is_ascii_digit())
        && patch.bytes().all(|b| b.is_ascii_digit())
}

fn diagnostic_file<'a>(field: &'a str, code: &str) -> &'a str {
    match code {
        "missing_bundle" | "bundle_read" | "bundle_too_large" | "empty_bundle" | "invalid_utf8"
        | "unsafe_path" | "duplicate_entry" | "symlink_rejected" | "size_exceeded"
        | "too_many_entries" | "missing_dir" => field,
        _ => "extension.json",
    }
}

fn suggestion(code: &str) -> &'static str {
    match code {
        "hub_id_format" => "Use a stable ID such as community.lantern.",
        "hub_semver" => "Set version to MAJOR.MINOR.PATCH, for example 0.1.0.",
        "invalid_host" | "host_origin_only" => {
            "Declare only an HTTPS origin with no path, credentials or query."
        }
        "unknown_ui_slot" => {
            "Choose game_card_badge, game_page_section, sidebar_page or bigpicture_shelf."
        }
        "forbidden_fs_root" => "Remove this path or select an approved, narrowly scoped directory.",
        "manifest_parse" | "invalid_manifest" => {
            "Compare the field with extension-v1.schema.json and check event permissions."
        }
        "missing_bundle" | "bundle_read" | "empty_bundle" | "invalid_utf8"
        | "invalid_entry_path" => {
            "Point entry to a nonempty UTF-8 JavaScript file inside the project."
        }
        "duplicate_entry" => "Rename files that differ only by case and rebuild the archive.",
        "symlink_rejected" | "unsafe_path" => {
            "Use ordinary files and relative paths inside the extension directory."
        }
        "bundle_too_large" | "too_many_entries" | "size_exceeded" | "manifest_too_large" => {
            "Remove unused assets and generated files before rebuilding."
        }
        _ => "Check the project root and compare it with a new project generated by irori ext new.",
    }
}

fn err_diag(field_path: &str, code: &str, message: impl Into<String>) -> ExtDiagnostic {
    ExtDiagnostic {
        severity: ExtDiagnosticSeverity::Error,
        field_path: field_path.to_string(),
        file: diagnostic_file(field_path, code).to_owned(),
        suggestion: suggestion(code).to_owned(),
        code: code.to_string(),
        message: message.into(),
    }
}

fn warn_diag(field_path: &str, code: &str, message: impl Into<String>) -> ExtDiagnostic {
    ExtDiagnostic {
        severity: ExtDiagnosticSeverity::Warning,
        field_path: field_path.to_string(),
        file: diagnostic_file(field_path, code).to_owned(),
        suggestion: suggestion(code).to_owned(),
        code: code.to_string(),
        message: message.into(),
    }
}

pub(super) fn format_human_ext_report(report: &ExtValidationReport) -> String {
    let mut out = String::new();
    let id = report.ext_id.as_deref().unwrap_or("<unnamed>");
    if report.is_ok() {
        out.push_str(&format!(
            "OK: extension `{id}` passed validation ({} warning(s)).\n",
            report.warning_count()
        ));
    } else {
        out.push_str(&format!(
            "FAIL: extension `{id}` has {} error(s), {} warning(s):\n",
            report.error_count(),
            report.warning_count()
        ));
    }
    for diag in &report.diagnostics {
        let tag = match diag.severity {
            ExtDiagnosticSeverity::Error => "error",
            ExtDiagnosticSeverity::Warning => "warn",
        };
        out.push_str(&format!(
            "  [{tag}] {} / {} ({}): {}\n    {}\n",
            diag.file, diag.field_path, diag.code, diag.message, diag.suggestion
        ));
    }
    if !report.is_ok() {
        out.push_str("Guide: https://irori.app/docs/addons/#build\n");
    }
    out
}
