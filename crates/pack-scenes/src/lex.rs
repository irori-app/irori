//! Shared JSONC and TypeScript source scanning. Call only outside literals.
use anyhow::{Result, bail};
use std::{iter::Peekable, str::Chars};

/// The caller already consumed a slash. Preserve line numbers for diagnostics.
pub(super) fn comment(
    chars: &mut Peekable<Chars<'_>>,
    language: &str,
    mut newline: impl FnMut(),
) -> Result<bool> {
    if chars.next_if_eq(&'/').is_some() {
        if chars.any(|c| c == '\n') {
            newline();
        }
    } else if chars.next_if_eq(&'*').is_some() {
        loop {
            match chars.next() {
                Some('*') if chars.next_if_eq(&'/').is_some() => break,
                Some('\n') => newline(),
                Some(_) => {}
                None => bail!("unterminated block comment in {language}"),
            }
        }
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Copy a quoted literal verbatim after its opening delimiter, including escapes.
/// JSONC delegates unterminated literals to serde_json, TypeScript rejects them here.
pub(super) fn literal(chars: &mut Peekable<Chars<'_>>, quote: char, out: &mut String) -> bool {
    while let Some(c) = chars.next() {
        out.push(c);
        if c == quote {
            return true;
        }
        if c == '\\'
            && let Some(escape) = chars.next()
        {
            out.push(escape);
        }
    }
    false
}

#[cfg(test)]
#[path = "lex_tests.rs"]
mod tests;
