//! Lenient parsers for external launcher saved game copies (`setup_inputs` /
//! `copies`) and player launch options (RecompLauncher `args` / `env` and
//! Quiver 4.x Steam-style `launch.command`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{clean_cur_dir, is_clean_abs_path};
use crate::manifest::safe_rel_path;

/// Steam's placeholder for the game executable inside a launch command line.
const COMMAND_TOKEN: &str = "%command%";

/// One game copy / setup input saved by an external launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalInputCopy {
    /// Original user-owned file or folder path (cleaned, absolute).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// True when the external launcher already placed/copied/linked the copy
    /// inside the install folder (Quiver 4.x `copies.<id>.placed`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placed: bool,
    /// Relative path inside the install folder when `placed` specifies one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed_rel: Option<String>,
}

/// Player-configured launch options imported from an external launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalLaunchOptions {
    /// Environment variables (`KEY=VALUE`) set before `%command%` or in launcher env.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<(String, String)>,
    /// Extra wrapper commands before `%command%` (excluding recognized
    /// `gamemoderun`/`mangohud`), as `(exe, args_string)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrappers: Vec<(String, String)>,
    /// Whether `gamemoderun` appeared before `%command%`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_mode: bool,
    /// Whether `mangohud` appeared before `%command%`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mangohud: bool,
    /// Game command-line arguments formatted as a single `launcherArgs` string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

impl ExternalLaunchOptions {
    pub fn is_empty(&self) -> bool {
        self.env.is_empty()
            && self.wrappers.is_empty()
            && !self.game_mode
            && !self.mangohud
            && self
                .args
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
    }
}

fn clean_external_path(base: &Path, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let path = Path::new(trimmed);
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let joined = if path.is_absolute() {
        clean_cur_dir(path)
    } else {
        clean_cur_dir(&base.join(path))
    };
    is_clean_abs_path(&joined).then_some(joined)
}

/// Parse RecompLauncher `library.json` `setup_inputs` object (`id -> path` or
/// `id -> { "path": ... }`).
pub(super) fn parse_rl_setup_inputs(
    val: &Value,
    install_dir: &Path,
) -> BTreeMap<String, ExternalInputCopy> {
    let mut out = BTreeMap::new();
    let Some(map) = val.as_object() else {
        return out;
    };
    for (id, entry) in map {
        let key = id.trim();
        if key.is_empty() {
            continue;
        }
        let raw_path = entry
            .as_str()
            .or_else(|| entry.get("path").and_then(Value::as_str));
        if let Some(path) = raw_path.and_then(|p| clean_external_path(install_dir, p)) {
            out.insert(
                key.to_owned(),
                ExternalInputCopy {
                    path: Some(path),
                    placed: false,
                    placed_rel: None,
                },
            );
        }
    }
    out
}

/// Parse RecompLauncher `args` (string or array of strings) and optional `env` map.
pub(super) fn parse_rl_launch_options(args_val: &Value, env_val: &Value) -> ExternalLaunchOptions {
    let mut opts = ExternalLaunchOptions::default();
    if let Some(s) = args_val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        opts.args = Some(s.to_owned());
    } else if let Some(arr) = args_val.as_array() {
        let parts: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
            .map(str::to_owned)
            .collect();
        if !parts.is_empty() {
            opts.args = Some(join_launch_args(&parts));
        }
    }
    if let Some(map) = env_val.as_object() {
        for (k, v) in map {
            let key = k.trim();
            if is_env_var_name(key)
                && let Some(val) = v.as_str()
            {
                push_env(&mut opts.env, key, val);
            }
        }
    }
    opts
}

/// Parse Quiver 4.x `installs.json` `copies` object (`id -> { path, placed }`
/// or string shorthand).
pub(super) fn parse_quiver_copies(
    val: &Value,
    install_dir: &Path,
) -> BTreeMap<String, ExternalInputCopy> {
    let mut out = BTreeMap::new();
    let Some(map) = val.as_object() else {
        return out;
    };
    for (id, entry) in map {
        let key = id.trim();
        if key.is_empty() {
            continue;
        }
        if let Some(raw) = entry.as_str() {
            if let Some(path) = clean_external_path(install_dir, raw) {
                out.insert(
                    key.to_owned(),
                    ExternalInputCopy {
                        path: Some(path),
                        placed: false,
                        placed_rel: None,
                    },
                );
            }
            continue;
        }
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let mut path = obj
            .get("path")
            .and_then(Value::as_str)
            .and_then(|p| clean_external_path(install_dir, p));
        let (placed, placed_rel) = match obj.get("placed") {
            Some(Value::Bool(b)) => (*b, None),
            Some(Value::String(raw)) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    (false, None)
                } else {
                    let p = Path::new(trimmed);
                    if p.is_absolute() {
                        if let Some(clean) = clean_external_path(install_dir, trimmed) {
                            let rel = clean
                                .strip_prefix(install_dir)
                                .ok()
                                .filter(|r| !r.as_os_str().is_empty())
                                .map(|r| r.to_string_lossy().replace('\\', "/"));
                            if path.is_none() && rel.is_none() {
                                path = Some(clean);
                            }
                            (true, rel)
                        } else {
                            (false, None)
                        }
                    } else if let Ok(rel) = safe_rel_path(trimmed)
                        && !rel.as_os_str().is_empty()
                    {
                        (true, Some(rel.to_string_lossy().replace('\\', "/")))
                    } else {
                        (false, None)
                    }
                }
            }
            _ => (false, None),
        };
        if path.is_some() || placed {
            out.insert(
                key.to_owned(),
                ExternalInputCopy {
                    path,
                    placed,
                    placed_rel,
                },
            );
        }
    }
    out
}

/// Parse Quiver 4.x `launch.command` (Steam-style `VAR=val wrapper %command% args`
/// or bare arguments) with optional fallback `launch.args`.
pub(super) fn parse_quiver_launch_options(
    command: Option<&str>,
    args_val: &Value,
) -> ExternalLaunchOptions {
    if let Some(cmd) = command.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_steam_style_command(cmd);
    }
    parse_rl_launch_options(args_val, &Value::Null)
}

/// Parse a Steam-style launch command (`VAR=value wrapper %command% args`, or
/// bare game arguments when `%command%` is absent).
pub(crate) fn parse_steam_style_command(raw: &str) -> ExternalLaunchOptions {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ExternalLaunchOptions::default();
    }
    let tokens = split_posix_tokens(trimmed);
    let Some(cmd_pos) = tokens.iter().position(|t| t == COMMAND_TOKEN) else {
        return ExternalLaunchOptions {
            args: Some(trimmed.to_owned()),
            ..Default::default()
        };
    };

    let mut out = ExternalLaunchOptions::default();
    let before = tokens.get(..cmd_pos).unwrap_or_default();
    let after = tokens.get(cmd_pos + 1..).unwrap_or_default();

    let mut idx = 0usize;
    // Allow leading `env` command before `KEY=VALUE` assignments.
    if before.get(idx).map(String::as_str) == Some("env")
        && before
            .get(idx + 1)
            .is_some_and(|next| split_env_assignment(next).is_some())
    {
        idx += 1;
    }
    while let Some(tok) = before.get(idx) {
        if let Some((k, v)) = split_env_assignment(tok) {
            push_env(&mut out.env, k, v);
            idx += 1;
        } else {
            break;
        }
    }

    let mut rest = before.get(idx..).unwrap_or_default().to_vec();
    loop {
        match rest.first().map(String::as_str) {
            Some("gamemoderun") => {
                out.game_mode = true;
                rest.remove(0);
            }
            Some("mangohud") => {
                out.mangohud = true;
                rest.remove(0);
                if rest.first().is_some_and(|t| t == "--dlsym") {
                    rest.remove(0);
                }
            }
            _ => break,
        }
    }
    if !rest.is_empty() {
        let exe = rest.remove(0);
        out.wrappers.push((exe, join_launch_args(&rest)));
    }
    if !after.is_empty() {
        out.args = Some(join_launch_args(after));
    }
    out
}

fn is_env_var_name(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_env_assignment(token: &str) -> Option<(&str, &str)> {
    let (k, v) = token.split_once('=')?;
    is_env_var_name(k).then_some((k, v))
}

fn push_env(env: &mut Vec<(String, String)>, key: &str, value: &str) {
    env.retain(|(k, _)| k != key);
    env.push((key.to_owned(), value.to_owned()));
}

/// Join argv elements into a single launch-arguments string, double-quoting
/// elements that are empty or contain whitespace/quotes.
pub(super) fn join_launch_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) || a.contains('"') {
                let escaped = a.replace('\\', r"\\").replace('"', r#"\""#);
                format!("\"{escaped}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_posix_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(&n) = chars.peek()
                    && (n == '"' || n == '\\')
                {
                    cur.push(n);
                    chars.next();
                } else {
                    cur.push('\\');
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_token = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    in_token = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            (None, c) => {
                cur.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_style_command_with_env_wrappers_and_args() {
        let parsed = parse_steam_style_command(
            r#"env FOO=1 BAR="hello world" gamemoderun mangohud --dlsym gamescope -W 1920 -- %command% --fps 60 --title "Silent Hill""#,
        );
        assert_eq!(
            parsed.env,
            vec![
                ("FOO".into(), "1".into()),
                ("BAR".into(), "hello world".into())
            ]
        );
        assert!(parsed.game_mode);
        assert!(parsed.mangohud);
        assert_eq!(
            parsed.wrappers,
            vec![("gamescope".into(), "-W 1920 --".into())]
        );
        assert_eq!(
            parsed.args.as_deref(),
            Some(r#"--fps 60 --title "Silent Hill""#)
        );

        let bare = parse_steam_style_command("--fullscreen --fps 60");
        assert!(bare.env.is_empty());
        assert!(bare.wrappers.is_empty());
        assert!(!bare.game_mode);
        assert!(!bare.mangohud);
        assert_eq!(bare.args.as_deref(), Some("--fullscreen --fps 60"));
    }

    #[test]
    fn parses_rl_setup_inputs_and_quiver_copies_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let install_dir = dir.path().join("game");
        let rom_path = dir.path().join("roms/Silent Hill (USA).cue");

        let rl_val = serde_json::json!({
            "game": rom_path,
            "bios": {"path": dir.path().join("bios.bin")},
            "escape": "../../etc/passwd"
        });
        let rl_inputs = parse_rl_setup_inputs(&rl_val, &install_dir);
        assert_eq!(rl_inputs.len(), 2);
        assert_eq!(rl_inputs["game"].path.as_deref(), Some(rom_path.as_path()));
        assert!(!rl_inputs["game"].placed);
        assert!(!rl_inputs.contains_key("escape"));

        let q_val = serde_json::json!({
            "disc": {"path": rom_path, "placed": false},
            "rom": {"path": dir.path().join("oot.z64"), "placed": true},
            "placed_rel": {"path": dir.path().join("sm64.z64"), "placed": "roms/baserom.z64"},
            "bad": {"path": "../../secret", "placed": "../bad"}
        });
        let q_inputs = parse_quiver_copies(&q_val, &install_dir);
        assert_eq!(q_inputs.len(), 3);
        assert!(!q_inputs["disc"].placed);
        assert!(q_inputs["rom"].placed);
        assert_eq!(q_inputs["rom"].placed_rel, None);
        assert!(q_inputs["placed_rel"].placed);
        assert_eq!(
            q_inputs["placed_rel"].placed_rel.as_deref(),
            Some("roms/baserom.z64")
        );
        assert!(!q_inputs.contains_key("bad"));
    }
}
