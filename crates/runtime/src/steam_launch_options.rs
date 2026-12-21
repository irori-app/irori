//! Pure POSIX-shell parsing and editing for Steam's `LaunchOptions` string
//! (`VAR=value wrapper %command% args`).

/// Steam's placeholder for the game's command inside `LaunchOptions`.
const COMMAND: &str = "%command%";

/// Wine's variable for DLLs to load from the game folder.
const DLL_OVERRIDES: &str = "WINEDLLOVERRIDES";

/// One shell word of a launch line, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word<'a> {
    raw: &'a str,
    start: usize,
    end: usize,
}

/// The line's words, split the way a POSIX shell does (Steam hands the line
/// to `sh` on Linux and macOS): blanks separate words, quotes and `\` keep
/// them together.
fn words(line: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut quote: Option<char> = None;
        let mut end = start;
        while let Some(&(i, c)) = chars.peek() {
            match (quote, c) {
                (None, c) if c.is_whitespace() => break,
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (q, '\\') if q != Some('\'') => {
                    chars.next();
                    end = i + 1;
                    if let Some(&(j, escaped)) = chars.peek() {
                        end = j + escaped.len_utf8();
                    }
                }
                _ => {}
            }
            if let Some((i, c)) = chars.next() {
                end = i + c.len_utf8();
            }
        }
        out.push(Word {
            raw: line.get(start..end).unwrap_or_default(),
            start,
            end,
        });
    }
    out
}

/// The variable a word assigns (`NAME=...`), when it is an assignment.
fn assigned(word: &str) -> Option<&str> {
    let (name, _) = word.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then_some(name)
}

/// A value as one shell word: bare when it is plain, else single-quoted.
fn shell_quote(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.,/:=+@%".contains(c));
    if plain {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

/// The value a launch line gives `name` before the game's command, without
/// its quotes; `None` when it sets none.
pub fn variable(line: &str, name: &str) -> Option<String> {
    let words = words(line);
    if !words.iter().any(|w| w.raw == COMMAND) {
        return None;
    }
    words
        .iter()
        .take_while(|w| assigned(w.raw).is_some())
        .find(|w| assigned(w.raw) == Some(name))
        .and_then(|w| w.raw.split_once('=').map(|(_, v)| unquote(v)))
}

/// A shell word without its quoting.
fn unquote(word: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (q, '\\') if q != Some('\'') => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// `line` with the variable `name` set to `value` before the game's command,
/// or taken out for `None`. Everything else stays as written: other
/// variables, wrappers and the game's arguments. A line of bare arguments
/// gains `%command%` when a variable is added, and loses it when the last
/// variable goes and nothing but arguments is left.
pub fn with_variable(line: &str, name: &str, value: Option<&str>) -> String {
    let line = line.trim();
    let words = words(line);
    let has_command = words.iter().any(|w| w.raw == COMMAND);
    let assignment = value.map(|v| format!("{name}={}", shell_quote(v)));
    if !has_command {
        return match assignment {
            None => line.to_string(),
            Some(a) if line.is_empty() => format!("{a} {COMMAND}"),
            Some(a) => format!("{a} {COMMAND} {line}"),
        };
    }
    let existing = words
        .iter()
        .take_while(|w| assigned(w.raw).is_some())
        .find(|w| assigned(w.raw) == Some(name));
    let edited = match (existing, assignment) {
        (Some(w), Some(a)) => format!(
            "{}{a}{}",
            line.get(..w.start).unwrap_or_default(),
            line.get(w.end..).unwrap_or_default()
        ),
        (Some(w), None) => {
            let rest = line.get(w.end..).unwrap_or_default().trim_start();
            format!("{}{rest}", line.get(..w.start).unwrap_or_default())
        }
        (None, Some(a)) => format!("{a} {line}"),
        (None, None) => line.to_string(),
    };
    let edited = edited.trim().to_string();
    // `%command% -arg` alone means the same as `-arg`.
    match edited.strip_prefix(COMMAND) {
        Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => {
            rest.trim().to_string()
        }
        _ => edited,
    }
}

/// `line` with `WINEDLLOVERRIDES` loading each of `native` from the game
/// folder (`<dll>=n,b`) and saying nothing more about `unset`, the user's
/// other overrides kept. The variable goes when nothing is left in it.
pub fn with_dll_overrides(line: &str, native: &[&str], unset: &[&str]) -> String {
    let current = variable(line, DLL_OVERRIDES).unwrap_or_default();
    let mut value = without_dll_overrides(&current, unset);
    if !native.is_empty() {
        let add: Vec<(&str, &str)> = native.iter().map(|d| (*d, "n,b")).collect();
        value = crate::env::add_dll_overrides(Some(&value), &add);
    }
    if value == current && variable(line, DLL_OVERRIDES).is_some() != value.is_empty() {
        return line.trim().to_string();
    }
    with_variable(
        line,
        DLL_OVERRIDES,
        (!value.is_empty()).then_some(value.as_str()),
    )
}

/// A `WINEDLLOVERRIDES` value without the entries naming `dlls`.
pub fn without_dll_overrides(value: &str, dlls: &[&str]) -> String {
    let norm = |name: &str| {
        let name = name.trim().to_ascii_lowercase();
        name.strip_suffix(".dll").map(str::to_owned).unwrap_or(name)
    };
    let gone: Vec<String> = dlls.iter().map(|d| norm(d)).collect();
    value
        .split(';')
        .filter_map(|entry| {
            let entry = entry.trim();
            let (names, mode) = match entry.split_once('=') {
                Some((n, m)) => (n, Some(m)),
                None => (entry, None),
            };
            let kept: Vec<&str> = names
                .split(',')
                .map(str::trim)
                .filter(|d| !d.is_empty() && !gone.contains(&norm(d)))
                .collect();
            (!kept.is_empty()).then(|| match mode {
                Some(mode) => format!("{}={mode}", kept.join(",")),
                None => kept.join(","),
            })
        })
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_like_a_shell() {
        fn raw(l: &str) -> Vec<&str> {
            words(l).into_iter().map(|w| w.raw).collect()
        }
        assert_eq!(
            raw(r#"A="x y" B='p q' gamemoderun %command% -n "a b" c\ d"#),
            [
                r#"A="x y""#,
                "B='p q'",
                "gamemoderun",
                COMMAND,
                "-n",
                r#""a b""#,
                r"c\ d"
            ]
        );
        assert_eq!(unquote(r#""x y""#), "x y");
        assert_eq!(unquote(r"c\ d"), "c d");
        assert_eq!(
            assigned("WINEDLLOVERRIDES=dxgi=n,b"),
            Some("WINEDLLOVERRIDES")
        );
        assert_eq!(assigned("-x=1"), None);
        assert_eq!(assigned("%command%"), None);
    }
}
