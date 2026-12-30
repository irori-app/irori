//! Minimal parser for Valve's text KeyValues format (`libraryfolders.vdf`,
//! `config.vdf`) and Steam library discovery on top of it, plus
//! `compatibilitytool.vdf` rewriting for `-latest` Proton builds.

use std::path::{Path, PathBuf};

/// A parsed KeyValues node. Objects keep their key order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vdf {
    Str(String),
    Obj(Vec<(String, Vdf)>),
}

impl Vdf {
    /// First child with `key` (case-insensitive, as Steam treats keys).
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Obj(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Vdf::Str(s) => Some(s),
            Vdf::Obj(_) => None,
        }
    }

    /// Children of an object, in file order.
    pub fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Obj(items) => items,
            Vdf::Str(_) => &[],
        }
    }
}

use std::borrow::Cow;
use std::str::CharIndices;

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Str(Cow<'a, str>),
    Open,
    Close,
}

fn is_windows_drive_prefix(s: &str) -> bool {
    match s.as_bytes() {
        [drive, b':'] => drive.is_ascii_alphabetic(),
        [drive, b':', b'\\', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

/// Streaming KeyValues lexer that borrows unescaped quoted and bare tokens
/// directly from `input` without allocating an intermediate `Vec<Token>`.
struct Lexer<'a> {
    input: &'a str,
    chars: std::iter::Peekable<CharIndices<'a>>,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        Self {
            input,
            chars: input.char_indices().peekable(),
        }
    }

    fn slice(&self, start: usize, end: usize) -> &'a str {
        self.input.get(start..end).unwrap_or("")
    }

    fn next_token(&mut self) -> Option<Token<'a>> {
        while let Some(&(pos, c)) = self.chars.peek() {
            match c {
                c if c.is_whitespace() => {
                    self.chars.next();
                }
                '/' => {
                    self.chars.next();
                    if self.chars.peek().is_some_and(|&(_, n)| n == '/') {
                        for (_, ch) in self.chars.by_ref() {
                            if ch == '\n' {
                                break;
                            }
                        }
                    }
                }
                '{' => {
                    self.chars.next();
                    return Some(Token::Open);
                }
                '}' => {
                    self.chars.next();
                    return Some(Token::Close);
                }
                '"' => {
                    self.chars.next();
                    return Some(Token::Str(self.read_quoted(pos + 1)));
                }
                '[' => {
                    // Conditional suffixes like `[$WIN32]` are ignored.
                    for (_, ch) in self.chars.by_ref() {
                        if ch == ']' {
                            break;
                        }
                    }
                }
                _ => {
                    let start = pos;
                    let mut end = pos;
                    while let Some(&(idx, ch)) = self.chars.peek() {
                        if ch.is_whitespace() || ch == '{' || ch == '}' || ch == '"' {
                            break;
                        }
                        end = idx + ch.len_utf8();
                        self.chars.next();
                    }
                    return Some(Token::Str(Cow::Borrowed(self.slice(start, end))));
                }
            }
        }
        None
    }

    fn read_quoted(&mut self, start: usize) -> Cow<'a, str> {
        let mut owned: Option<String> = None;
        while let Some((idx, c)) = self.chars.next() {
            match c {
                '"' => {
                    return match owned {
                        Some(s) => Cow::Owned(s),
                        None => Cow::Borrowed(self.slice(start, idx)),
                    };
                }
                '\\' => {
                    let s = owned.get_or_insert_with(|| {
                        let prefix = self.slice(start, idx);
                        let mut buf = String::with_capacity(prefix.len() + 16);
                        buf.push_str(prefix);
                        buf
                    });
                    match self.chars.peek().map(|&(_, ch)| ch) {
                        Some('\\') => {
                            self.chars.next();
                            s.push('\\');
                        }
                        Some('"') => {
                            self.chars.next();
                            let after_quote = self.chars.peek().map(|&(_, ch)| ch);
                            if is_windows_drive_prefix(s)
                                && after_quote
                                    .is_none_or(|n| n.is_whitespace() || matches!(n, '{' | '}'))
                            {
                                s.push('\\');
                                return Cow::Owned(owned.unwrap_or_default());
                            }
                            s.push('"');
                        }
                        Some('n') => {
                            self.chars.next();
                            if is_windows_drive_prefix(s) {
                                s.push('\\');
                                s.push('n');
                            } else {
                                s.push('\n');
                            }
                        }
                        Some('t') => {
                            self.chars.next();
                            if is_windows_drive_prefix(s) {
                                s.push('\\');
                                s.push('t');
                            } else {
                                s.push('\t');
                            }
                        }
                        Some(other) => {
                            self.chars.next();
                            s.push('\\');
                            s.push(other);
                        }
                        None => {
                            s.push('\\');
                            return Cow::Owned(owned.unwrap_or_default());
                        }
                    }
                }
                other => {
                    if let Some(s) = owned.as_mut() {
                        s.push(other);
                    }
                }
            }
        }
        match owned {
            Some(s) => Cow::Owned(s),
            None => Cow::Borrowed(self.slice(start, self.input.len())),
        }
    }
}

/// Parse a text VDF document into its root object. Malformed trailing input
/// is ignored rather than rejected, as Steam itself tolerates it.
pub fn parse(input: &str) -> Vdf {
    let mut lexer = Lexer::new(input);
    Vdf::Obj(parse_object(&mut lexer))
}

fn parse_object(lexer: &mut Lexer<'_>) -> Vec<(String, Vdf)> {
    let mut items = Vec::new();
    while let Some(tok) = lexer.next_token() {
        match tok {
            Token::Close => break,
            Token::Open => {}
            Token::Str(key) => match lexer.next_token() {
                Some(Token::Str(value)) => {
                    items.push((key.into_owned(), Vdf::Str(value.into_owned())));
                }
                Some(Token::Open) => {
                    let child = parse_object(lexer);
                    items.push((key.into_owned(), Vdf::Obj(child)));
                }
                _ => break,
            },
        }
    }
    items
}

fn normalize_library_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if matches!(
        trimmed.as_bytes(),
        [drive, b':'] if drive.is_ascii_alphabetic()
    ) {
        return Some(PathBuf::from(format!("{trimmed}\\")));
    }
    Some(PathBuf::from(trimmed))
}

fn is_base_install_folder_key(key: &str) -> bool {
    const PREFIX: &str = "BaseInstallFolder_";
    let Some(prefix) = key.get(..PREFIX.len()) else {
        return false;
    };
    let Some(suffix) = key.get(PREFIX.len()..) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(PREFIX)
        && !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
}

/// Library folder paths listed in a `libraryfolders.vdf` document, in file
/// order. Supports both the current format (`"0" { "path" "…" }`) and the old
/// one (`"1" "/path"`).
pub fn library_folders(doc: &Vdf) -> Vec<PathBuf> {
    let Some(root) = doc
        .get("libraryfolders")
        .or_else(|| doc.get("LibraryFolders"))
    else {
        return Vec::new();
    };
    root.entries()
        .iter()
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|(_, v)| match v {
            Vdf::Str(path) => normalize_library_path(path),
            Vdf::Obj(_) => v
                .get("path")
                .and_then(Vdf::as_str)
                .and_then(normalize_library_path),
        })
        .collect()
}

/// Legacy library folder paths recorded as `BaseInstallFolder_*` entries in
/// Steam's `config/config.vdf` (`InstallConfigStore/Software/Valve/Steam`).
pub fn config_library_folders(doc: &Vdf) -> Vec<PathBuf> {
    let steam = ["InstallConfigStore", "Software", "Valve", "Steam"]
        .iter()
        .try_fold(doc, |node, key| node.get(key));
    let Some(steam) = steam else {
        return Vec::new();
    };
    steam
        .entries()
        .iter()
        .filter(|(k, _)| is_base_install_folder_key(k))
        .filter_map(|(_, v)| v.as_str().and_then(normalize_library_path))
        .collect()
}

/// Library folder paths configured inside a Steam installation directory,
/// reading `config/libraryfolders.vdf`, `steamapps/libraryfolders.vdf`, and
/// legacy `BaseInstallFolder_*` entries in `config/config.vdf`.
pub fn configured_library_folders(steam_path: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for (dir, file) in [
        ("config", "libraryfolders.vdf"),
        ("steamapps", "libraryfolders.vdf"),
    ] {
        let path = steam_path.join(dir).join(file);
        match std::fs::read_to_string(&path) {
            Ok(text) => folders.extend(library_folders(&parse(&text))),
            Err(_) => tracing::debug!("no Steam library list at {}", path.display()),
        }
    }
    let config_vdf = steam_path.join("config").join("config.vdf");
    if let Ok(text) = std::fs::read_to_string(&config_vdf) {
        folders.extend(config_library_folders(&parse(&text)));
    }
    folders
}

#[cfg(any(windows, test))]
fn windows_dedup_key(raw: &str) -> String {
    let normalized = raw.replace('/', "\\");
    let without_verbatim = normalized.strip_prefix(r"\\?\").unwrap_or(&normalized);
    let trimmed = if matches!(
        without_verbatim.as_bytes(),
        [drive, b':', b'\\'] if drive.is_ascii_alphabetic()
    ) {
        without_verbatim
    } else {
        without_verbatim.trim_end_matches('\\')
    };
    trimmed.to_ascii_lowercase()
}

/// Deduplication key for a Steam library path. Canonicalizes symlinks and, on
/// Windows, folds ASCII case and path separators so `D:\SteamLibrary`,
/// `d:/steamlibrary/`, and `\\?\D:\SteamLibrary` collapse to one entry.
pub fn library_dedup_key(path: &Path) -> std::ffi::OsString {
    let canon = crate::locations::canonical(path);
    #[cfg(windows)]
    {
        std::ffi::OsString::from(windows_dedup_key(&canon.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        canon.into_os_string()
    }
}

/// Steam library roots: `/usr/share/steam` (system Steam packages), the Steam
/// installation itself, and every folder from its `config/libraryfolders.vdf`,
/// `steamapps/libraryfolders.vdf`, and `config/config.vdf`. Only existing
/// directories are returned, de-duplicated by canonical path.
pub fn steam_libraries(steam_path: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![PathBuf::from("/usr/share/steam"), steam_path.to_path_buf()];
    candidates.extend(configured_library_folders(steam_path));
    let mut seen = std::collections::HashSet::new();
    candidates
        .into_iter()
        .filter(|p| p.is_dir())
        .filter(|p| seen.insert(library_dedup_key(p)))
        .collect()
}

fn escape_vdf(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn write_vdf_node(out: &mut String, key: &str, value: &Vdf, indent: usize) {
    use std::fmt::Write as _;
    let pad = "\t".repeat(indent);
    match value {
        Vdf::Str(s) => {
            let _ = writeln!(out, "{pad}\"{}\"\t\t\"{}\"", escape_vdf(key), escape_vdf(s));
        }
        Vdf::Obj(children) => {
            let _ = writeln!(out, "{pad}\"{}\"", escape_vdf(key));
            let _ = writeln!(out, "{pad}{{");
            for (child_key, child_val) in children {
                write_vdf_node(out, child_key, child_val, indent + 1);
            }
            let _ = writeln!(out, "{pad}}}");
        }
    }
}

/// Rewrite a single-tool `compatibilitytool.vdf` document so both its internal
/// `compat_tools` key and `display_name` match `stable_name`. Returns `None`
/// when `stable_name` is invalid or the manifest shape is unexpected, leaving
/// multi-tool or malformed manifests untouched.
pub fn rewrite_compat_tool_vdf_text(text: &str, stable_name: &str) -> Option<String> {
    if stable_name.is_empty()
        || stable_name.trim() != stable_name
        || stable_name.chars().any(char::is_control)
    {
        return None;
    }

    let doc = parse(text);
    let mut compat_roots = doc
        .entries()
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("compatibilitytools"));
    let (_, root_val) = compat_roots.next()?;
    if compat_roots.next().is_some() {
        return None;
    }
    let Vdf::Obj(inner) = root_val else {
        return None;
    };

    let mut tools_blocks = inner
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("compat_tools"));
    let (_, tools_val) = tools_blocks.next()?;
    if tools_blocks.next().is_some() {
        return None;
    }
    let Vdf::Obj(tool_entries) = tools_val else {
        return None;
    };

    let [(name, value)] = tool_entries.as_slice() else {
        return None;
    };
    if name.trim().is_empty() {
        return None;
    }
    let Vdf::Obj(fields) = value else {
        return None;
    };

    let mut updated_fields = Vec::with_capacity(fields.len() + 1);
    let mut saw_display_name = false;
    for (k, v) in fields {
        if k.eq_ignore_ascii_case("display_name") {
            if !saw_display_name {
                updated_fields.push((k.clone(), Vdf::Str(stable_name.to_string())));
                saw_display_name = true;
            }
        } else {
            updated_fields.push((k.clone(), v.clone()));
        }
    }
    if !saw_display_name {
        updated_fields.push((
            "display_name".to_string(),
            Vdf::Str(stable_name.to_string()),
        ));
    }

    let mut out = String::new();
    for (k, v) in doc.entries() {
        if k.eq_ignore_ascii_case("compatibilitytools")
            && let Vdf::Obj(inner_entries) = v
        {
            let new_inner: Vec<(String, Vdf)> = inner_entries
                .iter()
                .map(|(ik, iv)| {
                    if ik.eq_ignore_ascii_case("compat_tools") {
                        (
                            ik.clone(),
                            Vdf::Obj(vec![(
                                stable_name.to_string(),
                                Vdf::Obj(updated_fields.clone()),
                            )]),
                        )
                    } else {
                        (ik.clone(), iv.clone())
                    }
                })
                .collect();
            write_vdf_node(&mut out, k, &Vdf::Obj(new_inner), 0);
        } else {
            write_vdf_node(&mut out, k, v, 0);
        }
    }
    Some(out)
}

/// Atomically rewrite `compatibilitytool.vdf` inside `dir` so a `-latest`
/// Proton build keeps `stable_name` across updates and rollbacks.
///
/// Missing files are ignored; unexpected manifests or I/O errors log a warning
/// without failing the install. Intended to run on a blocking thread.
pub fn rewrite_compat_tool_file(dir: &Path, stable_name: &str) {
    let path = dir.join("compatibilitytool.vdf");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            tracing::warn!("could not read {}: {e}", path.display());
            return;
        }
    };
    let Some(rewritten) = rewrite_compat_tool_vdf_text(&text, stable_name) else {
        tracing::warn!(
            "leaving {} unchanged: unexpected compatibilitytool.vdf structure",
            path.display()
        );
        return;
    };
    if let Err(e) = irori_core_io::json_store::write_bytes(&path, rewritten.as_bytes()) {
        tracing::warn!("could not write {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests;
