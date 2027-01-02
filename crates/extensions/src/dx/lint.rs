//! Static linter and manifest contribution validator for `irori ext check`.

use std::collections::BTreeSet;

use anyhow::{Result, bail, ensure};
use serde_json::Value;

use super::validate::{ExtDiagnostic, ExtDiagnosticSeverity};
use crate::ui_slot::surface::has_forbidden_format_char;

pub(crate) const MAX_KEYBINDINGS: usize = 16;
pub(crate) const MAX_SEARCH_PROVIDERS: usize = 8;
const MAX_TRANSLATION_LANGS: usize = 16;
const MAX_TRANSLATION_ENTRIES: usize = 400;
const MAX_LIBRARY_VIEWS: usize = 16;
const MAX_GAME_FIELDS: usize = 8;

const RESERVED_SHORTCUTS: &str = "ctrl+a ctrl+c ctrl+f ctrl+k ctrl+n ctrl+q ctrl+r ctrl+v ctrl+w ctrl+x ctrl+y ctrl+z ctrl+shift+z ctrl+shift+p alt+f4 ctrl+,";
const RESERVED_KEYWORDS: &str = "play install uninstall settings downloads library stats stores addons extensions themes studio bigpicture emulators wine help jogar instalar desinstalar configuracoes biblioteca estatisticas lojas temas emuladores ajuda";

/// Normalize and validate a declarative keybinding (`ctrl+alt+shift+<key>`).
pub fn normalize_keybinding(raw: &str) -> Result<String> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut key: Option<String> = None;
    for part in raw.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        ensure!(!part.is_empty(), "empty keybinding segment in `{raw}`");
        match part.as_str() {
            "ctrl" | "control" => {
                ensure!(!ctrl, "duplicate `ctrl` in `{raw}`");
                ctrl = true;
            }
            "alt" => {
                ensure!(!alt, "duplicate `alt` in `{raw}`");
                alt = true;
            }
            "shift" => {
                ensure!(!shift, "duplicate `shift` in `{raw}`");
                shift = true;
            }
            other => {
                ensure!(key.is_none(), "multiple main keys in `{raw}`");
                let valid = (other.len() == 1
                    && other
                        .as_bytes()
                        .first()
                        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
                    || other
                        .strip_prefix('f')
                        .and_then(|n| n.parse::<u8>().ok())
                        .is_some_and(|n| (1..=12).contains(&n));
                ensure!(
                    valid,
                    "unsupported key `{other}` (allowed: a-z, 0-9, f1-f12)"
                );
                key = Some(other.to_owned());
            }
        }
    }
    ensure!(
        ctrl || alt,
        "keybinding `{raw}` must include `ctrl` or `alt`"
    );
    let main_key = key.ok_or_else(|| anyhow::anyhow!("keybinding `{raw}` is missing a key"))?;
    let mut parts = Vec::with_capacity(4);
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    parts.push(main_key.as_str());
    let norm = parts.join("+");
    if RESERVED_SHORTCUTS
        .split_ascii_whitespace()
        .any(|r| r == norm)
    {
        bail!("keybinding `{norm}` is reserved by Irori or text editing");
    }
    Ok(norm)
}

pub(crate) fn validate_search_keyword(keyword: &str) -> Result<()> {
    ensure!(
        (2..=16).contains(&keyword.len())
            && keyword
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_lowercase)
            && keyword
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "search keyword `{keyword}` must match `[a-z][a-z0-9-]*` (2..=16 chars)"
    );
    ensure!(
        !RESERVED_KEYWORDS
            .split_ascii_whitespace()
            .any(|r| r == keyword),
        "search keyword `{keyword}` conflicts with a built-in palette command"
    );
    Ok(())
}

#[cfg(test)]
pub(crate) fn resolve_manifest_translation<'a>(
    translations: &'a std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, String>,
    >,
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
    ensure!(
        !expr
            .chars()
            .any(|c| c.is_control() || has_forbidden_format_char(c)),
        "{field_path}: forbidden control/format chars"
    );
    let lower = expr.to_ascii_lowercase();
    for forbidden in ["game.", "selected."] {
        if lower.contains(forbidden) {
            bail!("{field_path}: global `when` must not read `{forbidden}*`");
        }
    }
    Ok(())
}

struct Sink<'a>(&'a mut Vec<ExtDiagnostic>);
impl Sink<'_> {
    fn push(
        &mut self,
        sev: ExtDiagnosticSeverity,
        p: impl Into<String>,
        code: &str,
        msg: impl Into<String>,
        fix: &str,
    ) {
        self.0.push(ExtDiagnostic {
            severity: sev,
            field_path: p.into(),
            file: "extension.json".into(),
            code: code.into(),
            message: msg.into(),
            suggestion: fix.into(),
        });
    }
    fn err(&mut self, p: impl Into<String>, code: &str, msg: impl Into<String>, fix: &str) {
        self.push(ExtDiagnosticSeverity::Error, p, code, msg, fix);
    }
    fn warn(&mut self, p: impl Into<String>, code: &str, msg: impl Into<String>, fix: &str) {
        self.push(ExtDiagnosticSeverity::Warning, p, code, msg, fix);
    }
}

pub(super) fn lint_manifest_and_bundle(
    raw: &Value,
    bundle_src: Option<&str>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    let mut out = Sink(diagnostics);
    if let Some(c) = raw.get("contributes").and_then(Value::as_object) {
        lint_contributes(c, raw, &mut out);
    }
    if let Some(t) = raw.get("translations") {
        lint_translations(t, raw, &mut out);
    }
    if let Some(src) = bundle_src {
        lint_bundle_usage(raw, src, &mut out);
    }
}

fn lint_contributes(c: &serde_json::Map<String, Value>, raw: &Value, out: &mut Sink<'_>) {
    for (key, cap, code) in [
        ("keybindings", MAX_KEYBINDINGS, "too_many_keybindings"),
        ("search", MAX_SEARCH_PROVIDERS, "too_many_search_providers"),
        ("collections", MAX_LIBRARY_VIEWS, "too_many_library_views"),
        ("filters", MAX_LIBRARY_VIEWS, "too_many_library_views"),
        ("sorts", MAX_LIBRARY_VIEWS, "too_many_library_views"),
        ("game_fields", MAX_GAME_FIELDS, "too_many_game_fields"),
    ] {
        if let Some(arr) = c.get(key).and_then(Value::as_array)
            && arr.len() > cap
        {
            out.err(
                format!("contributes.{key}"),
                code,
                format!("{key} has {} items, max {cap}", arr.len()),
                "Reduce item count within cap.",
            );
        }
    }
    let mut seen_keys = BTreeSet::new();
    for (i, item) in c
        .get("keybindings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let p = format!("contributes.keybindings[{i}]");
        if let Some(k) = item
            .get("key")
            .or_else(|| item.get("keys"))
            .and_then(Value::as_str)
        {
            match normalize_keybinding(k) {
                Ok(n) if !seen_keys.insert(n.clone()) => out.err(
                    &p,
                    "duplicate_keybinding",
                    format!("duplicate `{n}`"),
                    "Use unique shortcuts.",
                ),
                Ok(_) => {}
                Err(e) => out.err(
                    &p,
                    "invalid_keybinding",
                    format!("{e:#}"),
                    "Use ctrl/alt with a-z, 0-9, f1-f12.",
                ),
            }
        }
    }
    let mut seen_kw = BTreeSet::new();
    for (i, item) in c
        .get("search")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let p = format!("contributes.search[{i}]");
        match item.get("keyword").and_then(Value::as_str) {
            None => out.err(
                &p,
                "missing_search_keyword",
                "missing `keyword`",
                "Add [a-z][a-z0-9-]* keyword.",
            ),
            Some(kw) => match validate_search_keyword(kw) {
                Err(e) => out.err(
                    &p,
                    "invalid_search_keyword",
                    format!("{e:#}"),
                    "Use a non-reserved lowercase keyword.",
                ),
                Ok(()) if !seen_kw.insert(kw.to_owned()) => out.err(
                    &p,
                    "duplicate_search_keyword",
                    format!("duplicate `{kw}`"),
                    "Use unique keywords.",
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
    let mut seen_m = BTreeSet::new();
    for (i, m) in c
        .get("moments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let p = format!("contributes.moments[{i}]");
        let on = m.get("on").and_then(Value::as_str).unwrap_or("");
        if !matches!(on, "boot" | "bigpicture_enter") {
            out.err(
                &p,
                "invalid_moment_trigger",
                format!("invalid moment `on`: `{on}`"),
                "Use `boot` or `bigpicture_enter`.",
            );
        }
        let modes: Vec<&str> = m
            .get("modes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| vec!["desktop"]);
        for mode in modes {
            if !seen_m.insert((on.to_owned(), mode.to_owned())) {
                out.err(
                    &p,
                    "duplicate_moment",
                    format!("duplicate moment ({on}, {mode})"),
                    "Keep one per (trigger, mode).",
                );
            }
        }
        if let Some(st) = m
            .get("when_setting")
            .or_else(|| m.get("whenSetting"))
            .and_then(Value::as_str)
            && !opts.contains(st)
        {
            out.err(
                &p,
                "unknown_moment_setting",
                format!("unknown `when_setting` `{st}`"),
                "Declare setting in options.fields.",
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
        for (i, item) in c
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(w) = item.get("when").and_then(Value::as_str) {
                let p = format!("contributes.{key}[{i}].when");
                if let Err(e) = validate_global_when_expr(&p, w) {
                    out.err(
                        p,
                        "invalid_global_when",
                        format!("{e:#}"),
                        "Global `when` cannot read game.*.",
                    );
                }
            }
        }
    }
}

fn lint_translations(val: &Value, raw: &Value, out: &mut Sink<'_>) {
    let Some(langs) = val.as_object() else {
        out.err(
            "translations",
            "invalid_translations",
            "translations must be an object",
            "Map locale -> key/value table.",
        );
        return;
    };
    if langs.len() > MAX_TRANSLATION_LANGS {
        out.err(
            "translations",
            "too_many_translation_langs",
            format!("{} languages exceeds {MAX_TRANSLATION_LANGS}", langs.len()),
            "Keep <= 16 languages.",
        );
    }
    let mut cloned = raw.clone();
    if let Some(obj) = cloned.as_object_mut() {
        obj.remove("translations");
    }
    let body = serde_json::to_string(&cloned).unwrap_or_default();
    for (lang, table) in langs {
        let Some(entries) = table.as_object() else {
            continue;
        };
        if entries.len() > MAX_TRANSLATION_ENTRIES {
            out.err(
                format!("translations.{lang}"),
                "too_many_translation_entries",
                format!(
                    "{} entries exceeds {MAX_TRANSLATION_ENTRIES}",
                    entries.len()
                ),
                "Keep <= 400 strings.",
            );
        }
        for (k, v) in entries {
            if let Some(s) = v.as_str()
                && (s.chars().count() > 240
                    || s.chars()
                        .any(|c| c.is_control() || has_forbidden_format_char(c)))
            {
                out.err(
                    format!("translations.{lang}.{k}"),
                    "invalid_translation_value",
                    "exceeds 240 chars or has control/bidi chars",
                    "Use clean single-line text.",
                );
            }
            if !body.contains(&format!("\"{k}\"")) {
                out.warn(
                    format!("translations.{lang}.{k}"),
                    "unused_translation_key",
                    format!("unused key `{k}`"),
                    "Remove or reference in manifest.",
                );
            }
        }
    }
}

fn lint_bundle_usage(raw: &Value, src: &str, out: &mut Sink<'_>) {
    for ev in raw
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if ev.ends_with(".*")
            || src.contains(ev)
            || (ev == "ui.surface" && src.contains("onSurface"))
            || (ev == "ui.action" && src.contains("onCommand"))
        {
            continue;
        }
        out.warn(
            "events",
            "missing_handler",
            format!("declared event `{ev}` not found in bundle"),
            "Register handler or remove event.",
        );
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
            out.warn(
                format!("permissions.{perm}"),
                "unused_permission",
                format!("permission `{perm}` has no matching call"),
                "Remove unused permissions.",
            );
        }
    }
}
