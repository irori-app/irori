//! Extension author DX: embedded `irori.d.ts` definitions and pure CLI handlers
//! for `irori ext {new, check, build}` ready to be invoked from
//! `crates/irori/src/headless.rs` (Pilar 2.4).

mod validate;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::ext_host::ExtensionPermissions;

pub use self::validate::check_submission;
pub use self::validate::{
    ExtDiagnostic, ExtDiagnosticSeverity, ExtValidationReport, validate_extension_dir,
    validate_extension_zip,
};

const IRORI_D_TS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/irori.d.ts.zst"));

/// Embedded TypeScript ambient definitions written by `irori ext new`.
pub fn irori_d_ts() -> &'static str {
    static DECODED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DECODED
        .get_or_init(|| {
            zstd::stream::decode_all(IRORI_D_TS_ZST)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .unwrap_or_default()
        })
        .as_str()
}

/// Schema URL written into starter `extension.json` files.
pub const EXTENSION_SCHEMA_URL: &str = "https://addons.irori.app/schemas/extension-v1.schema.json";

/// Maximum entries accepted in an `.irori-ext.zip` archive.
pub const MAX_EXT_ARCHIVE_ENTRIES: usize = 64;
/// Maximum total unpacked size of an `.irori-ext.zip` archive (4 MiB).
pub const MAX_EXT_ARCHIVE_UNPACKED_BYTES: u64 = 4 * 1024 * 1024;

/// Starter template kind for `irori ext new <dir> --kind <kind>`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExtensionKind {
    #[default]
    General,
    UiSlot,
    StoreAdapter,
}

impl FromStr for ExtensionKind {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "general" | "metadata" => Ok(Self::General),
            "ui" | "ui-slot" | "ui_slot" => Ok(Self::UiSlot),
            "store" | "store-adapter" | "store_adapter" => Ok(Self::StoreAdapter),
            other => bail!(
                "unknown extension kind `{other}` (expected: general, ui-slot, store-adapter)"
            ),
        }
    }
}

/// Pure output returned by `handle_ext_*` CLI handlers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtCliOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Serialize)]
struct StarterManifest {
    #[serde(rename = "$schema")]
    schema: String,
    manifest_version: u32,
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<serde_json::Value>,
    version: String,
    api_version: String,
    entry: String,
    permissions: ExtensionPermissions,
}

/// Dispatch `irori ext {new, check, build}` CLI arguments into structured output.
pub fn run_ext_cli(args: &[String]) -> Result<ExtCliOutput> {
    let err = |m: &str| {
        Ok(ExtCliOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("irori ext: {m}\n"),
        })
    };
    let Some((sub, rest)) = args.split_first() else {
        return err("expected subcommand: new, check, or build");
    };
    match sub.as_str() {
        "new" => match first_positional(rest, &["--kind"], "irori ext new") {
            Ok(dir) => {
                let kind = match flag_value(rest, "--kind") {
                    Some(raw) => match ExtensionKind::from_str(raw) {
                        Ok(k) => k,
                        Err(e) => return err(&format!("{e:#}")),
                    },
                    None => ExtensionKind::default(),
                };
                handle_ext_new(&dir, kind)
            }
            Err(m) => err(&m),
        },
        "check" => {
            let clean: Vec<String> = rest
                .iter()
                .filter(|a| !matches!(a.as_str(), "--hub" | "--json"))
                .cloned()
                .collect();
            match first_positional(&clean, &[], "irori ext check") {
                Ok(target) => handle_ext_check(
                    &target,
                    rest.iter().any(|a| a == "--hub"),
                    rest.iter().any(|a| a == "--json"),
                ),
                Err(m) => err(&m),
            }
        }
        "build" => match first_positional(rest, &["--output", "-o"], "irori ext build") {
            Ok(dir) => {
                let out = flag_value(rest, "--output")
                    .or_else(|| flag_value(rest, "-o"))
                    .map(PathBuf::from);
                handle_ext_build_to(&dir, out.as_deref())
            }
            Err(m) => err(&m),
        },
        _ => err("unknown subcommand (expected: new, check, build)"),
    }
}

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a String> {
    args.windows(2).find(|w| w[0] == name).map(|w| &w[1])
}

fn first_positional(
    args: &[String],
    val_flags: &[&str],
    ctx: &str,
) -> std::result::Result<PathBuf, String> {
    let (mut pos, mut skip) = (None, false);
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if val_flags.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        if a.starts_with('-') {
            return Err(format!("unknown option '{a}'"));
        }
        if pos.replace(PathBuf::from(a)).is_some() {
            return Err(format!("unexpected argument '{a}'"));
        }
    }
    pos.ok_or_else(|| format!("missing path for `{ctx}`"))
}

/// Scaffold a new extension directory containing `extension.json` (with
/// `$schema`), `irori.d.ts`, and a starter `index.js` bundle.
pub fn handle_ext_new(dir: &Path, kind: ExtensionKind) -> Result<ExtCliOutput> {
    let manifest_path = dir.join("extension.json");
    if manifest_path.exists() {
        bail!("refusing to overwrite existing {}", manifest_path.display());
    }
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create extension directory {}", dir.display()))?;

    let raw_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("my-extension");
    let slug = slugify_ext_name(raw_name);
    let ext_id = if raw_name.contains('.')
        && raw_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && !raw_name.starts_with('.')
        && !raw_name.contains("..")
    {
        raw_name.to_ascii_lowercase()
    } else {
        format!("community.{slug}")
    };
    let display_name = title_case_from_slug(&slug);

    let (permissions, starter_js) = starter_template(kind, &display_name);
    let manifest = StarterManifest {
        schema: EXTENSION_SCHEMA_URL.to_string(),
        manifest_version: 1,
        id: ext_id.clone(),
        name: display_name,
        options:(kind==ExtensionKind::UiSlot).then(||serde_json::json!({
            "version":1,"fields":[{
                "id":"uppercase","label":{"en":"Uppercase badge","pt_BR":"Selo em maiúsculas"},"target":"setting",
                "control":{"type":"toggle","default":false}
            }]
        })),
        version: "0.1.0".to_string(),
        api_version: "1".to_string(),
        entry: "index.js".to_string(),
        permissions,
    };
    let manifest_json =
        serde_json::to_string_pretty(&manifest).context("serialize starter extension.json")?;

    std::fs::write(&manifest_path, format!("{manifest_json}\n"))
        .with_context(|| format!("write {}", manifest_path.display()))?;
    std::fs::write(dir.join("irori.d.ts"), irori_d_ts())
        .with_context(|| format!("write {}", dir.join("irori.d.ts").display()))?;
    std::fs::write(dir.join("index.js"), starter_js)
        .with_context(|| format!("write {}", dir.join("index.js").display()))?;

    Ok(ExtCliOutput {
        exit_code: 0,
        stdout: format!(
            "Created extension `{ext_id}` ({kind:?}) in {}\n",
            dir.display()
        ),
        stderr: String::new(),
    })
}

/// Validate an extension directory or `.irori-ext.zip` archive.
pub fn handle_ext_check(path: &Path, hub: bool, json: bool) -> Result<ExtCliOutput> {
    let is_dir = path.is_dir();
    let is_file = path.is_file();
    if !is_dir && !is_file {
        bail!("extension target does not exist: {}", path.display());
    }
    let strict = hub || is_file;
    let report = if is_dir {
        validate_extension_dir(path, strict)
    } else {
        validate_extension_zip(path, strict)?
    };
    let exit_code = i32::from(!report.is_ok());
    let stdout = if json {
        serde_json::to_string_pretty(&report).context("serialize extension validation report")?
            + "\n"
    } else {
        validate::format_human_ext_report(&report)
    };
    Ok(ExtCliOutput {
        exit_code,
        stdout,
        stderr: String::new(),
    })
}

/// Validate `dir` under strict hub rules and package `<parent>/<id>.irori-ext.zip`.
pub fn handle_ext_build(dir: &Path) -> Result<ExtCliOutput> {
    handle_ext_build_to(dir, None)
}

/// Validate `dir` under strict hub rules and package an `.irori-ext.zip` archive
/// at `output` (or `<parent>/<id>.irori-ext.zip` when `None`).
pub fn handle_ext_build_to(dir: &Path, output: Option<&Path>) -> Result<ExtCliOutput> {
    if !dir.is_dir() {
        bail!(
            "extension source directory does not exist: {}",
            dir.display()
        );
    }
    let report = validate_extension_dir(dir, true);
    if !report.is_ok() {
        return Ok(ExtCliOutput {
            exit_code: 1,
            stdout: String::new(),
            stderr: validate::format_human_ext_report(&report),
        });
    }
    let ext_id = report
        .ext_id
        .as_deref()
        .context("validated extension missing id")?;
    let out_path = match output {
        Some(p) => p.to_path_buf(),
        None => {
            let parent = dir
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            parent.join(format!("{ext_id}.irori-ext.zip"))
        }
    };

    let files = collect_package_files(dir)?;
    if files.len() > MAX_EXT_ARCHIVE_ENTRIES {
        bail!(
            "extension contains {} files, exceeding archive limit of {MAX_EXT_ARCHIVE_ENTRIES}",
            files.len()
        );
    }

    let out_file = std::fs::File::create(&out_path)
        .with_context(|| format!("create archive {}", out_path.display()))?;
    let mut writer = ZipWriter::new(out_file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut total_bytes: u64 = 0;

    for (rel_name, src_path) in &files {
        let data = std::fs::read(src_path)
            .with_context(|| format!("read {} for archive", src_path.display()))?;
        total_bytes = total_bytes.saturating_add(data.len() as u64);
        if total_bytes > MAX_EXT_ARCHIVE_UNPACKED_BYTES {
            bail!("extension unpacked contents exceed {MAX_EXT_ARCHIVE_UNPACKED_BYTES} byte limit");
        }
        writer
            .start_file(rel_name, opts)
            .with_context(|| format!("start zip entry `{rel_name}`"))?;
        writer
            .write_all(&data)
            .with_context(|| format!("write zip entry `{rel_name}`"))?;
    }
    writer.finish().context("finalize extension archive")?;

    let archive_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    let bundle_sha = report.bundle_sha256.as_deref().unwrap_or("");
    Ok(ExtCliOutput {
        exit_code: 0,
        stdout: format!(
            "Built {} ({} entries, {} bytes, bundle sha256: {bundle_sha})\n",
            out_path.display(),
            files.len(),
            archive_bytes
        ),
        stderr: String::new(),
    })
}

fn starter_template(kind: ExtensionKind, display_name: &str) -> (ExtensionPermissions, String) {
    match kind {
        ExtensionKind::General => (
            ExtensionPermissions {
                library_read: true,
                ..Default::default()
            },
            format!(
                r#"/// <reference path="./irori.d.ts" />
// {display_name} - Irori metadata extension starter.

irori.registerHook("metadata.resolve", async (payload) => {{
  return {{ summary: "Provided by {display_name}", input: payload }};
}});
"#
            ),
        ),
        ExtensionKind::UiSlot => (
            ExtensionPermissions {
                library_read: true,
                ui_slots: vec!["game_card_badge".to_string()],
                ..Default::default()
            },
            format!(
                r#"/// <reference path="./irori.d.ts" />
// {display_name} - Irori declarative UI slot extension starter.

irori.registerHook("ui.slot", async () => {{
  const text = "{display_name}";
  const label = irori.settings?.uppercase ? text.toUpperCase() : text;
  return {{ type: "badge", label, tone: "accent" }};
}});
"#
            ),
        ),
        ExtensionKind::StoreAdapter => (
            ExtensionPermissions {
                store_adapter: true,
                kv: true,
                secrets: true,
                ..Default::default()
            },
            format!(
                r#"/// <reference path="./irori.d.ts" />
// {display_name} - Irori store adapter extension starter.

irori.registerHook("store.descriptor", async () => {{
  return {{
    display_name: "{display_name}",
    manages_installs: true,
    has_account: false,
  }};
}});

irori.registerHook("store.games", async () => {{
  // Fetch your catalog with irori.callHost("host.http.fetch", {{ url: "https://..." }})
  // after declaring the exact https:// origin in extension.json permissions.hosts.
  return [];
}});

irori.registerHook("store.download_plan", async (_payload) => {{
  return {{ version: "1.0.0", executable: "", files: [] }};
}});

irori.registerHook("store.launch_plan", async (payload) => {{
  return {{
    kind: "executable",
    executable: payload.executable || "",
    args: [],
  }};
}});
"#
            ),
        ),
    }
}

fn collect_package_files(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    collect_recursive(root, root, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn collect_recursive(root: &Path, cur: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in std::fs::read_dir(cur).with_context(|| format!("read {}", cur.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let ftype = entry.file_type()?;
        if ftype.is_symlink() {
            bail!("refusing to package symlink {}", entry.path().display());
        }
        let path = entry.path();
        if ftype.is_dir() {
            collect_recursive(root, &path, out)?;
        } else if ftype.is_file() {
            let rel = path
                .strip_prefix(root)
                .context("compute relative package path")?;
            let key = rel.to_string_lossy().replace('\\', "/");
            out.push((key, path));
        }
    }
    Ok(())
}

fn slugify_ext_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "my-ext".to_string()
    } else {
        trimmed.to_string()
    }
}

fn title_case_from_slug(slug: &str) -> String {
    let words: Vec<String> = slug
        .split(['-', '_', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "My Irori Extension".to_string()
    } else {
        words.join(" ")
    }
}

#[cfg(test)]
#[path = "dx_tests.rs"]
mod tests;
