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
pub(crate) fn strip_typescript(source: &str) -> Result<String> {
    ensure!(
        source.len() <= MAX_TS_SOURCE_BYTES,
        "TypeScript source exceeds {MAX_TS_SOURCE_BYTES} bytes"
    );
    let toks = lex(source)?;
    let mut out = String::with_capacity(source.len());
    let mut i = 0;

    while let Some(tok) = toks.get(i) {
        // 1. `import type ...;` or `export type ...;`
        if tok.kind == TokKind::Ident && (tok.text == "import" || tok.text == "export") {
            let next_idx = skip_ws(&toks, i + 1);
            if toks
                .get(next_idx)
                .is_some_and(|t| t.kind == TokKind::Ident && t.text == "type")
            {
                let after_type = skip_ws(&toks, next_idx + 1);
                // `export type Foo = ...;` or `import type { ... } from "...";`
                if tok.text == "import" {
                    i = skip_statement(&toks, i, &mut out);
                    continue;
                }
                if toks
                    .get(after_type)
                    .is_some_and(|t| t.kind == TokKind::Ident || t.text == "{")
                {
                    i = skip_type_alias_or_export(&toks, i, &mut out);
                    continue;
                }
            }
            // `export interface Foo { ... }`
            if tok.text == "export"
                && toks
                    .get(next_idx)
                    .is_some_and(|t| t.kind == TokKind::Ident && t.text == "interface")
            {
                i = skip_interface(&toks, next_idx, &mut out);
                continue;
            }
        }

        // 2. Top-level or statement `interface Foo { ... }`
        if tok.kind == TokKind::Ident && tok.text == "interface" && is_stmt_start(&toks, i) {
            i = skip_interface(&toks, i, &mut out);
            continue;
        }

        // 3. Top-level or statement `type Foo = ...;`
        if tok.kind == TokKind::Ident && tok.text == "type" && is_stmt_start(&toks, i) {
            let next_idx = skip_ws(&toks, i + 1);
            if toks.get(next_idx).is_some_and(|t| t.kind == TokKind::Ident) {
                let after_name = skip_ws(&toks, next_idx + 1);
                if toks
                    .get(after_name)
                    .is_some_and(|t| t.text == "=" || t.text == "<")
                {
                    i = skip_type_alias_or_export(&toks, i, &mut out);
                    continue;
                }
            }
        }

        // 4. `import { type Foo, bar } from "./x"` or `export { type Foo, bar as baz }`
        //    — remove `type Foo,` inside specifiers while preserving `as` aliases.
        if tok.kind == TokKind::Ident && (tok.text == "import" || tok.text == "export") {
            let next_idx = skip_ws(&toks, i + 1);
            if toks.get(next_idx).is_some_and(|t| t.text == "{") {
                i = emit_cleaned_import(&toks, i, &mut out);
                continue;
            }
        }

        // 5. `as Type` or `satisfies Type`
        if tok.kind == TokKind::Ident
            && (tok.text == "as" || tok.text == "satisfies")
            && !is_property_key(&toks, i)
            && prev_is_expr_end(&toks, i)
        {
            i = skip_type_expr(&toks, i + 1, &mut out);
            continue;
        }

        // 6. `const x: Type = ...` or `let x: Type = ...` or parameter `(a: Type, b?: Type): Ret =>`
        if tok.kind == TokKind::Punct && tok.text == ":" && is_type_colon(&toks, i) {
            i = skip_type_expr(&toks, i + 1, &mut out);
            continue;
        }

        // 7. Optional parameter marker `param?: Type`
        if tok.kind == TokKind::Punct && tok.text == "?" {
            let next_idx = skip_ws(&toks, i + 1);
            if toks
                .get(next_idx)
                .is_some_and(|t| t.kind == TokKind::Punct && t.text == ":")
                && is_param_optional_marker(&toks, i)
            {
                i = skip_type_expr(&toks, next_idx + 1, &mut out);
                continue;
            }
        }

        // 8. Non-null assertion or `readonly` keyword before identifier in params
        if tok.kind == TokKind::Ident && tok.text == "readonly" && !is_property_key(&toks, i) {
            let prev = prev_sig(&toks, i);
            if prev.is_some_and(|p| matches!(p.text.as_str(), "(" | ",")) {
                i += 1;
                continue;
            }
        }

        out.push_str(&tok.text);
        i += 1;
    }

    Ok(out)
}

fn lex(source: &str) -> Result<Vec<Tok>> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;

    while let Some(&ch) = chars.get(i) {
        if ch == '\n' {
            out.push(Tok {
                kind: TokKind::Newline,
                text: "\n".into(),
            });
            i += 1;
        } else if ch.is_whitespace() {
            let mut s = String::new();
            while let Some(&c) = chars.get(i) {
                if c.is_whitespace() && c != '\n' {
                    s.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Tok {
                kind: TokKind::Space,
                text: s,
            });
        } else if ch == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while let Some(&c) = chars.get(i) {
                if c == '\n' {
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
                    out.push(Tok {
                        kind: TokKind::Newline,
                        text: "\n".into(),
                    });
                }
                i += 1;
            }
            ensure!(closed, "unterminated block comment in TypeScript source");
        } else if ch == '\'' || ch == '"' {
            let quote = ch;
            let mut s = String::new();
            s.push(ch);
            i += 1;
            let mut closed = false;
            while let Some(&c) = chars.get(i) {
                s.push(c);
                if c == '\\' {
                    if let Some(&esc) = chars.get(i + 1) {
                        s.push(esc);
                        i += 2;
                        continue;
                    }
                } else if c == quote {
                    closed = true;
                    i += 1;
                    break;
                }
                i += 1;
            }
            ensure!(closed, "unterminated string literal in TypeScript source");
            out.push(Tok {
                kind: TokKind::Str,
                text: s,
            });
        } else if ch == '`' {
            let mut s = String::new();
            s.push(ch);
            i += 1;
            let mut closed = false;
            while let Some(&c) = chars.get(i) {
                s.push(c);
                if c == '\\' {
                    if let Some(&esc) = chars.get(i + 1) {
                        s.push(esc);
                        i += 2;
                        continue;
                    }
                } else if c == '`' {
                    closed = true;
                    i += 1;
                    break;
                }
                i += 1;
            }
            ensure!(closed, "unterminated template literal in TypeScript source");
            out.push(Tok {
                kind: TokKind::Template,
                text: s,
            });
        } else if ch.is_ascii_digit() {
            let mut s = String::new();
            while let Some(&c) = chars.get(i) {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
                    s.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Tok {
                kind: TokKind::Number,
                text: s,
            });
        } else if ch.is_ascii_alphabetic() || matches!(ch, '_' | '$') {
            let mut s = String::new();
            while let Some(&c) = chars.get(i) {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '$') {
                    s.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Tok {
                kind: TokKind::Ident,
                text: s,
            });
        } else {
            // Multi-char operators relevant to grammar disambiguation.
            let two = chars
                .get(i + 1)
                .map(|&b| format!("{ch}{b}"))
                .unwrap_or_default();
            if matches!(
                two.as_str(),
                "=>" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "??"
            ) {
                out.push(Tok {
                    kind: TokKind::Punct,
                    text: two,
                });
                i += 2;
            } else {
                out.push(Tok {
                    kind: TokKind::Punct,
                    text: ch.to_string(),
                });
                i += 1;
            }
        }
    }
    Ok(out)
}

fn skip_ws(toks: &[Tok], mut idx: usize) -> usize {
    while let Some(t) = toks.get(idx) {
        if matches!(t.kind, TokKind::Space | TokKind::Newline) {
            idx += 1;
        } else {
            break;
        }
    }
    idx
}

fn prev_sig(toks: &[Tok], idx: usize) -> Option<&Tok> {
    let mut k = idx;
    while k > 0 {
        k -= 1;
        if let Some(t) = toks.get(k)
            && !matches!(t.kind, TokKind::Space | TokKind::Newline)
        {
            return Some(t);
        }
    }
    None
}

fn prev_sig_idx(toks: &[Tok], idx: usize) -> Option<usize> {
    let mut k = idx;
    while k > 0 {
        k -= 1;
        if let Some(t) = toks.get(k)
            && !matches!(t.kind, TokKind::Space | TokKind::Newline)
        {
            return Some(k);
        }
    }
    None
}

fn is_stmt_start(toks: &[Tok], idx: usize) -> bool {
    match prev_sig(toks, idx) {
        None => true,
        Some(t) => matches!(t.text.as_str(), ";" | "{" | "}"),
    }
}

fn is_property_key(toks: &[Tok], idx: usize) -> bool {
    let next = skip_ws(toks, idx + 1);
    toks.get(next).is_some_and(|t| t.text == ":")
}

fn prev_is_expr_end(toks: &[Tok], idx: usize) -> bool {
    prev_sig(toks, idx).is_some_and(|t| {
        matches!(
            t.kind,
            TokKind::Ident | TokKind::Number | TokKind::Str | TokKind::Template
        ) || matches!(t.text.as_str(), ")" | "]" | "}")
    })
}

fn is_param_optional_marker(toks: &[Tok], q_idx: usize) -> bool {
    let Some(prev_i) = prev_sig_idx(toks, q_idx) else {
        return false;
    };
    if toks.get(prev_i).is_none_or(|t| t.kind != TokKind::Ident) {
        return false;
    }
    prev_sig(toks, prev_i).is_some_and(|p| matches!(p.text.as_str(), "(" | ","))
}

fn is_type_colon(toks: &[Tok], colon_idx: usize) -> bool {
    let Some(prev_i) = prev_sig_idx(toks, colon_idx) else {
        return false;
    };
    let Some(prev) = toks.get(prev_i) else {
        return false;
    };
    // Function return type: `): RetType {` or `): RetType =>`
    if prev.text == ")" {
        return looks_like_return_type(toks, colon_idx + 1);
    }
    if prev.kind != TokKind::Ident {
        return false;
    }
    // Variable declaration: `const foo: Type = ...` or `let foo: Type = ...`
    if let Some(before) = prev_sig(toks, prev_i) {
        if matches!(before.text.as_str(), "const" | "let" | "var") {
            return true;
        }
        // Function parameter inside `(` ... `)`
        if matches!(before.text.as_str(), "(" | "," | "readonly") && inside_fn_params(toks, prev_i)
        {
            return true;
        }
    }
    false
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
    let mut k = ident_idx;
    while k > 0 {
        k -= 1;
        let Some(t) = toks.get(k) else {
            break;
        };
        match t.text.as_str() {
            ")" => depth += 1,
            "(" => {
                if depth == 0 {
                    // Check what precedes `(` or what follows the matching `)`.
                    if let Some(before) = prev_sig(toks, k) {
                        if before.text == "function" {
                            return true;
                        }
                        if before.kind == TokKind::Ident
                            && prev_sig(toks, prev_sig_idx(toks, k).unwrap_or(0))
                                .is_some_and(|p| p.text == "function")
                        {
                            return true;
                        }
                    }
                    // Scan forward to matching `)` to check for `=>` or `: Ret =>` / `{`.
                    return matching_paren_is_fn(toks, k);
                }
                depth -= 1;
            }
            "{" | ";" => return false,
            _ => {}
        }
    }
    false
}

fn matching_paren_is_fn(toks: &[Tok], open_idx: usize) -> bool {
    let mut depth = 0usize;
    let mut i = open_idx;
    while let Some(t) = toks.get(i) {
        if t.text == "(" {
            depth += 1;
        } else if t.text == ")" {
            depth -= 1;
            if depth == 0 {
                let next = skip_ws(toks, i + 1);
                return toks
                    .get(next)
                    .is_some_and(|n| n.text == "=>" || n.text == ":");
            }
        }
        i += 1;
    }
    false
}

fn skip_statement(toks: &[Tok], mut i: usize, out: &mut String) -> usize {
    while let Some(t) = toks.get(i) {
        if t.kind == TokKind::Newline {
            out.push('\n');
        }
        i += 1;
        if t.text == ";" {
            break;
        }
    }
    i
}

fn skip_interface(toks: &[Tok], mut i: usize, out: &mut String) -> usize {
    let mut depth = 0usize;
    let mut seen_open = false;
    while let Some(t) = toks.get(i) {
        if t.kind == TokKind::Newline {
            out.push('\n');
        }
        if t.text == "{" {
            depth += 1;
            seen_open = true;
        } else if t.text == "}" {
            depth = depth.saturating_sub(1);
            if seen_open && depth == 0 {
                i += 1;
                break;
            }
        }
        i += 1;
    }
    i
}

fn skip_type_alias_or_export(toks: &[Tok], mut i: usize, out: &mut String) -> usize {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut angle = 0usize;
    while let Some(t) = toks.get(i) {
        if t.kind == TokKind::Newline {
            out.push('\n');
        }
        match t.text.as_str() {
            "{" => brace += 1,
            "}" => brace = brace.saturating_sub(1),
            "(" => paren += 1,
            ")" => paren = paren.saturating_sub(1),
            "[" => bracket += 1,
            "]" => bracket = bracket.saturating_sub(1),
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            ";" if brace == 0 && paren == 0 && bracket == 0 && angle == 0 => {
                i += 1;
                break;
            }
            _ => {}
        }
        i += 1;
    }
    i
}

fn skip_type_expr(toks: &[Tok], mut i: usize, out: &mut String) -> usize {
    let mut brace = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut angle = 0usize;
    let mut consumed_any = false;
    while let Some(t) = toks.get(i) {
        if t.kind == TokKind::Newline {
            out.push('\n');
            i += 1;
            continue;
        }
        if t.kind == TokKind::Space {
            i += 1;
            continue;
        }
        let at_top = brace == 0 && paren == 0 && bracket == 0 && angle == 0;
        if at_top && consumed_any {
            match t.text.as_str() {
                "=" | "," | ")" | ";" | "=>" | "]" | "}" => break,
                "{" => break,
                _ => {}
            }
        }
        match t.text.as_str() {
            "{" => brace += 1,
            "}" => {
                if brace == 0 {
                    break;
                }
                brace -= 1;
            }
            "(" => paren += 1,
            ")" => {
                if paren == 0 {
                    break;
                }
                paren -= 1;
            }
            "[" => bracket += 1,
            "]" => {
                if bracket == 0 {
                    break;
                }
                bracket -= 1;
            }
            "<" => angle += 1,
            ">" => angle = angle.saturating_sub(1),
            _ => {}
        }
        consumed_any = true;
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
    let mut kept: Vec<String> = Vec::new();
    let mut current = String::new();
    while let Some(t) = toks.get(i) {
        if t.text == "}" {
            let trimmed = current.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("type ") {
                kept.push(trimmed.to_string());
            }
            i += 1;
            break;
        }
        if t.text == "," {
            let trimmed = current.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("type ") {
                kept.push(trimmed.to_string());
            }
            current.clear();
        } else {
            current.push_str(&t.text);
        }
        i += 1;
    }
    out.push(' ');
    out.push_str(&kept.join(", "));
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
}
