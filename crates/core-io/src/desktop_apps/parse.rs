//! Freedesktop `.desktop` file parser, two-pass `Exec=` unescaper/tokenizer,
//! field-code expander, and exclusion filters.

use std::path::{Path, PathBuf};

/// Parsed fields of a `[Desktop Entry]` group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawDesktopEntry {
    pub entry_type: Option<String>,
    pub name: Option<String>,
    pub comment: Option<String>,
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub path: Option<String>,
    pub icon: Option<String>,
    pub terminal: bool,
    pub hidden: bool,
    pub no_display: bool,
    pub categories: Vec<String>,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    pub x_flatpak: Option<String>,
    pub x_irori_game: Option<String>,
}

/// Validate a freedesktop Desktop File ID (no path separators or NUL bytes).
pub fn is_valid_desktop_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 255 && !id.contains(['/', '\\', '\0']) && !id.starts_with('.')
}

/// Unescape a Desktop Entry `string`/`localestring` value per the freedesktop
/// spec (`\s`, `\n`, `\t`, `\r`, `\\`).
pub(crate) fn unescape_desktop_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Priority score for matching a localized key suffix `[...]` against `locale`.
/// Higher score wins: exact `lang_COUNTRY` (3) > `lang` (2) > unlocalized (1).
fn locale_rank(suffix: Option<&str>, locale: Option<&str>) -> u8 {
    let Some(suffix) = suffix else {
        return 1;
    };
    let Some(locale) = locale else {
        return 0;
    };
    let no_mod = locale.split_once('@').map_or(locale, |(l, _)| l);
    let base = no_mod.split_once('.').map_or(no_mod, |(l, _)| l);
    if suffix == base {
        return 3;
    }
    if let Some((lang, _)) = base.split_once('_')
        && suffix == lang
    {
        return 2;
    }
    0
}

fn split_localized_key(key: &str) -> (&str, Option<&str>) {
    if let Some((base, rest)) = key.split_once('[')
        && let Some(loc) = rest.strip_suffix(']')
    {
        return (base, Some(loc));
    }
    (key, None)
}

fn split_semicolon_list(val: &str) -> Vec<String> {
    val.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(unescape_desktop_string)
        .collect()
}

fn parse_bool(val: &str) -> bool {
    val.trim().eq_ignore_ascii_case("true")
}

/// Parse only the `[Desktop Entry]` section of `contents`.
pub(crate) fn parse_desktop_entry(contents: &str, locale: Option<&str>) -> Option<RawDesktopEntry> {
    let mut in_entry = false;
    let mut seen_entry = false;
    let mut out = RawDesktopEntry::default();
    let mut name_rank = 0u8;
    let mut comment_rank = 0u8;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if line == "[Desktop Entry]" {
                in_entry = true;
                seen_entry = true;
            } else if seen_entry {
                break;
            } else {
                in_entry = false;
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        let (base_key, loc) = split_localized_key(key);
        match base_key {
            "Type" if loc.is_none() => out.entry_type = Some(val.to_string()),
            "Name" => {
                let rank = locale_rank(loc, locale);
                if rank > name_rank && !val.is_empty() {
                    name_rank = rank;
                    out.name = Some(unescape_desktop_string(val));
                }
            }
            "Comment" => {
                let rank = locale_rank(loc, locale);
                if rank > comment_rank && !val.is_empty() {
                    comment_rank = rank;
                    out.comment = Some(unescape_desktop_string(val));
                }
            }
            "Exec" if loc.is_none() && !val.is_empty() => out.exec = Some(val.to_string()),
            "TryExec" if loc.is_none() && !val.is_empty() => {
                out.try_exec = Some(unescape_desktop_string(val));
            }
            "Path" if loc.is_none() && !val.is_empty() => {
                out.path = Some(unescape_desktop_string(val));
            }
            "Icon" if loc.is_none() && !val.is_empty() => {
                out.icon = Some(unescape_desktop_string(val));
            }
            "Terminal" if loc.is_none() => out.terminal = parse_bool(val),
            "Hidden" if loc.is_none() => out.hidden = parse_bool(val),
            "NoDisplay" if loc.is_none() => out.no_display = parse_bool(val),
            "Categories" if loc.is_none() => out.categories = split_semicolon_list(val),
            "OnlyShowIn" if loc.is_none() => out.only_show_in = split_semicolon_list(val),
            "NotShowIn" if loc.is_none() => out.not_show_in = split_semicolon_list(val),
            "X-Flatpak" if loc.is_none() && !val.is_empty() => {
                out.x_flatpak = Some(val.to_string());
            }
            "X-Irori-Game" if loc.is_none() && !val.is_empty() => {
                out.x_irori_game = Some(val.to_string());
            }
            _ => {}
        }
    }
    seen_entry.then_some(out)
}

/// Tokenize an already desktop-unescaped `Exec=` string into `(token, quoted)`
/// pairs per the freedesktop Desktop Entry specification.
fn tokenize_exec(unescaped: &str) -> Option<Vec<(String, bool)>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut was_quoted = false;
    let mut in_double = false;
    let mut chars = unescaped.chars();

    while let Some(c) = chars.next() {
        if in_double {
            match c {
                '"' => in_double = false,
                '\\' => match chars.next() {
                    Some(esc @ ('"' | '`' | '$' | '\\')) => current.push(esc),
                    Some(other) => {
                        current.push('\\');
                        current.push(other);
                    }
                    None => return None,
                },
                _ => current.push(c),
            }
        } else {
            match c {
                ' ' | '\t' => {
                    if in_token {
                        tokens.push((std::mem::take(&mut current), was_quoted));
                        in_token = false;
                        was_quoted = false;
                    }
                }
                '"' => {
                    in_double = true;
                    in_token = true;
                    was_quoted = true;
                }
                '\\' => {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        current.push(next);
                    } else {
                        current.push('\\');
                    }
                }
                _ => {
                    in_token = true;
                    current.push(c);
                }
            }
        }
    }
    if in_double {
        return None;
    }
    if in_token {
        tokens.push((current, was_quoted));
    }
    Some(tokens)
}

/// Expand freedesktop `Exec=` field codes on a single argument token.
fn expand_arg_field_codes(
    token: &str,
    was_quoted: bool,
    name: &str,
    icon: Option<&str>,
    desktop_file: Option<&Path>,
    out: &mut Vec<String>,
) {
    if token == "%i" {
        if let Some(icon) = icon.map(str::trim).filter(|s| !s.is_empty()) {
            out.push("--icon".into());
            out.push(icon.to_string());
        }
        return;
    }
    let mut expanded = String::with_capacity(token.len());
    let mut had_stripped = false;
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            expanded.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => expanded.push('%'),
            Some('c') => expanded.push_str(name),
            Some('k') => {
                if let Some(file) = desktop_file {
                    expanded.push_str(&file.to_string_lossy());
                }
            }
            Some('f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' | 'i') => {
                had_stripped = true;
            }
            Some(other) => {
                expanded.push('%');
                expanded.push(other);
            }
            None => expanded.push('%'),
        }
    }
    if expanded.is_empty() && (had_stripped || !was_quoted) {
        return;
    }
    out.push(expanded);
}

/// Full two-pass freedesktop `Exec=` parser:
/// 1. Desktop Entry string unescaping (`\\`, `\s`, `\t`, `\n`, `\r`).
/// 2. `Exec` quoting/escaping tokenizer (zero shell).
/// 3. Field-code expansion (`%f/%F/%u/%U/%d/%D/%n/%N/%v/%m` stripped;
///    `%i` -> `--icon <icon>`; `%c` -> `<name>`; `%k` -> `<file>`; `%%` -> `%`).
pub(crate) fn parse_exec(
    raw_exec: &str,
    name: &str,
    icon: Option<&str>,
    desktop_file: Option<&Path>,
) -> Option<(String, Vec<String>)> {
    let pass1 = unescape_desktop_string(raw_exec);
    let tokens = tokenize_exec(&pass1)?;
    let mut iter = tokens.into_iter();
    let (raw_program, _) = iter.next()?;
    let program = raw_program.replace("%%", "%");
    if program.is_empty() {
        return None;
    }
    let mut args = Vec::new();
    for (tok, quoted) in iter {
        expand_arg_field_codes(&tok, quoted, name, icon, desktop_file, &mut args);
    }
    Some((program, args))
}

fn program_basename(program: &str) -> &str {
    Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(program)
}

/// When `Exec=` wraps the command with `env [FLAGS] [VAR=VAL ...] <prog> <args>`,
/// return `(<prog>, <args>)` for existence checks and launcher filtering.
pub fn effective_program<'a>(program: &'a str, args: &'a [String]) -> (&'a str, &'a [String]) {
    if program_basename(program) != "env" {
        return (program, args);
    }
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        if arg == "--" {
            i += 1;
            break;
        }
        if matches!(arg.as_str(), "-u" | "-C" | "-S" | "--unset" | "--chdir") {
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        if arg.contains('=') && !arg.starts_with('=') {
            i += 1;
            continue;
        }
        break;
    }
    match args.get(i) {
        Some(real_prog) => (real_prog.as_str(), args.get(i + 1..).unwrap_or(&[])),
        None => (program, args),
    }
}

/// Whether `OnlyShowIn`/`NotShowIn` permits showing this entry under
/// `current_desktops`.
pub(crate) fn matches_desktop_env(
    only_show_in: &[String],
    not_show_in: &[String],
    current_desktops: &[String],
) -> bool {
    if !only_show_in.is_empty() {
        return current_desktops
            .iter()
            .any(|cur| only_show_in.iter().any(|o| o.eq_ignore_ascii_case(cur)));
    }
    if !not_show_in.is_empty() {
        return !current_desktops
            .iter()
            .any(|cur| not_show_in.iter().any(|n| n.eq_ignore_ascii_case(cur)));
    }
    true
}

/// Whether this entry belongs to a Flatpak app (already handled by the Flatpak tab).
pub(crate) fn is_flatpak_entry(
    file_path: &Path,
    flatpak_export_dirs: &[PathBuf],
    entry: &RawDesktopEntry,
    program: &str,
    args: &[String],
) -> bool {
    if entry.x_flatpak.is_some() {
        return true;
    }
    if flatpak_export_dirs
        .iter()
        .any(|dir| file_path.starts_with(dir))
    {
        return true;
    }
    let path_str = file_path.to_string_lossy();
    if path_str.contains("/flatpak/exports/share/") {
        return true;
    }
    let (eff_prog, eff_args) = effective_program(program, args);
    program_basename(eff_prog) == "flatpak" && eff_args.first().map(String::as_str) == Some("run")
}

/// Whether this entry belongs to Irori itself or an Irori-generated game shortcut.
pub(crate) fn is_irori_entry(
    desktop_id: &str,
    entry: &RawDesktopEntry,
    program: &str,
    args: &[String],
) -> bool {
    if entry.x_irori_game.is_some() {
        return true;
    }
    let lower_id = desktop_id.to_ascii_lowercase();
    if lower_id == "app.irori.irori.desktop" || lower_id.starts_with("irori") {
        return true;
    }
    let (eff_prog, _) = effective_program(program, args);
    matches!(
        program_basename(eff_prog).to_ascii_lowercase().as_str(),
        "irori" | "irori-sign-in" | "irori-session"
    )
}

const EXTERNAL_SCHEMES: &[&str] = &[
    "steam://",
    "lutris:",
    "heroic://",
    "com.epicgames.launcher://",
    "bottles://",
    "itch://",
    "legendary://",
    "rare://",
    "playnite://",
];

/// Whether this entry is a shortcut generated by another game launcher (Steam,
/// Lutris, Heroic, Epic, Bottles, itch, Legendary, Rare, Playnite).
pub(crate) fn is_external_launcher_shortcut(program: &str, args: &[String]) -> bool {
    let (eff_prog, eff_args) = effective_program(program, args);
    let base = program_basename(eff_prog).to_ascii_lowercase();
    if eff_args.iter().any(|arg| {
        let lower = arg.to_ascii_lowercase();
        EXTERNAL_SCHEMES.iter().any(|scheme| lower.contains(scheme))
    }) {
        return true;
    }
    if matches!(base.as_str(), "steam" | "steam-runtime" | "steam-native")
        && eff_args
            .iter()
            .any(|arg| arg.eq_ignore_ascii_case("-applaunch"))
    {
        return true;
    }
    if base == "bottles-cli" && eff_args.first().is_some_and(|a| a == "run") {
        return true;
    }
    false
}
