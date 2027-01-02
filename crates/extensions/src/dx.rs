//! Extension author DX: embedded `irori.d.ts` definitions and pure CLI handlers
//! for `irori ext {new, check, build}` ready to be invoked from
//! `crates/irori/src/headless.rs` (Pilar 2.4).

pub mod ai_context;
mod diagnostics;
pub mod lint;
pub mod projects;
pub mod snapshot;
mod test_runner;
mod validate;
pub mod visual;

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

/// Canonical ID of the bundled offline schema.
pub const EXTENSION_SCHEMA_URL: &str = "https://addons.irori.app/schemas/extension-v1.schema.json";

/// Maximum entries accepted in an `.irori-ext.zip` archive.
pub const MAX_EXT_ARCHIVE_ENTRIES: usize = 64;
/// Maximum total unpacked size of an `.irori-ext.zip` archive (4 MiB).
pub const MAX_EXT_ARCHIVE_UNPACKED_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(test)]
const SCHEMA: &str = include_str!("dx/extension-v1.schema.json");

fn requested_permissions(permissions: &ExtensionPermissions) -> Result<serde_json::Value> {
    let mut value = serde_json::to_value(permissions)?;
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|_, value| value == true || value.as_array().is_some_and(|a| !a.is_empty()));
    }
    Ok(value)
}

/// Starter template kind for `irori ext new <dir> --kind <kind>`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExtensionKind {
    #[default]
    General,
    UiSlot,
    StoreAdapter,
    Collection,
    Artwork,
}

impl FromStr for ExtensionKind {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "general" | "metadata" => Ok(Self::General),
            "ui" | "ui-slot" | "ui_slot" => Ok(Self::UiSlot),
            "collection" => Ok(Self::Collection),
            "artwork" | "cover" => Ok(Self::Artwork),
            "store" | "store-adapter" | "store_adapter" => Ok(Self::StoreAdapter),
            other => bail!(
                "unknown extension kind `{other}` (expected: general, ui-slot, store-adapter, collection, artwork)"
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
    events: &'static [&'static str],
    permissions: serde_json::Value,
}

/// Strip TypeScript annotations when `entry` ends in `.ts` (zero Node.js).
pub fn compile_extension_source(entry: &str, raw: &str) -> Result<String> {
    if entry.to_ascii_lowercase().ends_with(".ts") {
        irori_pack_scenes::ts_strip::strip_typescript(raw)
            .with_context(|| format!("strip TypeScript from `{entry}`"))
    } else {
        Ok(raw.to_owned())
    }
}

/// Dispatch `irori ext {new, check, test, build, doctor, capabilities, ai-context}`.
pub fn run_ext_cli(args: &[String]) -> Result<ExtCliOutput> {
    let err = |m: &str| {
        Ok(ExtCliOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("irori ext: {m}\nGuide: https://irori.app/docs/addons/\n"),
        })
    };
    let Some((sub, rest)) = args.split_first() else {
        return err(
            "expected subcommand: new, check, test, build, doctor, capabilities or ai-context",
        );
    };
    match sub.as_str() {
        "doctor" | "capabilities" => diagnostics::run(rest, sub == "capabilities"),
        "ai-context" => ai_context::run(rest),
        "test" => test_runner::run(rest),
        "new" => {
            let ts = rest.iter().any(|a| a == "--ts");
            let clean: Vec<String> = rest
                .iter()
                .filter(|a| a.as_str() != "--ts")
                .cloned()
                .collect();
            match first_positional(&clean, &["--kind"], "irori ext new") {
                Ok(dir) => {
                    let kind = match flag_value(&clean, "--kind") {
                        Some(raw) => match ExtensionKind::from_str(raw) {
                            Ok(k) => k,
                            Err(e) => return err(&format!("{e:#}")),
                        },
                        None => ExtensionKind::default(),
                    };
                    handle_ext_new_with_ts(&dir, kind, ts)
                }
                Err(m) => err(&m),
            }
        }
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
        _ => err(
            "unknown subcommand (expected: new, check, test, build, doctor, capabilities, ai-context)",
        ),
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
    handle_ext_new_with_ts(dir, kind, false)
}

/// Scaffold a new extension directory with either `index.js` or zero-Node TypeScript `index.ts`.
pub(crate) fn handle_ext_new_with_ts(
    dir: &Path,
    kind: ExtensionKind,
    typescript: bool,
) -> Result<ExtCliOutput> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create extension directory {}", dir.display()))?;
    if !dir.symlink_metadata()?.is_dir() {
        bail!("choose a real directory for the new project");
    }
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

    let entry_file = if typescript { "index.ts" } else { "index.js" };
    let (permissions, starter_js) = starter_template(kind, &display_name);
    let manifest = StarterManifest {
        schema: "./extension-v1.schema.json".to_owned(),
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
        entry: entry_file.to_string(),
        events: match kind {
            ExtensionKind::General => &["metadata.resolve"],
            ExtensionKind::UiSlot => &["ui.slot"],
            ExtensionKind::StoreAdapter => &["store.descriptor", "store.games"],
            ExtensionKind::Collection => &["collection.filter"],
            ExtensionKind::Artwork => &["artwork.search"],
        },
        permissions: requested_permissions(&permissions)?,
    };
    let manifest_json =
        serde_json::to_string_pretty(&manifest).context("serialize starter extension.json")?;

    let manifest_json = format!("{manifest_json}\n");
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/extension-v1.schema.json.zst"));
    let schema = zstd::stream::decode_all(&bytes[..])?;
    let files = [
        ("extension.json", manifest_json.as_str()),
        ("irori.d.ts", irori_d_ts()),
        ("extension-v1.schema.json", std::str::from_utf8(&schema)?),
        (entry_file, starter_js.as_str()),
    ];
    for (name, _) in &files {
        let path = dir.join(name);
        match path.symlink_metadata() {
            Ok(_) => bail!(
                "refusing to overwrite existing {}. Choose an empty directory.",
                path.display()
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).with_context(|| format!("check {}", path.display())),
        }
    }
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::File::create_new(&path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .with_context(|| format!("write {}", path.display()))?;
    }

    Ok(ExtCliOutput {
        exit_code: 0,
        stdout: format!(
            "Created extension `{ext_id}` ({kind:?}) in {0}\nTry: irori ext test \"{0}\"\n",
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
        let mut message = validate::format_human_ext_report(&report);
        if report.is_ok() {
            message.push_str("Structure only. To run trusted code with sample data, use irori ext test on this folder or ZIP.\n");
        }
        message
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

    let mut files = collect_package_files(dir)?;
    if out_path.try_exists()? {
        let destination = out_path.canonicalize()?;
        if out_path.symlink_metadata()?.file_type().is_symlink()
            || (!out_path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                && destination.starts_with(dir.canonicalize()?))
        {
            bail!("refusing to replace a project file or symlink. Choose a ZIP output file.");
        }
        for (index, (_, path)) in files.iter().enumerate() {
            if path.canonicalize()? == destination {
                files.remove(index);
                break;
            }
        }
    }
    if files.len() > MAX_EXT_ARCHIVE_ENTRIES {
        bail!(
            "extension contains {} files, exceeding archive limit of {MAX_EXT_ARCHIVE_ENTRIES}",
            files.len()
        );
    }

    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut total_bytes: u64 = 0;

    for (rel_name, src_path) in &files {
        let remaining = MAX_EXT_ARCHIVE_UNPACKED_BYTES.saturating_sub(total_bytes);
        let data = validate::read_regular_bounded(src_path, remaining as usize)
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
    let bytes = writer
        .finish()
        .context("finalize extension archive")?
        .into_inner();
    let packed = validate::check_zip_reader(std::io::Cursor::new(&bytes), true)?;
    if !packed.is_ok() {
        bail!("{}", validate::format_human_ext_report(&packed));
    }
    if report.bundle_sha256 != packed.bundle_sha256
        || report.ext_id != packed.ext_id
        || report.version != packed.version
    {
        bail!("the extension changed during build. Review the files and try again.");
    }
    let archive_bytes = bytes.len();
    irori_core_io::json_store::write_bytes(&out_path, &bytes)?;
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
  return {{ summary: payload.title + " reviewed by {display_name}" }};
}});
"#
            ),
        ),
        ExtensionKind::UiSlot => (
            ExtensionPermissions {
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
            ExtensionPermissions { store_adapter: true, ..Default::default() },
            format!(r#"/// <reference path="./irori.d.ts" />
// A read-only catalogue. No account or credentials needed.
irori.registerHook("store.descriptor", () => ({{
  display_name: "{display_name}", read_only: true, manages_installs: false,
  has_client: false, has_account: false, refreshes_offline: true
}}));
irori.registerHook("store.games", () => [
  {{ app_name: "lantern", title: "Lantern Trail", installable: false, genres: ["Puzzle"] }}
]);
"#),
        ),
        ExtensionKind::Collection => (
            ExtensionPermissions { library_read: true, ..Default::default() },
            r#"/// <reference path="./irori.d.ts" />
// Try editing a game's tags in the input fixture.
irori.registerHook("collection.filter", ({ games }) => [{
  id: "puzzles", name: "Installed puzzles",
  game_keys: games.filter(game => game.is_installed && game.tags.includes("Puzzle"))
                  .map(game => game.key)
}]);
"#.into(),
        ),
        ExtensionKind::Artwork => (
            ExtensionPermissions {
                hosts: vec!["https://example.org".to_owned()],
                ..Default::default()
            },
            r#"/// <reference path="./irori.d.ts" />
// ext test supplies this JSON locally. Replace the sample origin in both files.
irori.registerHook("artwork.search", async ({ slot }) => {
  if (slot && slot !== "cover") return [];
  const response = await irori.callHost("host.http.fetch", { url: "https://example.org/covers.json" });
  if (response.status !== 200) return [];
  return JSON.parse(response.body).covers.map(url => ({ slot: "cover", url }));
});
"#.into(),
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
        let name_str = name.to_str().context("extension filenames must be UTF-8")?;
        if name_str.contains('\\') {
            bail!("extension filenames cannot contain backslashes");
        }
        // Fixtures, release paperwork and local secrets are never runtime inputs.
        let lower = name_str.to_ascii_lowercase();
        if name_str.starts_with('.')
            || matches!(
                lower.as_str(),
                "fixtures"
                    | "tests"
                    | "__tests__"
                    | "mocks"
                    | "input.json"
                    | "responses.json"
                    | "release.json"
                    | "credentials.json"
                    | "secrets.json"
                    | "tokens.json"
                    | "grants.json"
                    | "auth.json"
                    | "node_modules"
            )
            || lower.ends_with(".test.js")
            || lower.ends_with(".spec.js")
            || lower.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(ext, "env" | "pem" | "key" | "p12" | "pfx" | "zip")
            })
        {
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
            if out.len() > MAX_EXT_ARCHIVE_ENTRIES {
                bail!("extension exceeds the {MAX_EXT_ARCHIVE_ENTRIES} file limit");
            }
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
