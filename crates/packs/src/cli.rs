//! Pure CLI handlers for `irori pack {new, check, build}`.
//!
//! Designed to be invoked by thin shims in `crates/irori/src/headless.rs`
//! without coupling CLI formatting or validation logic into the desktop shell.

use std::io::Write as _;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use serde::Serialize;

use crate::archive::{build_pack_archive, validate_pack_zip};
use crate::manifest::{
    PACK_MANIFEST_VERSION_V2, PACK_SCHEMA_URL, ThemeModePref, ThemeSeed, ValidationProfile,
    is_valid_hub_pack_id, slugify_pack_name,
};
use crate::validate::{
    DiagnosticFix, DiagnosticSeverity, ValidationReport, apply_fixes_to_pack_dir, validate_pack_dir,
};

/// Accept one path after consuming options that take a value.
pub fn first_positional(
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

/// Result returned by pack CLI handlers for thin shell wrappers to print and exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Options for `irori pack new <dir>`.
#[derive(Debug, Clone)]
pub struct PackNewOptions {
    pub dir: PathBuf,
    pub name: Option<String>,
    pub id: Option<String>,
    pub author: Option<String>,
}

/// Options for `irori pack check <dir|zip> [--fix] [--hub] [--json]`.
#[derive(Debug, Clone)]
pub struct PackCheckOptions {
    pub target: PathBuf,
    pub fix: bool,
    pub hub: bool,
    pub json: bool,
}

/// Options for `irori pack build <dir> [--output <zip>]`.
#[derive(Debug, Clone)]
pub struct PackBuildOptions {
    pub source_dir: PathBuf,
    pub output: Option<PathBuf>,
}

#[derive(Serialize)]
struct MinimalStarterManifest {
    #[serde(rename = "$schema")]
    schema: String,
    manifest_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    seed: ThemeSeed,
}

/// Create a v2 starter that can be checked, built and installed as-is.
pub fn handle_pack_new(opts: &PackNewOptions) -> Result<CliOutput> {
    create_starter(opts, ValidationProfile::HubStrict)
}

fn resolve_starter_identity(
    opts: &PackNewOptions,
    profile: ValidationProfile,
) -> Result<(Option<String>, String)> {
    let id = match (profile, opts.id.as_deref()) {
        (ValidationProfile::LocalDraft, Some(_)) => bail!("--draft and --id cannot be combined"),
        (ValidationProfile::LocalDraft, None) => None,
        (_, Some(id)) if is_valid_hub_pack_id(id) => Some(id.to_owned()),
        (_, Some(_)) => {
            bail!("use an id like community.aurora or omit --id and use --draft for local work")
        }
        (_, None) => {
            let folder = opts
                .dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("pack");
            // Names without any ASCII letters or digits otherwise all produce "pack".
            let slug = if folder.bytes().any(|b| b.is_ascii_alphanumeric()) {
                slugify_pack_name(folder)
            } else {
                format!("pack-{}", uuid::Uuid::new_v4().simple())
            };
            Some(format!("community.{}", slug.trim_end_matches('-')))
        }
    };
    let display_name = opts
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            opts.dir
                .file_name()
                .and_then(|s| s.to_str())
                .map(title_case_from_dir)
                .unwrap_or_else(|| "My Irori Pack".to_string())
        });
    Ok((id, display_name))
}

/// Explicit local drafts preserve the original minimal file format.
pub fn create_starter(opts: &PackNewOptions, profile: ValidationProfile) -> Result<CliOutput> {
    let (id, display_name) = resolve_starter_identity(opts, profile)?;
    let manifest_path = opts.dir.join("manifest.json");
    if std::fs::symlink_metadata(&manifest_path).is_ok() {
        bail!("refusing to overwrite existing {}", manifest_path.display());
    }
    std::fs::create_dir_all(&opts.dir)
        .with_context(|| format!("create pack directory {}", opts.dir.display()))?;

    let version = id.as_ref().map(|_| "0.1.0".to_string());
    let starter = MinimalStarterManifest {
        schema: install_editor_schema(&opts.dir, PACK_SCHEMA_URL)?,
        manifest_version: PACK_MANIFEST_VERSION_V2,
        id,
        name: display_name,
        version,
        author: opts.author.clone(),
        seed: ThemeSeed {
            mode: ThemeModePref::Auto,
            background: "#121016".to_string(),
            surface: "#1c1824".to_string(),
            foreground: "#f3effa".to_string(),
            accent: "#ff6b2c".to_string(),
            highlight: Some("#ff8e53".to_string()),
        },
    };
    let rendered =
        serde_json::to_string_pretty(&starter).context("serialize starter manifest.json")?;
    let mut file = std::fs::File::create_new(&manifest_path)
        .with_context(|| format!("create {}", manifest_path.display()))?;
    writeln!(file, "{rendered}").with_context(|| format!("write {}", manifest_path.display()))?;

    Ok(CliOutput {
        exit_code: 0,
        stdout: format!("Created pack starter in {}\n", opts.dir.display()),
        stderr: String::new(),
    })
}

/// Create a TypeScript `pack.ts` starter with offline `irori-pack.d.ts` types
/// and `tsconfig.json` (zero Node.js or `node_modules` required).
pub fn create_code_starter(opts: &PackNewOptions, profile: ValidationProfile) -> Result<CliOutput> {
    let (id, display_name) = resolve_starter_identity(opts, profile)?;
    for existing in [
        "pack.ts",
        "manifest.json",
        "irori-pack.d.ts",
        "tsconfig.json",
    ] {
        let path = opts.dir.join(existing);
        if std::fs::symlink_metadata(&path).is_ok() {
            bail!("refusing to overwrite existing {}", path.display());
        }
    }
    std::fs::create_dir_all(&opts.dir)
        .with_context(|| format!("create pack directory {}", opts.dir.display()))?;

    let dts_path = opts.dir.join("irori-pack.d.ts");
    let mut dts = std::fs::File::create_new(&dts_path)
        .with_context(|| format!("create {}", dts_path.display()))?;
    dts.write_all(irori_pack_scenes::IRORI_PACK_DTS.as_bytes())
        .with_context(|| format!("write {}", dts_path.display()))?;

    let tsconfig_path = opts.dir.join("tsconfig.json");
    let mut tsconfig = std::fs::File::create_new(&tsconfig_path)
        .with_context(|| format!("create {}", tsconfig_path.display()))?;
    tsconfig
        .write_all(
            br#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "strict": true,
    "noEmit": true,
    "allowImportingTsExtensions": true
  },
  "include": ["pack.ts", "irori-pack.d.ts"]
}
"#,
        )
        .with_context(|| format!("write {}", tsconfig_path.display()))?;

    let id_line = match &id {
        Some(v) => format!(
            "  id: {},\n  version: \"0.1.0\",\n",
            serde_json::to_string(v)?
        ),
        None => String::new(),
    };
    let author_line = match &opts.author {
        Some(a) => format!("  author: {},\n", serde_json::to_string(a)?),
        None => String::new(),
    };
    let name_json = serde_json::to_string(&display_name)?;
    let pack_ts = format!(
        r##"import {{
  actions,
  allGamesTrigger,
  artwork,
  boolState,
  button,
  clock,
  column,
  definePack,
  drawer,
  hudOverlay,
  logo,
  metadata,
  row,
  searchTrigger,
  spacer,
  title,
  toggleAllGames,
  toggleState,
  variant,
  virtualOrbit,
  zStack,
}} from "./irori-pack";

export default definePack({{
  manifest_version: 2,
{id_line}  name: {name_json},
{author_line}  targets: ["desktop", "bigpicture"],
  seed: {{
    mode: "dark",
    background: "#0d1117",
    surface: "#161d29",
    foreground: "#eef4fb",
    accent: "#4fd1c5",
    highlight: "#76e4dc",
  }},
  scenes: {{
    "desktop.library": zStack({{
      id: "desktop-stage",
      state: {{
        show_details: boolState(true),
      }},
      drawer: drawer({{ id: "all-games-drawer", kind: "virtual_grid" }}),
      layers: [
        artwork({{
          id: "hero-bg",
          source: "game.hero",
          fallback: "game.cover",
          vignette: "bottom_heavy",
          pointer_events: "passthrough",
        }}),
        hudOverlay({{
          id: "top-hud",
          anchor: "top",
          padding_rem: 1.5,
          gap_rem: 1.0,
          children: [
            row({{
              id: "top-bar",
              gap_rem: 0.75,
              children: [
                searchTrigger({{ id: "search-btn" }}),
                allGamesTrigger({{ id: "all-btn", on_press: toggleAllGames() }}),
                button({{
                  id: "details-toggle",
                  label: "Details",
                  on_press: toggleState("show_details"),
                }}),
                spacer({{ id: "bar-spacer", grow: 1 }}),
                clock({{ id: "hud-clock" }}),
              ],
            }}),
            column({{
              id: "hero-info",
              gap_rem: 0.5,
              max_width_rem: 38,
              when: "state.show_details",
              children: [
                logo({{ id: "game-logo", when: "game.has_logo" }}),
                title({{ id: "game-title", when: "!game.has_logo" }}),
                metadata({{ id: "game-meta" }}),
                actions({{ id: "game-actions" }}),
              ],
            }}),
          ],
        }}),
        virtualOrbit({{
          id: "main-orbit",
          anchor: "bottom",
          height_rem: 16,
          orbit: {{
            visible: 9,
            follow_selection: true,
            curve: "arc",
            card_width_rem: 9.5,
            card_height_rem: 13.5,
            focus_scale: 1.18,
          }},
          variants: [variant({{ input_mode: "gamepad", scale: 1.05 }})],
        }}),
      ],
    }}),
  }},
}});
"##
    );

    let pack_path = opts.dir.join("pack.ts");
    let mut file = std::fs::File::create_new(&pack_path)
        .with_context(|| format!("create {}", pack_path.display()))?;
    file.write_all(pack_ts.as_bytes())
        .with_context(|| format!("write {}", pack_path.display()))?;

    Ok(CliOutput {
        exit_code: 0,
        stdout: format!(
            "Created TypeScript pack starter in {} (pack.ts + irori-pack.d.ts + tsconfig.json)\n",
            opts.dir.display()
        ),
        stderr: String::new(),
    })
}

/// Validate a pack directory or `.irori-pack.zip` archive, optionally applying
/// `--fix` auto-repairs on directories and emitting JSON with `--json`.
pub fn handle_pack_check(opts: &PackCheckOptions) -> Result<CliOutput> {
    check_with_policy(opts, false)
}
pub fn check_with_policy(opts: &PackCheckOptions, strict: bool) -> Result<CliOutput> {
    let is_dir = opts.target.is_dir();
    let is_file = opts.target.is_file();
    if !is_dir && !is_file {
        bail!("pack target does not exist: {}", opts.target.display());
    }
    let profile = if opts.hub || is_file {
        ValidationProfile::HubStrict
    } else {
        ValidationProfile::LocalDraft
    };

    let mut report = if is_dir {
        validate_pack_dir(&opts.target, profile)
    } else {
        validate_pack_zip(&opts.target, profile)?
    };

    let mut changes = String::new();
    let mut applied_fixes = 0usize;
    let mut fix_skipped_note = false;
    let is_single_json = is_dir
        && matches!(
            irori_pack_scenes::compiler::detect_project_entry(&opts.target),
            Some(irori_pack_scenes::compiler::ProjectEntry::Json(_))
        );
    let has_fixable = !report.is_ok() && report.diagnostics.iter().any(|d| d.fix.is_some());
    if opts.fix && is_dir && has_fixable {
        if is_single_json {
            if !opts.json {
                for diagnostic in &report.diagnostics {
                    if let Some(DiagnosticFix::ReplaceColor {
                        field_path,
                        old_value,
                        new_value,
                    }) = &diagnostic.fix
                    {
                        changes.push_str(&format!("  {field_path}: {old_value} -> {new_value}\n"));
                    }
                }
            }
            applied_fixes = apply_fixes_to_pack_dir(&opts.target, &report.diagnostics)?;
            if applied_fixes > 0 {
                report = validate_pack_dir(&opts.target, profile);
            }
        } else {
            fix_skipped_note = true;
        }
    }

    let exit_code = i32::from(
        !report.is_ok()
            || (strict
                && report
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == DiagnosticSeverity::Warning)),
    );
    let stdout = if opts.json {
        serde_json::to_string_pretty(&report).context("serialize validation report")? + "\n"
    } else {
        let mut output = format_human_report(&report, applied_fixes);
        if applied_fixes > 0 {
            output.push_str(&changes);
        }
        if fix_skipped_note {
            output.push_str(
                "Note: --fix only edits single-file manifest.json projects; update the source file manually.\n",
            );
        }
        output
    };

    Ok(CliOutput {
        exit_code,
        stdout,
        stderr: String::new(),
    })
}

/// Validate `opts.source_dir` under [`ValidationProfile::HubStrict`] and build
/// a `.irori-pack.zip` archive.
pub fn handle_pack_build(opts: &PackBuildOptions) -> Result<CliOutput> {
    if !opts.source_dir.is_dir() {
        bail!(
            "pack source directory does not exist: {}",
            opts.source_dir.display()
        );
    }

    let report = validate_pack_dir(&opts.source_dir, ValidationProfile::HubStrict);
    if !report.is_ok() {
        return Ok(CliOutput {
            exit_code: 1,
            stdout: String::new(),
            stderr: format_human_report(&report, 0),
        });
    }

    let output_path = match &opts.output {
        Some(p) => p.clone(),
        None => {
            let slug = report
                .pack_id
                .as_deref()
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    opts.source_dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(slugify_pack_name)
                        .unwrap_or_else(|| "pack".to_string())
                });
            let parent = opts
                .source_dir
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new("."));
            parent.join(format!("{slug}.irori-pack.zip"))
        }
    };

    let built = build_pack_archive(&opts.source_dir, &output_path)?;
    Ok(CliOutput {
        exit_code: 0,
        stdout: format!(
            "Built {} ({} entries, {} bytes)\n",
            built.output_path.display(),
            built.entry_count,
            built.archive_bytes
        ),
        stderr: String::new(),
    })
}

/// Keep the canonical schema ID inside the document, but resolve the editor
/// hint from the project folder and the unpacked ZIP, even without a network.
fn install_editor_schema(dir: &std::path::Path, url: &str) -> Result<String> {
    let (_, name) = url
        .rsplit_once('/')
        .context("missing editor schema filename")?;
    let target = dir.join(name);
    let mut file = tempfile::NamedTempFile::new_in(dir).context("stage theme editor schema")?;
    let schema = include_bytes!(concat!(env!("OUT_DIR"), "/pack-v2.schema.json.zst"));
    zstd::stream::copy_decode(&schema[..], &mut file)?;
    file.persist_noclobber(&target).with_context(|| {
        format!(
            "cannot create {} without overwriting existing files",
            target.display()
        )
    })?;
    Ok(format!("./{name}"))
}

fn title_case_from_dir(dir: &str) -> String {
    let words: Vec<String> = dir
        .split(['-', '_', ' '])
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
        "My Irori Pack".to_string()
    } else {
        words.join(" ")
    }
}

fn format_human_report(report: &ValidationReport, applied_fixes: usize) -> String {
    let mut out = String::new();
    if applied_fixes > 0 {
        out.push_str(&format!(
            "Applied {applied_fixes} automatic color fix(es).\n"
        ));
    }
    if report.is_ok() {
        out.push_str(&format!(
            "OK: pack `{}` passed {:?} validation ({} warning(s)).\n",
            report.pack_id.as_deref().unwrap_or("<unnamed>"),
            report.profile,
            report.warning_count()
        ));
        if report
            .diagnostics
            .iter()
            .any(|d| d.code == "manifest.draft_only")
        {
            out.push_str(
                "Valid for local preview only. Set id and version, then run pack check --hub.\n",
            );
        } else {
            out.push_str("Ready to share.\n");
        }
    } else {
        out.push_str(&format!(
            "FAIL: pack `{}` has {} error(s), {} warning(s) ({:?}):\n",
            report.pack_id.as_deref().unwrap_or("<unnamed>"),
            report.error_count(),
            report.warning_count(),
            report.profile
        ));
    }
    for diag in &report.diagnostics {
        let tag = match diag.severity {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warn",
        };
        out.push_str(&format!(
            "  [{tag}] {} ({}): {}\n",
            diag.field_path, diag.code, diag.message
        ));
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "editor_tests.rs"]
mod editor_tests;
