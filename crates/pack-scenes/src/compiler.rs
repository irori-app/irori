//! Offline code-project compiler (`pack.ts` / `pack.mjs` + `.jsonc`).
//!
//! Strips TypeScript annotations in pure Rust (`ts_strip`), bundles local
//! relative modules safely confined to the project root, and evaluates them
//! inside an isolated `irori-ext-host` QuickJS worker via `pack.compile`
//! (zero network, zero FS, zero env/clock, 32 MiB RAM, 500 ms deadline).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core_io::archive_guard::{ensure_no_symlinks, relative_entry_path};
use serde_json::{Value, json};

use crate::jsonc::load_jsonc_project;
use crate::ts_strip::strip_typescript;

/// Maximum number of local modules collected for one `pack.ts` project.
pub const MAX_PROJECT_MODULES: usize = 64;
/// Maximum total bytes across all modules sent to `pack.compile` (1 MiB).
pub const MAX_TOTAL_MODULE_BYTES: usize = 1024 * 1024;
/// Maximum Content-Length response accepted from `pack.compile` (4 MiB).
const MAX_RPC_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
/// Compilation deadline enforced inside `irori-ext-host` QuickJS (500 ms).
pub const PACK_COMPILE_TIMEOUT_MS: u64 = 500;

/// Supported authoring entry files in a theme project directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectEntry {
    TypeScript(PathBuf),
    JavaScript(PathBuf),
    Jsonc(PathBuf),
    Json(PathBuf),
}

/// Detect the entry source file for a pack project directory.
/// Priority: `pack.ts` > `pack.mjs` > `manifest.jsonc` > `manifest.json`.
pub fn detect_project_entry(project_dir: &Path) -> Option<ProjectEntry> {
    if project_dir.join("pack.ts").is_file() {
        return Some(ProjectEntry::TypeScript(PathBuf::from("pack.ts")));
    }
    if project_dir.join("pack.mjs").is_file() {
        return Some(ProjectEntry::JavaScript(PathBuf::from("pack.mjs")));
    }
    if project_dir.join("manifest.jsonc").is_file() {
        return Some(ProjectEntry::Jsonc(PathBuf::from("manifest.jsonc")));
    }
    if project_dir.join("manifest.json").is_file() {
        return Some(ProjectEntry::Json(PathBuf::from("manifest.json")));
    }
    None
}

/// True when a file inside a project directory is a build-time authoring source
/// that must never be shipped inside a declarative `.irori-pack.zip`.
pub fn is_authoring_source_file(rel: &Path) -> bool {
    let ext = rel
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        ext.as_deref(),
        Some("ts" | "mts" | "cts" | "js" | "mjs" | "cjs" | "jsonc")
    ) || rel.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        matches!(
            n.to_ascii_lowercase().as_str(),
            "tsconfig.json" | "irori-pack.d.ts" | "readme.md"
        )
    })
}

/// Compile a pack project directory (`pack.ts`, `pack.mjs`, `manifest.jsonc`,
/// or `manifest.json`) into a deterministic canonical `manifest.json` value.
pub fn compile_project_dir(project_dir: &Path, ext_host_bin: Option<&Path>) -> Result<Value> {
    let entry = detect_project_entry(project_dir).with_context(|| {
        format!(
            "no pack.ts, pack.mjs, manifest.jsonc, or manifest.json found in {}",
            project_dir.display()
        )
    })?;
    match entry {
        ProjectEntry::Json(rel) | ProjectEntry::Jsonc(rel) => load_jsonc_project(project_dir, &rel),
        ProjectEntry::TypeScript(rel) | ProjectEntry::JavaScript(rel) => {
            let modules = collect_code_modules(project_dir, &rel)?;
            let bin = match ext_host_bin {
                Some(path) => path.to_path_buf(),
                None => irori_helper_ipc::bin_locate::find_workspace_binary(
                    "irori-ext-host",
                    std::env::var("IRORI_EXT_HOST_BIN").ok().as_deref(),
                )?,
            };
            let entry_key = normalize_module_key(&rel);
            invoke_pack_compile(&bin, &entry_key, &modules)
        }
    }
}

/// Collect and TS-strip the entry module and all statically imported relative
/// modules confined to `project_dir`.
pub(crate) fn collect_code_modules(
    project_dir: &Path,
    entry_rel: &Path,
) -> Result<BTreeMap<String, String>> {
    let safe_entry = relative_entry_path(entry_rel)
        .with_context(|| format!("invalid entry path `{}`", entry_rel.display()))?;
    let mut modules = BTreeMap::new();
    let mut total_bytes = 0usize;
    let mut queue = vec![safe_entry];
    let mut visited = BTreeSet::new();

    while let Some(rel) = queue.pop() {
        if !visited.insert(rel.clone()) {
            continue;
        }
        ensure!(
            modules.len() < MAX_PROJECT_MODULES,
            "code project exceeds {MAX_PROJECT_MODULES} local modules"
        );
        ensure_no_symlinks(project_dir, &rel)?;
        let full = project_dir.join(&rel);
        let raw = std::fs::read_to_string(&full)
            .with_context(|| format!("read module `{}`", rel.display()))?;
        let ext = rel
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let js_source = match ext.as_deref() {
            Some("ts" | "mts") => strip_typescript(&raw)
                .with_context(|| format!("strip TypeScript types in `{}`", rel.display()))?,
            Some("js" | "mjs") => raw,
            Some("json" | "jsonc") => {
                let parsed = load_jsonc_project(project_dir, &rel)?;
                format!("export default {};", serde_json::to_string(&parsed)?)
            }
            _ => bail!("unsupported imported module extension `{}`", rel.display()),
        };

        let parent = rel.parent().unwrap_or(Path::new(""));
        for spec in extract_import_specifiers(&js_source) {
            if is_builtin_sdk_specifier(&spec) {
                continue;
            }
            ensure!(
                spec.starts_with("./") || spec.starts_with("../"),
                "module `{}` imports disallowed external specifier `{spec}` (offline compiler only supports relative files and `./irori-pack`)",
                rel.display()
            );
            let joined = parent.join(&spec);
            let safe_dep = relative_entry_path(&joined).with_context(|| {
                format!(
                    "module `{}` import `{spec}` escapes project directory",
                    rel.display()
                )
            })?;
            queue.push(safe_dep);
        }

        total_bytes = total_bytes.saturating_add(js_source.len());
        ensure!(
            total_bytes <= MAX_TOTAL_MODULE_BYTES,
            "code project total module size exceeds {MAX_TOTAL_MODULE_BYTES} bytes"
        );
        modules.insert(normalize_module_key(&rel), js_source);
    }

    Ok(modules)
}

fn normalize_module_key(rel: &Path) -> String {
    let joined = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    format!("./{joined}")
}

fn is_builtin_sdk_specifier(spec: &str) -> bool {
    matches!(
        spec,
        "irori-pack" | "./irori-pack" | "./irori-pack.d.ts" | "./irori-pack.ts" | "./irori-pack.js"
    ) || spec.ends_with("/irori-pack")
        || spec.ends_with("/irori-pack.d.ts")
}

/// Extract static `from "..."` / `from '...'` module specifiers from stripped JS.
fn extract_import_specifiers(js: &str) -> Vec<String> {
    let mut specs = Vec::new();
    let lines: Vec<&str> = js.lines().collect();
    let mut i = 0usize;
    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();
        if !(trimmed.starts_with("import ") || trimmed.starts_with("export ")) {
            i += 1;
            continue;
        }
        let mut joined = trimmed.to_string();
        let mut consumed = 1usize;
        if trimmed.starts_with("import ") {
            while !joined.contains(" from ") && !joined.ends_with(';') && i + consumed < lines.len()
            {
                if let Some(&next) = lines.get(i + consumed) {
                    joined.push(' ');
                    joined.push_str(next.trim());
                }
                consumed += 1;
            }
        }
        if let Some((_, rest)) = joined.split_once(" from ") {
            let rest = rest.trim();
            if let Some(first) = rest.chars().next()
                && (first == '"' || first == '\'')
                && let Some(inner) = rest.get(1..)
                && let Some(end) = inner.find(first)
                && let Some(spec) = inner.get(..end)
            {
                specs.push(spec.to_string());
            }
        }
        i += consumed;
    }
    specs
}

/// Invoke `irori-ext-host` via synchronous `Content-Length` JSON-RPC 2.0 to
/// execute `pack.compile` inside an isolated ephemeral QuickJS runtime.
pub(crate) fn invoke_pack_compile(
    ext_host_bin: &Path,
    entry: &str,
    modules: &BTreeMap<String, String>,
) -> Result<Value> {
    let mut child = Command::new(ext_host_bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawn {} for pack.compile", ext_host_bin.display()))?;

    let req = json!({
        "jsonrpc": "2.0",
        "id": "h:1",
        "method": "pack.compile",
        "params": {
            "entry": entry,
            "modules": modules,
            "timeout_ms": PACK_COMPILE_TIMEOUT_MS,
        }
    });
    let payload = serde_json::to_vec(&req)?;
    let mut stdin = child.stdin.take().context("open stdin to irori-ext-host")?;
    write!(stdin, "Content-Length: {}\r\n\r\n", payload.len())?;
    stdin.write_all(&payload)?;
    stdin.flush()?;

    let stdout = child
        .stdout
        .take()
        .context("open stdout from irori-ext-host")?;
    let mut reader = BufReader::new(stdout);
    let response = read_content_length_json(&mut reader);
    // Drop stdin only after receiving the response so the worker flushes
    // stdout completely before exiting on stdin EOF.
    drop(stdin);
    let status = child.wait().context("wait for irori-ext-host")?;

    let resp_val = match response {
        Ok(val) => val,
        Err(err) => {
            let mut stderr_buf = String::new();
            if let Some(mut stderr) = child.stderr.take()
                && stderr.read_to_string(&mut stderr_buf).is_err()
            {
                stderr_buf.clear();
            }
            bail!(
                "pack.compile failed (exit {status}): {err:#}{}",
                if stderr_buf.trim().is_empty() {
                    String::new()
                } else {
                    format!("; stderr: {}", stderr_buf.trim())
                }
            );
        }
    };

    if let Some(err) = resp_val.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("pack.compile RPC error");
        bail!("pack.compile error: {msg}");
    }
    resp_val
        .get("result")
        .cloned()
        .context("pack.compile response missing `result`")
}

fn read_content_length_json<R: BufRead>(reader: &mut R) -> Result<Value> {
    let mut content_len: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        ensure!(n > 0, "unexpected EOF while reading pack.compile headers");
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("Content-Length")
        {
            content_len = Some(
                val.trim()
                    .parse::<usize>()
                    .context("invalid Content-Length header")?,
            );
        }
    }
    let len = content_len.context("missing Content-Length header in pack.compile response")?;
    ensure!(
        len <= MAX_RPC_RESPONSE_BYTES,
        "pack.compile response ({len} bytes) exceeds {MAX_RPC_RESPONSE_BYTES} byte cap"
    );
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).context("parse pack.compile JSON-RPC response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_local_modules_and_rejects_external_or_parent_imports() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("tokens.ts"),
            "export const ACCENT: string = '#4FD1C5';\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("pack.ts"),
            r#"
import { definePack } from "./irori-pack.d.ts";
import { ACCENT } from "./tokens.ts";
export default definePack({ id: "studio.demo", seed: { accent: ACCENT } });
"#,
        )
        .unwrap();

        let mods = collect_code_modules(dir.path(), Path::new("pack.ts")).unwrap();
        assert_eq!(mods.len(), 2);
        assert!(mods.contains_key("./pack.ts"));
        assert!(mods.contains_key("./tokens.ts"));

        // External npm package specifier rejected.
        std::fs::write(
            dir.path().join("bad_ext.ts"),
            "import fs from 'node:fs';\nexport default {};\n",
        )
        .unwrap();
        assert!(collect_code_modules(dir.path(), Path::new("bad_ext.ts")).is_err());

        // Parent directory traversal rejected.
        std::fs::write(
            dir.path().join("bad_parent.ts"),
            "import x from '../outside.ts';\nexport default x;\n",
        )
        .unwrap();
        assert!(collect_code_modules(dir.path(), Path::new("bad_parent.ts")).is_err());
    }

    #[test]
    fn classifies_authoring_sources_to_exclude_from_zip() {
        assert!(is_authoring_source_file(Path::new("pack.ts")));
        assert!(is_authoring_source_file(Path::new("components/hud.jsonc")));
        assert!(is_authoring_source_file(Path::new("irori-pack.d.ts")));
        assert!(is_authoring_source_file(Path::new("tsconfig.json")));
        assert!(!is_authoring_source_file(Path::new("manifest.json")));
        assert!(!is_authoring_source_file(Path::new("assets/cover.png")));
    }
}
