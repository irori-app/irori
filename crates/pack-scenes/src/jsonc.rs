//! Multi-file JSONC loader for theme projects (`//` and `/* */` comments,
//! trailing commas, static `$vars` tokens, and `$include` confined to the
//! project root via `irori_core_io::archive_guard`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core_io::archive_guard::{ensure_no_symlinks, relative_entry_path};
use serde_json::{Map, Value};

/// Maximum `$include` nesting depth.
pub const MAX_INCLUDE_DEPTH: usize = 16;
/// Maximum total JSONC files read for one project.
pub const MAX_INCLUDE_FILES: usize = 64;
/// Maximum size in bytes of a single JSONC file.
pub const MAX_JSONC_FILE_BYTES: usize = 512 * 1024;

/// Strip `//` line comments, `/* ... */` block comments, and trailing commas
/// before `]` or `}` while preserving string literals and escape sequences.
pub(crate) fn strip_jsonc(input: &str) -> Result<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;

    while let Some(&ch) = chars.get(i) {
        if in_str {
            no_comments.push(ch);
            if ch == '\\' {
                if let Some(&esc) = chars.get(i + 1) {
                    no_comments.push(esc);
                    i += 2;
                    continue;
                }
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            no_comments.push(ch);
            i += 1;
        } else if ch == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while let Some(&c) = chars.get(i) {
                if c == '\n' {
                    no_comments.push('\n');
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if ch == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            let mut closed = false;
            while let Some(&c) = chars.get(i) {
                if c == '*' && chars.get(i + 1) == Some(&'/') {
                    closed = true;
                    i += 2;
                    break;
                }
                if c == '\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            ensure!(closed, "unterminated block comment in JSONC");
        } else {
            no_comments.push(ch);
            i += 1;
        }
    }

    // Remove trailing commas immediately before `]` or `}` (outside strings).
    let stripped_chars: Vec<char> = no_comments.chars().collect();
    let mut out = String::with_capacity(no_comments.len());
    let mut j = 0;
    in_str = false;
    while let Some(&ch) = stripped_chars.get(j) {
        if in_str {
            out.push(ch);
            if ch == '\\' {
                if let Some(&esc) = stripped_chars.get(j + 1) {
                    out.push(esc);
                    j += 2;
                    continue;
                }
            } else if ch == '"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            j += 1;
        } else if ch == ',' {
            let mut look = j + 1;
            while let Some(&w) = stripped_chars.get(look) {
                if w.is_whitespace() {
                    look += 1;
                } else {
                    break;
                }
            }
            if matches!(stripped_chars.get(look), Some(']' | '}')) {
                j += 1;
            } else {
                out.push(ch);
                j += 1;
            }
        } else {
            out.push(ch);
            j += 1;
        }
    }
    Ok(out)
}

/// Parse a standalone JSONC string into a `serde_json::Value`.
pub(crate) fn parse_jsonc(input: &str) -> Result<Value> {
    let clean = strip_jsonc(input)?;
    serde_json::from_str(&clean).context("parse JSONC document")
}

/// Load a multi-file JSONC entry (`manifest.jsonc` or `manifest.json`) inside
/// `project_root`, resolving `$vars` and relative `$include` entries safely.
pub fn load_jsonc_project(project_root: &Path, entry_rel: &Path) -> Result<Value> {
    let rel = relative_entry_path(entry_rel)
        .with_context(|| format!("invalid JSONC entry path `{}`", entry_rel.display()))?;
    let mut state = LoadState {
        root: project_root,
        files_read: 0,
        active_stack: BTreeSet::new(),
        vars: BTreeMap::new(),
    };
    let mut value = state.load_file(&rel, 0)?;
    resolve_vars(&mut value, &state.vars)?;
    Ok(value)
}

struct LoadState<'a> {
    root: &'a Path,
    files_read: usize,
    active_stack: BTreeSet<PathBuf>,
    vars: BTreeMap<String, Value>,
}

impl LoadState<'_> {
    fn load_file(&mut self, rel: &Path, depth: usize) -> Result<Value> {
        ensure!(
            depth <= MAX_INCLUDE_DEPTH,
            "$include nesting exceeded {MAX_INCLUDE_DEPTH}"
        );
        self.files_read += 1;
        ensure!(
            self.files_read <= MAX_INCLUDE_FILES,
            "JSONC project exceeded {MAX_INCLUDE_FILES} included files"
        );
        ensure!(
            self.active_stack.insert(rel.to_path_buf()),
            "cyclic $include detected at `{}`",
            rel.display()
        );
        ensure_no_symlinks(self.root, rel)?;
        let full = self.root.join(rel);
        let meta = std::fs::metadata(&full)
            .with_context(|| format!("stat JSONC file `{}`", rel.display()))?;
        ensure!(
            meta.len() as usize <= MAX_JSONC_FILE_BYTES,
            "JSONC file `{}` exceeds {MAX_JSONC_FILE_BYTES} bytes",
            rel.display()
        );
        let raw = std::fs::read_to_string(&full)
            .with_context(|| format!("read JSONC file `{}`", rel.display()))?;
        let mut parsed =
            parse_jsonc(&raw).with_context(|| format!("parse JSONC file `{}`", rel.display()))?;
        let parent = rel.parent().unwrap_or(Path::new(""));
        if let Value::Object(obj) = &mut parsed
            && let Some(vars_val) = obj.remove("$vars")
        {
            let Value::Object(map) = vars_val else {
                bail!("$vars must be a JSON object in `{}`", rel.display());
            };
            for (k, v) in map {
                ensure!(
                    irori_addon_options::identifier(&k),
                    "invalid $vars token `{k}` in `{}`",
                    rel.display()
                );
                self.vars.entry(k).or_insert(v);
            }
        }
        let expanded = self.expand_includes(parsed, parent, depth)?;
        self.active_stack.remove(rel);
        Ok(expanded)
    }

    fn expand_includes(&mut self, value: Value, base_dir: &Path, depth: usize) -> Result<Value> {
        match value {
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.expand_includes(item, base_dir, depth)?);
                }
                Ok(Value::Array(out))
            }
            Value::Object(mut map) => {
                if let Some(inc_val) = map.remove("$include") {
                    let inc_str = inc_val
                        .as_str()
                        .context("$include target must be a relative path string")?;
                    let joined = base_dir.join(inc_str);
                    let safe_rel = relative_entry_path(&joined)
                        .with_context(|| format!("$include `{inc_str}` escapes project root"))?;
                    let mut included = self.load_file(&safe_rel, depth + 1)?;
                    if !map.is_empty() {
                        let Value::Object(target_obj) = &mut included else {
                            bail!(
                                "$include `{inc_str}` must resolve to an object when sibling overrides exist"
                            );
                        };
                        let mut overrides = Map::new();
                        for (k, v) in map {
                            overrides.insert(k, self.expand_includes(v, base_dir, depth)?);
                        }
                        for (k, v) in overrides {
                            target_obj.insert(k, v);
                        }
                    }
                    Ok(included)
                } else {
                    let mut out = Map::with_capacity(map.len());
                    for (k, v) in map {
                        out.insert(k, self.expand_includes(v, base_dir, depth)?);
                    }
                    Ok(Value::Object(out))
                }
            }
            other => Ok(other),
        }
    }
}

fn resolve_vars(value: &mut Value, vars: &BTreeMap<String, Value>) -> Result<()> {
    match value {
        Value::String(s) => {
            if let Some(key) = s.strip_prefix("$var.") {
                let replacement = vars
                    .get(key)
                    .with_context(|| format!("unknown $vars token `{key}`"))?;
                *value = replacement.clone();
            }
        }
        Value::Array(items) => {
            for item in items {
                resolve_vars(item, vars)?;
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                resolve_vars(v, vars)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_jsonc_with_comments_trailing_commas_vars_and_includes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("components")).unwrap();
        std::fs::write(
            dir.path().join("components/hud.jsonc"),
            r#"{
                // HUD block with trailing comma
                "id": "hud",
                "kind": "column",
                "padding_rem": "$var.pad",
            }"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("manifest.jsonc"),
            r##"{
                /* top-level vars */
                "$vars": { "pad": 2.5, "accent": "#4FD1C5", },
                "id": "studio.demo",
                "accent": "$var.accent",
                "hud": {
                    "$include": "./components/hud.jsonc",
                    "max_width_rem": 38,
                },
            }"##,
        )
        .unwrap();

        let doc = load_jsonc_project(dir.path(), Path::new("manifest.jsonc")).unwrap();
        assert_eq!(doc["accent"], "#4FD1C5");
        assert_eq!(doc["hud"]["id"], "hud");
        assert_eq!(doc["hud"]["padding_rem"], 2.5);
        assert_eq!(doc["hud"]["max_width_rem"], 38);
    }

    #[test]
    fn rejects_parent_traversal_and_cycles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("escape.jsonc"),
            r#"{ "$include": "../secret.json" }"#,
        )
        .unwrap();
        assert!(load_jsonc_project(dir.path(), Path::new("escape.jsonc")).is_err());

        std::fs::write(dir.path().join("a.jsonc"), r#"{ "$include": "./b.jsonc" }"#).unwrap();
        std::fs::write(dir.path().join("b.jsonc"), r#"{ "$include": "./a.jsonc" }"#).unwrap();
        assert!(load_jsonc_project(dir.path(), Path::new("a.jsonc")).is_err());
    }
}
