//! Pure-Rust lexical TypeScript type-annotation stripper for offline pack
//! authoring (`pack.ts` -> plain ES2020 JavaScript executed in QuickJS).
//!
//! Zero Node.js, zero `swc`, zero `unsafe`. Preserves line numbers where
//! possible so QuickJS syntax diagnostics point to the authored line.

use anyhow::{Result, ensure};

/// Maximum source file size accepted for TypeScript stripping (512 KiB).
pub const MAX_TS_SOURCE_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokKind {
    Ident,
    Number,
    Str,
    Template,
    Punct,
    Space,
    Newline,
}

#[derive(Clone, Debug)]
struct Tok {
    kind: TokKind,
    text: String,
}

/// Strip TypeScript type syntax from `source`, emitting valid JavaScript for QuickJS.
pub fn strip_typescript(source: &str) -> Result<String> {
    ensure!(
        source.len() <= MAX_TS_SOURCE_BYTES,
        "TypeScript source exceeds {MAX_TS_SOURCE_BYTES} bytes"
    );
    let toks = lex(source)?;
    let mut out = String::with_capacity(source.len());
    let mut i = 0;

    while let Some(tok) = toks.get(i) {
        // Only peek on demand: looking ahead through spaces after every
        // token would turn long blank sections into quadratic work.
        let next = || skip_ws(&toks, i + 1);
        let following = || toks.get(next()).map(|t| t.text.as_str());
        let after_name = || toks.get(skip_ws(&toks, next() + 1));
        i = match tok.text.as_str() {
            "import" if following() == Some("type") => skip(&toks, i, Skip::Import, &mut out),
            "export"
                if following() == Some("type")
                    && after_name().is_some_and(|t| t.kind == TokKind::Ident || t.text == "{") =>
            {
                skip(&toks, i, Skip::Alias, &mut out)
            }
            "export" if following() == Some("interface") => {
                skip(&toks, next(), Skip::Interface, &mut out)
            }
            "import" | "export" if following() == Some("{") => {
                emit_cleaned_import(&toks, i, &mut out)
            }
            "interface" if is_stmt_start(&toks, i) => skip(&toks, i, Skip::Interface, &mut out),
            "type"
                if is_stmt_start(&toks, i)
                    && toks.get(next()).is_some_and(|t| t.kind == TokKind::Ident)
                    && after_name().is_some_and(|t| matches!(t.text.as_str(), "=" | "<")) =>
            {
                skip(&toks, i, Skip::Alias, &mut out)
            }
            "as" | "satisfies" if following() != Some(":") && prev_is_expr_end(&toks, i) => {
                skip(&toks, i + 1, Skip::Type, &mut out)
            }
            ":" if is_annotation(&toks, i, false) => skip(&toks, i + 1, Skip::Type, &mut out),
            "?" if following() == Some(":") && is_annotation(&toks, i, true) => {
                skip(&toks, next() + 1, Skip::Type, &mut out)
            }
            "readonly"
                if following() != Some(":")
                    && prev_sig(&toks, i).is_some_and(|p| matches!(p.text.as_str(), "(" | ",")) =>
            {
                i + 1
            }
            _ => {
                out.push_str(&tok.text);
                i + 1
            }
        };
    }

    Ok(out)
}

fn lex(source: &str) -> Result<Vec<Tok>> {
    use TokKind::*;
    let mut chars = source.chars().peekable();
    let mut out = Vec::new();
    while let Some(ch) = chars.next() {
        if ch == '/'
            && crate::lex::comment(&mut chars, "TypeScript source", || {
                out.push(Tok {
                    kind: Newline,
                    text: "\n".into(),
                });
            })?
        {
            continue;
        }
        let mut text = String::from(ch);
        let kind = match ch {
            '\n' => Newline,
            c if c.is_whitespace() => {
                while let Some(c) = chars.next_if(|&c| c.is_whitespace() && c != '\n') {
                    text.push(c);
                }
                Space
            }
            '\'' | '"' | '`' => {
                let (kind, name) = if ch == '`' {
                    (Template, "template")
                } else {
                    (Str, "string")
                };
                ensure!(
                    crate::lex::literal(&mut chars, ch, &mut text),
                    "unterminated {name} literal in TypeScript source"
                );
                kind
            }
            c if c.is_ascii_digit() => {
                while let Some(c) =
                    chars.next_if(|&c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
                {
                    text.push(c);
                }
                Number
            }
            c if c.is_ascii_alphabetic() || matches!(c, '_' | '$') => {
                while let Some(c) =
                    chars.next_if(|&c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
                {
                    text.push(c);
                }
                Ident
            }
            _ => {
                // Multi-char operators relevant to grammar disambiguation.
                if let Some(next) = chars.next_if(|&c| {
                    matches!(
                        (ch, c),
                        ('=', '>')
                            | ('=' | '!' | '<' | '>', '=')
                            | ('&', '&')
                            | ('|', '|')
                            | ('?', '?')
                    )
                }) {
                    text.push(next);
                }
                Punct
            }
        };
        out.push(Tok { kind, text });
    }
    Ok(out)
}

fn skip_ws(toks: &[Tok], idx: usize) -> usize {
    toks.iter()
        .enumerate()
        .skip(idx)
        .find(|(_, t)| !matches!(t.kind, TokKind::Space | TokKind::Newline))
        .map_or(toks.len(), |(i, _)| i)
}

fn before(toks: &[Tok], idx: usize) -> impl Iterator<Item = (usize, &Tok)> {
    toks.iter()
        .enumerate()
        .take(idx)
        .rev()
        .filter(|(_, t)| !matches!(t.kind, TokKind::Space | TokKind::Newline))
}

fn prev_sig(toks: &[Tok], idx: usize) -> Option<&Tok> {
    before(toks, idx).next().map(|(_, t)| t)
}

fn is_stmt_start(toks: &[Tok], idx: usize) -> bool {
    prev_sig(toks, idx).is_none_or(|t| matches!(t.text.as_str(), ";" | "{" | "}"))
}

fn prev_is_expr_end(toks: &[Tok], idx: usize) -> bool {
    prev_sig(toks, idx).is_some_and(|t| {
        matches!(
            t.kind,
            TokKind::Ident | TokKind::Number | TokKind::Str | TokKind::Template
        ) || matches!(t.text.as_str(), ")" | "]" | "}")
    })
}

/// Distinguish a variable, parameter or return type from a JavaScript
/// property. The optional marker is recognized only after a parameter name.
fn is_annotation(toks: &[Tok], idx: usize, optional: bool) -> bool {
    let mut previous = before(toks, idx);
    let Some((pos, name)) = previous.next() else {
        return false;
    };
    if name.text == ")" {
        return !optional && looks_like_return_type(toks, idx + 1);
    }
    if name.kind != TokKind::Ident {
        return false;
    }
    match previous.next().map(|(_, t)| t.text.as_str()) {
        Some("const" | "let" | "var") => !optional,
        Some("(" | ",") => optional || inside_fn_params(toks, pos),
        Some("readonly") => !optional && inside_fn_params(toks, pos),
        _ => false,
    }
}

fn looks_like_return_type(toks: &[Tok], start: usize) -> bool {
    let mut i = start;
    let mut angle = 0usize;
    let mut paren = 0usize;
    let mut brace = 0usize;
    let mut bracket = 0usize;
    while let Some(t) = toks.get(i) {
        match t.text.as_str() {
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            "(" => paren += 1,
            ")" => paren = paren.saturating_sub(1),
            "[" => bracket += 1,
            "]" => bracket = bracket.saturating_sub(1),
            "{" if angle == 0 && paren == 0 && bracket == 0 => {
                // Could be `{ ... }` object type or function body `{`.
                // If we already saw a type token before `{`, this `{` starts the function body.
                if i > skip_ws(toks, start) && brace == 0 {
                    return true;
                }
                brace += 1;
            }
            "}" => {
                if brace == 0 {
                    return false;
                }
                brace -= 1;
            }
            "=>" if angle == 0 && paren == 0 && brace == 0 && bracket == 0 => return true,
            ";" | "," if angle == 0 && paren == 0 && brace == 0 && bracket == 0 => return false,
            _ => {}
        }
        i += 1;
    }
    false
}

fn inside_fn_params(toks: &[Tok], ident_idx: usize) -> bool {
    let mut depth = 0usize;
    for (open, t) in before(toks, ident_idx) {
        match t.text.as_str() {
            ")" => depth += 1,
            "(" if depth > 0 => depth -= 1,
            "(" => {
                let mut previous = before(toks, open);
                if let Some((_, name)) = previous.next()
                    && (name.text == "function"
                        || (name.kind == TokKind::Ident
                            && previous.next().is_some_and(|(_, t)| t.text == "function")))
                {
                    return true;
                }
                // Arrow functions can start with a bare parameter list.
                for (i, t) in toks.iter().enumerate().skip(open + 1) {
                    match t.text.as_str() {
                        "(" => depth += 1,
                        ")" if depth > 0 => depth -= 1,
                        ")" => {
                            return toks
                                .get(skip_ws(toks, i + 1))
                                .is_some_and(|n| matches!(n.text.as_str(), "=>" | ":"));
                        }
                        _ => {}
                    }
                }
                return false;
            }
            "{" | ";" => return false,
            _ => {}
        }
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    Import,
    Interface,
    Alias,
    Type,
}

/// Erase one type-only construct. Declarations consume their terminator,
/// while an inline annotation leaves the next JavaScript token untouched.
fn skip(toks: &[Tok], mut i: usize, mode: Skip, out: &mut String) -> usize {
    let (mut brace, mut paren, mut bracket, mut angle) = (0usize, 0usize, 0usize, 0usize);
    let mut consumed = false;
    while let Some(t) = toks.get(i) {
        if t.kind == TokKind::Newline {
            out.push('\n');
        }
        let top = brace == 0 && paren == 0 && bracket == 0 && angle == 0;
        let text = t.text.as_str();
        if mode == Skip::Type
            && top
            && consumed
            && matches!(text, "=" | "," | ")" | ";" | "=>" | "]" | "}" | "{")
        {
            break;
        }
        match text {
            ";" if mode == Skip::Import || (mode == Skip::Alias && top) => return i + 1,
            "}" if mode == Skip::Interface && brace == 1 => return i + 1,
            "}" if mode == Skip::Type && brace == 0 => break,
            ")" if mode == Skip::Type && paren == 0 => break,
            "]" if mode == Skip::Type && bracket == 0 => break,
            "{" => brace += 1,
            "}" => brace = brace.saturating_sub(1),
            "(" => paren += 1,
            ")" => paren = paren.saturating_sub(1),
            "[" => bracket += 1,
            "]" => bracket = bracket.saturating_sub(1),
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            _ => {}
        }
        consumed |= !matches!(t.kind, TokKind::Newline | TokKind::Space);
        i += 1;
    }
    i
}

fn emit_cleaned_import(toks: &[Tok], start: usize, out: &mut String) -> usize {
    let mut i = start;
    // Emit `import` and whitespace up to `{`.
    while let Some(t) = toks.get(i) {
        out.push_str(&t.text);
        i += 1;
        if t.text == "{" {
            break;
        }
    }
    // Collect specifier entries inside `{ ... }`, skipping `type Foo` entries.
    let mut current = String::new();
    let mut separator = "";
    out.push(' ');
    while let Some(t) = toks.get(i) {
        i += 1;
        if matches!(t.text.as_str(), "," | "}") {
            let trimmed = current.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("type ") {
                out.push_str(separator);
                out.push_str(trimmed);
                separator = ", ";
            }
            if t.text == "}" {
                break;
            }
            current.clear();
        } else {
            current.push_str(&t.text);
        }
    }
    out.push_str(" }");
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_types_interfaces_imports_and_assertions_while_keeping_js() {
        let ts = r##"
import type { PackDef } from "./irori-pack.d.ts";
import { definePack, type SceneNode, zStack } from "./irori-pack.d.ts";

interface LocalPalette {
  accent: string;
}

type Mode = "desktop" | "bigpicture";

const palette: LocalPalette = { accent: "#4FD1C5" };
const mode = ("desktop" as Mode);

function makeHud(title: string, compact?: boolean): { id: string } {
  const label = compact ? "short" : title;
  return { id: label } satisfies { id: string };
}

export default definePack({
  id: "studio.demo",
  accent: palette.accent,
  mode,
  hud: makeHud("Console Deck", false),
});
"##;
        let js = strip_typescript(ts).unwrap();
        assert!(!js.contains("import type"));
        assert!(!js.contains("interface LocalPalette"));
        assert!(!js.contains("type Mode"));
        assert!(!js.contains("as Mode"));
        assert!(!js.contains("satisfies"));
        assert!(js.contains("import { definePack, zStack } from \"./irori-pack.d.ts\""));
        assert!(js.contains("compact ? \"short\" : title"));
        assert!(js.contains("export default definePack("));
    }

    #[test]
    fn preserves_as_aliases_in_named_exports_and_extensionless_sdk_imports() {
        let ts = r##"
import { definePack as dp } from "./irori-pack";
const helper = 1;
export { type LocalOnly, helper as exportedHelper };
export default dp({ id: "studio.alias" });
"##;
        let js = strip_typescript(ts).unwrap();
        assert!(js.contains("import { definePack as dp } from \"./irori-pack\""));
        assert!(js.contains("export { helper as exportedHelper }"));
        assert!(!js.contains("LocalOnly"));
    }

    #[test]
    fn strips_extension_hook_typescript_annotations() {
        let ts = r##"
interface TrackerState {
  unlocked: number;
  title?: string;
}
type SlotResult = { type: string; label: string };
const cache: Record<string, TrackerState> = {};
irori.registerHook("ui.slot", async (payload: { title: string }): Promise<SlotResult> => {
  const count: number = cache[payload.title]?.unlocked ?? 0;
  return { type: "badge", label: `${count}` } as SlotResult;
});
"##;
        let js = strip_typescript(ts).unwrap();
        assert!(!js.contains("interface TrackerState"));
        assert!(!js.contains("type SlotResult"));
        assert!(!js.contains(": Record<"));
        assert!(!js.contains("Promise<SlotResult>"));
        assert!(!js.contains("as SlotResult"));
        assert!(js.contains("const cache") && js.contains("= {};"));
        assert!(js.contains("irori.registerHook(\"ui.slot\", async (payload)"));
    }
}
