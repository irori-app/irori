//! Static linter and manifest contribution validator for `irori ext check`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value};

use super::validate::{ExtDiagnostic, ExtDiagnosticSeverity as Sev};
use crate::ui_slot::surface::bad_char;

pub(crate) const MAX_KEYBINDINGS: usize = 16;
pub(crate) const MAX_SEARCH_PROVIDERS: usize = 8;
const RESERVED_SHORTCUTS: &str = "ctrl+a ctrl+c ctrl+f ctrl+k ctrl+n ctrl+q ctrl+r ctrl+v ctrl+w ctrl+x ctrl+y ctrl+z ctrl+shift+z ctrl+shift+p alt+f4 ctrl+,";
const RESERVED_KEYWORDS: &str = "play install uninstall settings downloads library stats stores addons extensions themes studio bigpicture emulators wine help jogar instalar desinstalar configuracoes biblioteca estatisticas lojas temas emuladores ajuda";

macro_rules! diag {
    ($out:expr, $sev:ident, $p:expr, $code:expr, $msg:expr) => {
        $out.push(ExtDiagnostic {
            severity: Sev::$sev,
            field_path: ($p).into(),
            file: "extension.json".into(),
            code: $code.into(),
            message: ($msg).into(),
            suggestion: "Check extension.json manifest limits and declarations.".into(),
        })
    };
}

/// Normalize and validate a declarative keybinding (`ctrl+alt+shift+<key>`).
pub fn normalize_keybinding(raw: &str) -> Result<String> {
    let (mut ctrl, mut alt, mut shift, mut key) = (false, false, false, None::<String>);
    for part in raw.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        ensure!(!part.is_empty(), "empty keybinding segment in `{raw}`");
        let flag = match part.as_str() {
            "ctrl" | "control" => Some(&mut ctrl),
            "alt" => Some(&mut alt),
            "shift" => Some(&mut shift),
            _ => None,
        };
        if let Some(f) = flag {
            ensure!(!*f, "duplicate modifier `{part}`");
            *f = true;
        } else {
            ensure!(key.is_none(), "multiple main keys in `{raw}`");
            let single = part.len() == 1
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
            let fkey = part
                .strip_prefix('f')
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| (1..=12).contains(&n));
            ensure!(single || fkey, "unsupported key `{part}`");
            key = Some(part);
        }
    }
    ensure!(
        ctrl || alt,
        "keybinding `{raw}` must include `ctrl` or `alt`"
    );
    let main_key = key.ok_or_else(|| anyhow::anyhow!("keybinding `{raw}` is missing a key"))?;
    let mut parts: Vec<&str> = [(ctrl, "ctrl"), (alt, "alt"), (shift, "shift")]
        .into_iter()
        .filter_map(|(on, n)| on.then_some(n))
        .collect();
    parts.push(&main_key);
    let norm = parts.join("+");
    if RESERVED_SHORTCUTS.split(' ').any(|r| r == norm) {
        bail!("keybinding `{norm}` is reserved by Irori or text editing");
    }
    Ok(norm)
}

pub(crate) fn validate_search_keyword(kw: &str) -> Result<()> {
    let ok = (2..=16).contains(&kw.len())
        && kw.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && kw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !RESERVED_KEYWORDS.split(' ').any(|r| r == kw);
    ensure!(ok, "invalid or reserved search keyword `{kw}`");
    Ok(())
}

/// Resolve a manifest translation key for `locale` with base-language fallback.
pub fn resolve_manifest_translation<'a>(
    translations: &'a BTreeMap<String, BTreeMap<String, String>>,
    locale: &str,
    key: &'a str,
) -> &'a str {
    let norm = locale.replace('_', "-");
    translations
        .get(&norm)
        .or_else(|| translations.get(locale))
        .or_else(|| norm.split_once('-').and_then(|(b, _)| translations.get(b)))
        .and_then(|m| m.get(key))
        .map_or(key, String::as_str)
}

pub(crate) fn validate_global_when_expr(field_path: &str, expr: &str) -> Result<()> {
    let lower = expr.to_ascii_lowercase();
    ensure!(
        !expr.chars().any(bad_char) && !lower.contains("game.") && !lower.contains("selected."),
        "{field_path}: invalid global `when` expression"
    );
    Ok(())
}

fn arr<'a>(c: &'a Map<String, Value>, k: &str) -> &'a [Value] {
    c.get(k)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(super) fn lint_manifest_and_bundle(
    raw: &Value,
    bundle_src: Option<&str>,
    out: &mut Vec<ExtDiagnostic>,
) {
    if let Some(c) = raw.get("contributes").and_then(Value::as_object) {
        lint_contributes(c, raw, out);
    }
    if let Some(t) = raw.get("translations") {
        lint_translations(t, raw, out);
    }
    if let Some(src) = bundle_src {
        lint_bundle_usage(raw, src, out);
    }
}

fn lint_contributes(c: &Map<String, Value>, raw: &Value, out: &mut Vec<ExtDiagnostic>) {
    for (k, cap, code) in [
        ("keybindings", MAX_KEYBINDINGS, "too_many_keybindings"),
        ("search", MAX_SEARCH_PROVIDERS, "too_many_search_providers"),
        ("collections", 16, "too_many_library_views"),
        ("filters", 16, "too_many_library_views"),
        ("sorts", 16, "too_many_library_views"),
        ("game_fields", 8, "too_many_game_fields"),
    ] {
        if arr(c, k).len() > cap {
            diag!(
                out,
                Error,
                format!("contributes.{k}"),
                code,
                format!("{k} exceeds {cap}")
            );
        }
    }
    let (mut keys, mut kws, mut moments) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (i, item) in arr(c, "keybindings").iter().enumerate() {
        let p = format!("contributes.keybindings[{i}]");
        if let Some(k) = item
            .get("key")
            .or_else(|| item.get("keys"))
            .and_then(Value::as_str)
        {
            match normalize_keybinding(k) {
                Ok(n) if !keys.insert(n.clone()) => diag!(
                    out,
                    Error,
                    p,
                    "duplicate_keybinding",
                    format!("duplicate `{n}`")
                ),
                Err(e) => diag!(out, Error, p, "invalid_keybinding", format!("{e:#}")),
                Ok(_) => {}
            }
        }
    }
    for (i, item) in arr(c, "search").iter().enumerate() {
        let p = format!("contributes.search[{i}]");
        match item.get("keyword").and_then(Value::as_str) {
            None => diag!(out, Error, p, "missing_search_keyword", "missing `keyword`"),
            Some(kw) => match validate_search_keyword(kw) {
                Err(e) => diag!(out, Error, p, "invalid_search_keyword", format!("{e:#}")),
                Ok(()) if !kws.insert(kw.to_owned()) => diag!(
                    out,
                    Error,
                    p,
                    "duplicate_search_keyword",
                    format!("duplicate `{kw}`")
                ),
                Ok(()) => {}
            },
        }
    }
    let opts: BTreeSet<&str> = raw
        .pointer("/options/fields")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.get("id")?.as_str())
        .collect();
    for (i, m) in arr(c, "moments").iter().enumerate() {
        let (p, on) = (
            format!("contributes.moments[{i}]"),
            m.get("on").and_then(Value::as_str).unwrap_or(""),
        );
        if !matches!(on, "boot" | "bigpicture_enter") {
            diag!(
                out,
                Error,
                &p,
                "invalid_moment_trigger",
                format!("invalid `on`: `{on}`")
            );
        }
        let modes: Vec<&str> = m
            .get("modes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| vec!["desktop"]);
        for mode in modes {
            if !moments.insert((on.to_owned(), mode.to_owned())) {
                diag!(
                    out,
                    Error,
                    &p,
                    "duplicate_moment",
                    format!("duplicate ({on}, {mode})")
                );
            }
        }
        if let Some(st) = m
            .get("when_setting")
            .or_else(|| m.get("whenSetting"))
            .and_then(Value::as_str)
            && !opts.contains(st)
        {
            diag!(
                out,
                Error,
                &p,
                "unknown_moment_setting",
                format!("unknown `{st}`")
            );
        }
    }
    for key in [
        "keybindings",
        "collections",
        "filters",
        "sorts",
        "hide",
        "nav_tabs",
    ] {
        for (i, item) in arr(c, key).iter().enumerate() {
            if let Some(w) = item.get("when").and_then(Value::as_str) {
                let p = format!("contributes.{key}[{i}].when");
                if let Err(e) = validate_global_when_expr(&p, w) {
                    diag!(out, Error, p, "invalid_global_when", format!("{e:#}"));
                }
            }
        }
    }
}

fn lint_translations(val: &Value, raw: &Value, out: &mut Vec<ExtDiagnostic>) {
    let Some(langs) = val.as_object() else {
        diag!(
            out,
            Error,
            "translations",
            "invalid_translations",
            "must be an object"
        );
        return;
    };
    if langs.len() > 16 {
        diag!(
            out,
            Error,
            "translations",
            "too_many_translation_langs",
            "exceeds 16 languages"
        );
    }
    let mut cloned = raw.clone();
    if let Some(obj) = cloned.as_object_mut() {
        obj.remove("translations");
    }
    let body = serde_json::to_string(&cloned).unwrap_or_default();
    for (lang, entries) in langs.iter().filter_map(|(l, v)| Some((l, v.as_object()?))) {
        if entries.len() > 400 {
            diag!(
                out,
                Error,
                format!("translations.{lang}"),
                "too_many_translation_entries",
                "exceeds 400 entries"
            );
        }
        for (k, v) in entries {
            let p = format!("translations.{lang}.{k}");
            if v.as_str()
                .is_some_and(|s| s.chars().count() > 240 || s.chars().any(bad_char))
            {
                diag!(
                    out,
                    Error,
                    &p,
                    "invalid_translation_value",
                    "too long or control/bidi"
                );
            }
            if !body.contains(&format!("\"{k}\"")) {
                diag!(
                    out,
                    Warning,
                    p,
                    "unused_translation_key",
                    format!("unused key `{k}`")
                );
            }
        }
    }
}

fn lint_bundle_usage(raw: &Value, src: &str, out: &mut Vec<ExtDiagnostic>) {
    for ev in raw
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !(ev.ends_with(".*")
            || src.contains(ev)
            || (ev == "ui.surface" && src.contains("onSurface"))
            || (ev == "ui.action" && src.contains("onCommand")))
        {
            diag!(
                out,
                Warning,
                "events",
                "missing_handler",
                format!("missing `{ev}`")
            );
        }
    }
    let Some(perms) = raw.get("permissions").and_then(Value::as_object) else {
        return;
    };
    for &(perm, markers) in &[
        ("kv", &["host.kv.", "irori.kv.", "storage."][..]),
        (
            "secrets",
            &["host.secrets.", "irori.secrets.", "getSecret", "get_secret"],
        ),
        ("hosts", &["host.http.", "irori.http.", "https://", "http"]),
        ("fs_read_roots", &["host.fs.", "irori.fs."]),
    ] {
        let active = perms.get(perm).is_some_and(|v| {
            v.as_bool() == Some(true) || v.as_array().is_some_and(|a| !a.is_empty())
        });
        if active && !markers.iter().any(|m| src.contains(m)) {
            diag!(
                out,
                Warning,
                format!("permissions.{perm}"),
                "unused_permission",
                format!("unused `{perm}`")
            );
        }
    }
}
