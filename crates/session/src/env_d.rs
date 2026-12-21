//! Safe `systemd` `environment.d(5)` parser for user session overrides
//! (`~/.config/environment.d/*.conf`), without executing shell commands.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Read and parse a single `environment.d`-style `KEY=VALUE` file.
/// Missing or unreadable files return an empty map.
pub fn load_file(path: &Path, base_env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let Ok(contents) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    parse_contents(&contents, base_env).into_iter().collect()
}

/// Read and merge all `*.conf` files in `dir` in lexicographic order.
/// Missing or unreadable directories return an empty map.
pub fn load_dir(dir: &Path, base_env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return BTreeMap::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("conf") && path.is_file())
        .collect();
    files.sort();

    let mut merged = base_env.clone();
    let mut overrides = BTreeMap::new();
    for path in files {
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        for (key, value) in parse_contents(&contents, &merged) {
            merged.insert(key.clone(), value.clone());
            overrides.insert(key, value);
        }
    }
    overrides
}

/// Parse one `environment.d` file into `(key, value)` pairs.
pub fn parse_contents(
    contents: &str,
    base_env: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut lookup = base_env.clone();
    let mut out = Vec::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if !is_valid_env_name(key) {
            continue;
        }
        let value = parse_value(raw_val.trim(), &lookup);
        lookup.insert(key.to_string(), value.clone());
        out.push((key.to_string(), value));
    }
    out
}

fn is_valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn parse_value(raw: &str, lookup: &BTreeMap<String, String>) -> String {
    if let Some(inner) = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .filter(|_| raw.len() >= 2)
    {
        return inner.to_string();
    }
    if let Some(inner) = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|_| raw.len() >= 2)
    {
        return expand_double_quoted(inner, lookup);
    }
    expand_vars(raw, lookup)
}

fn expand_double_quoted(input: &str, lookup: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(escaped) => out.push(escaped),
                None => out.push('\\'),
            },
            '$' => expand_dollar(&mut chars, lookup, &mut out),
            other => out.push(other),
        }
    }
    out
}

fn expand_vars(input: &str, lookup: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '$' {
            expand_dollar(&mut chars, lookup, &mut out);
        } else {
            out.push(ch);
        }
    }
    out
}

fn expand_dollar(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    lookup: &BTreeMap<String, String>,
    out: &mut String,
) {
    if chars.peek() == Some(&'{') {
        chars.next();
        let mut name = String::new();
        let mut closed = false;
        for ch in chars.by_ref() {
            if ch == '}' {
                closed = true;
                break;
            }
            name.push(ch);
        }
        if closed && is_valid_env_name(&name) {
            if let Some(val) = lookup.get(&name) {
                out.push_str(val);
            }
        } else {
            out.push_str("${");
            out.push_str(&name);
            if closed {
                out.push('}');
            }
        }
        return;
    }

    let mut name = String::new();
    while let Some(&ch) = chars.peek() {
        let ok = if name.is_empty() {
            ch.is_ascii_alphabetic() || ch == '_'
        } else {
            ch.is_ascii_alphanumeric() || ch == '_'
        };
        if !ok {
            break;
        }
        name.push(ch);
        chars.next();
    }
    if name.is_empty() {
        out.push('$');
    } else if let Some(val) = lookup.get(&name) {
        out.push_str(val);
    }
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "unit test cleanup in zero-dependency crate without irori-core"
)]
mod tests {
    use super::*;

    #[test]
    fn parses_quotes_comments_and_variable_expansion() {
        let base = BTreeMap::from([("HOME".into(), "/home/player".into())]);
        let input = r#"
            # comment line
            ; another comment
            IRORI_SESSION_COMPOSITOR=sway
            VULKAN_ADAPTER='1002:744c'
            export IRORI_GAMESCOPE_ARGS="-W 1920 -H 1080 -f"
            CUSTOM_PATH="${HOME}/bin:$IRORI_SESSION_COMPOSITOR"
            LITERAL='$HOME/literal'
            BAD-NAME=ignored
            NO_EQUALS_HERE
        "#;
        let parsed: BTreeMap<String, String> = parse_contents(input, &base).into_iter().collect();
        assert_eq!(
            parsed.get("IRORI_SESSION_COMPOSITOR").map(String::as_str),
            Some("sway")
        );
        assert_eq!(
            parsed.get("VULKAN_ADAPTER").map(String::as_str),
            Some("1002:744c")
        );
        assert_eq!(
            parsed.get("IRORI_GAMESCOPE_ARGS").map(String::as_str),
            Some("-W 1920 -H 1080 -f")
        );
        assert_eq!(
            parsed.get("CUSTOM_PATH").map(String::as_str),
            Some("/home/player/bin:sway")
        );
        assert_eq!(
            parsed.get("LITERAL").map(String::as_str),
            Some("$HOME/literal")
        );
        assert!(!parsed.contains_key("BAD-NAME"));
    }

    #[test]
    fn loads_conf_files_in_lexicographic_order() {
        let dir =
            std::env::temp_dir().join(format!("irori-session-env-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("10-first.conf"), "FOO=one\nBAR=keep\n").unwrap();
        fs::write(dir.join("20-second.conf"), "FOO=two\n").unwrap();
        fs::write(dir.join("99-ignored.txt"), "FOO=wrong\n").unwrap();

        let loaded = load_dir(&dir, &BTreeMap::new());
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(loaded.get("FOO").map(String::as_str), Some("two"));
        assert_eq!(loaded.get("BAR").map(String::as_str), Some("keep"));
    }

    #[test]
    fn loads_single_session_conf_file_and_ignores_missing() {
        let dir =
            std::env::temp_dir().join(format!("irori-session-file-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let conf = dir.join("session.conf");
        assert!(load_file(&conf, &BTreeMap::new()).is_empty());

        fs::write(&conf, "# Managed by Irori\nIRORI_SESSION_OUTPUT=DP-1\n").unwrap();
        let loaded = load_file(&conf, &BTreeMap::new());
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(
            loaded.get("IRORI_SESSION_OUTPUT").map(String::as_str),
            Some("DP-1")
        );
    }
}
