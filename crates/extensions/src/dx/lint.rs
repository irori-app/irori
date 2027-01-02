//! Static linter and manifest contribution validator for `irori ext check`.
//!
//! Validates keybindings, palette search keywords, manifest translations,
//! startup/Big Screen moments, global `when` expressions, and cross-checks
//! declared hooks/permissions against the JS/TS bundle.

use std::collections::BTreeSet;

use anyhow::{Result, bail, ensure};
use serde_json::Value;

use super::validate::{ExtDiagnostic, ExtDiagnosticSeverity};
use crate::ui_slot::surface::has_forbidden_format_char;

pub const MAX_KEYBINDINGS: usize = 16;
pub const MAX_SEARCH_PROVIDERS: usize = 8;
pub const MAX_TRANSLATION_LANGS: usize = 16;
pub const MAX_TRANSLATION_ENTRIES: usize = 400;
pub const MAX_LIBRARY_VIEWS: usize = 16;
pub const MAX_GAME_FIELDS: usize = 8;

/// Built-in shortcuts reserved by Irori shell and standard text editing.
pub const RESERVED_SHORTCUTS: &[&str] = &[
    "ctrl+a",
    "ctrl+c",
    "ctrl+f",
    "ctrl+k",
    "ctrl+n",
    "ctrl+q",
    "ctrl+r",
    "ctrl+v",
    "ctrl+w",
    "ctrl+x",
    "ctrl+y",
    "ctrl+z",
    "ctrl+shift+z",
    "ctrl+shift+p",
    "alt+f4",
    "ctrl+,",
];

/// Built-in Command Palette verbs (English + Portuguese) that extensions must not shadow.
pub const RESERVED_SEARCH_KEYWORDS: &[&str] = &[
    "play",
    "install",
    "uninstall",
    "settings",
    "downloads",
    "library",
    "stats",
    "stores",
    "addons",
    "extensions",
    "themes",
    "studio",
    "bigpicture",
    "emulators",
    "wine",
    "help",
    "jogar",
    "instalar",
    "desinstalar",
    "configuracoes",
    "biblioteca",
    "estatisticas",
    "lojas",
    "temas",
    "emuladores",
    "ajuda",
];

/// Normalize and validate a declarative keybinding (`ctrl+alt+shift+<key>`).
pub fn normalize_keybinding(raw: &str) -> Result<String> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut key: Option<String> = None;
    for part in raw.split('+').map(|s| s.trim().to_ascii_lowercase()) {
        ensure!(!part.is_empty(), "empty keybinding segment in `{raw}`");
        match part.as_str() {
            "ctrl" | "control" => {
                ensure!(!ctrl, "duplicate `ctrl` modifier in `{raw}`");
                ctrl = true;
            }
            "alt" => {
                ensure!(!alt, "duplicate `alt` modifier in `{raw}`");
                alt = true;
            }
            "shift" => {
                ensure!(!shift, "duplicate `shift` modifier in `{raw}`");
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
    let normalized = parts.join("+");
    if RESERVED_SHORTCUTS.contains(&normalized.as_str()) {
        bail!("keybinding `{normalized}` is reserved by Irori or text editing");
    }
    Ok(normalized)
}

/// Validate a palette search provider keyword (`2..=16` chars `[a-z][a-z0-9-]*`).
pub(crate) fn validate_search_keyword(keyword: &str) -> Result<()> {
    ensure!(
        (2..=16).contains(&keyword.len()),
        "search keyword `{keyword}` must be 2..=16 characters"
    );
    ensure!(
        keyword
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_lowercase)
            && keyword
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "search keyword `{keyword}` must match `[a-z][a-z0-9-]*`"
    );
    ensure!(
        !RESERVED_SEARCH_KEYWORDS.contains(&keyword),
        "search keyword `{keyword}` conflicts with a built-in palette command"
    );
    Ok(())
}

/// Resolve a translation key from a manifest's `translations` table with
/// exact-locale -> base-language (`pt-BR` -> `pt`) -> fallback resolution.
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
    if let Some(v) = translations
        .get(&norm)
        .or_else(|| translations.get(locale))
        .and_then(|m| m.get(key))
    {
        return v.as_str();
    }
    if let Some((base, _)) = norm.split_once('-')
        && let Some(v) = translations.get(base).and_then(|m| m.get(key))
    {
        return v.as_str();
    }
    key
}

/// Check that a global `when` expression never references `game.*` or `selected.*`.
pub(crate) fn validate_global_when_expr(field_path: &str, expr: &str) -> Result<()> {
    ensure!(
        !expr
            .chars()
            .any(|c| c.is_control() || has_forbidden_format_char(c)),
        "{field_path}: expression contains forbidden control/format characters"
    );
    let lower = expr.to_ascii_lowercase();
    for forbidden in ["game.", "selected."] {
        if lower.contains(forbidden) {
            bail!(
                "{field_path}: global `when` expression must not read `{forbidden}*` fields (use global extension data only)"
            );
        }
    }
    Ok(())
}

struct Sink<'a>(&'a mut Vec<ExtDiagnostic>);

impl Sink<'_> {
    fn push(
        &mut self,
        severity: ExtDiagnosticSeverity,
        field_path: impl Into<String>,
        code: &str,
        message: impl Into<String>,
        suggestion: &str,
    ) {
        self.0.push(ExtDiagnostic {
            severity,
            field_path: field_path.into(),
            file: "extension.json".to_owned(),
            code: code.to_owned(),
            message: message.into(),
            suggestion: suggestion.to_owned(),
        });
    }
    fn err(&mut self, path: impl Into<String>, code: &str, msg: impl Into<String>, fix: &str) {
        self.push(ExtDiagnosticSeverity::Error, path, code, msg, fix);
    }
    fn warn(&mut self, path: impl Into<String>, code: &str, msg: impl Into<String>, fix: &str) {
        self.push(ExtDiagnosticSeverity::Warning, path, code, msg, fix);
    }
}

/// Run extended manifest contribution checks and static bundle cross-checks.
pub(super) fn lint_manifest_and_bundle(
    raw_manifest: &Value,
    bundle_src: Option<&str>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    let mut out = Sink(diagnostics);
    if let Some(c) = raw_manifest.get("contributes").and_then(Value::as_object) {
        lint_keybindings(c.get("keybindings"), &mut out);
        lint_search_providers(c.get("search"), &mut out);
        lint_moments(c.get("moments"), raw_manifest, &mut out);
        lint_library_and_when(c, &mut out);
    }
    if let Some(t) = raw_manifest.get("translations") {
        lint_translations(t, raw_manifest, &mut out);
    }
    if let Some(src) = bundle_src {
        lint_bundle_usage(raw_manifest, src, &mut out);
    }
}

fn lint_keybindings(val: Option<&Value>, out: &mut Sink<'_>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    if arr.len() > MAX_KEYBINDINGS {
        out.err(
            "contributes.keybindings",
            "too_many_keybindings",
            format!(
                "keybindings has {} entries, exceeding limit of {MAX_KEYBINDINGS}",
                arr.len()
            ),
            "Keep at most 16 declarative keybindings per extension.",
        );
    }
    let mut seen = BTreeSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let path = format!("contributes.keybindings[{idx}]");
        if let Some(keys) = item
            .get("key")
            .or_else(|| item.get("keys"))
            .and_then(Value::as_str)
        {
            match normalize_keybinding(keys) {
                Ok(norm) if !seen.insert(norm.clone()) => out.err(
                    &path,
                    "duplicate_keybinding",
                    format!("duplicate keybinding `{norm}`"),
                    "Use a unique shortcut per command.",
                ),
                Ok(_) => {}
                Err(e) => out.err(
                    &path,
                    "invalid_keybinding",
                    format!("{e:#}"),
                    "Use ctrl/alt with optional shift and a-z, 0-9, or f1-f12, avoiding reserved shortcuts.",
                ),
            }
        }
        if let Some(when) = item.get("when").and_then(Value::as_str)
            && let Err(e) = validate_global_when_expr(&path, when)
        {
            out.err(
                &path,
                "invalid_global_when",
                format!("{e:#}"),
                "Reference only global extension data keys in keybinding `when` expressions.",
            );
        }
    }
}

fn lint_search_providers(val: Option<&Value>, out: &mut Sink<'_>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    if arr.len() > MAX_SEARCH_PROVIDERS {
        out.err(
            "contributes.search",
            "too_many_search_providers",
            format!(
                "search has {} providers, exceeding limit of {MAX_SEARCH_PROVIDERS}",
                arr.len()
            ),
            "Declare at most 8 palette search keywords.",
        );
    }
    let mut seen = BTreeSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let path = format!("contributes.search[{idx}]");
        let Some(kw) = item.get("keyword").and_then(Value::as_str) else {
            out.err(
                &path,
                "missing_search_keyword",
                "search provider is missing `keyword`",
                "Provide a lowercase keyword matching [a-z][a-z0-9-]* (2..=16 chars).",
            );
            continue;
        };
        if let Err(e) = validate_search_keyword(kw) {
            out.err(
                &path,
                "invalid_search_keyword",
                format!("{e:#}"),
                "Choose a 2..=16 char lowercase keyword that does not conflict with built-in palette commands.",
            );
        } else if !seen.insert(kw.to_owned()) {
            out.err(
                &path,
                "duplicate_search_keyword",
                format!("duplicate search keyword `{kw}`"),
                "Each search provider must have a unique keyword.",
            );
        }
    }
}

fn lint_moments(val: Option<&Value>, raw_manifest: &Value, out: &mut Sink<'_>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    let option_ids: BTreeSet<&str> = raw_manifest
        .pointer("/options/fields")
        .and_then(Value::as_array)
        .map(|f| {
            f.iter()
                .filter_map(|x| x.get("id").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let mut seen_pairs = BTreeSet::new();
    for (idx, m) in arr.iter().enumerate() {
        let path = format!("contributes.moments[{idx}]");
        let on = m.get("on").and_then(Value::as_str).unwrap_or_default();
        if !matches!(on, "boot" | "bigpicture_enter") {
            out.err(
                &path,
                "invalid_moment_trigger",
                format!("moment `on` must be `boot` or `bigpicture_enter`, got `{on}`"),
                "Use `boot` or `bigpicture_enter`.",
            );
        }
        let modes: Vec<&str> = m
            .get("modes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| vec!["desktop"]);
        for mode in modes {
            if !seen_pairs.insert((on.to_owned(), mode.to_owned())) {
                out.err(
                    &path,
                    "duplicate_moment",
                    format!("duplicate moment for ({on}, {mode})"),
                    "Declare at most one moment per (trigger, mode) pair.",
                );
            }
        }
        if let Some(setting) = m
            .get("when_setting")
            .or_else(|| m.get("whenSetting"))
            .and_then(Value::as_str)
            && !option_ids.contains(setting)
        {
            out.err(
                &path,
                "unknown_moment_setting",
                format!("moment `when_setting` `{setting}` is not declared in options.fields"),
                "Declare the boolean setting in `options.fields` so zero-cost preflight can check it.",
            );
        }
    }
}

fn lint_library_and_when(c: &serde_json::Map<String, Value>, out: &mut Sink<'_>) {
    for (key, cap, code, fix) in [
        (
            "collections",
            MAX_LIBRARY_VIEWS,
            "too_many_library_views",
            "Declare at most 16 items.",
        ),
        (
            "filters",
            MAX_LIBRARY_VIEWS,
            "too_many_library_views",
            "Declare at most 16 items.",
        ),
        (
            "sorts",
            MAX_LIBRARY_VIEWS,
            "too_many_library_views",
            "Declare at most 16 items.",
        ),
        (
            "game_fields",
            MAX_GAME_FIELDS,
            "too_many_game_fields",
            "Keep at most 8 game_fields shared across quick_facts and details.",
        ),
    ] {
        if let Some(arr) = c.get(key).and_then(Value::as_array)
            && arr.len() > cap
        {
            out.err(
                format!("contributes.{key}"),
                code,
                format!("{key} has {} items, exceeding limit of {cap}", arr.len()),
                fix,
            );
        }
    }
    for key in ["collections", "filters", "sorts", "hide", "nav_tabs"] {
        for (idx, item) in c
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(when) = item.get("when").and_then(Value::as_str) {
                let path = format!("contributes.{key}[{idx}].when");
                if let Err(e) = validate_global_when_expr(&path, when) {
                    out.err(
                        path,
                        "invalid_global_when",
                        format!("{e:#}"),
                        "Global contribution `when` expressions cannot read game.* fields.",
                    );
                }
            }
        }
    }
}

fn lint_translations(val: &Value, raw_manifest: &Value, out: &mut Sink<'_>) {
    let Some(langs) = val.as_object() else {
        out.err(
            "translations",
            "invalid_translations",
            "translations must be an object mapping locale codes to key/value tables",
            "Use {\"pt-BR\": {\"key\": \"Texto\"}}.",
        );
        return;
    };
    if langs.len() > MAX_TRANSLATION_LANGS {
        out.err(
            "translations",
            "too_many_translation_langs",
            format!(
                "translations has {} languages, exceeding {MAX_TRANSLATION_LANGS}",
                langs.len()
            ),
            "Keep at most 16 translation tables per manifest.",
        );
    }
    let mut cloned = raw_manifest.clone();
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
                    "translations.{lang} has {} entries, exceeding {MAX_TRANSLATION_ENTRIES}",
                    entries.len()
                ),
                "Keep at most 400 translation strings per language.",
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
                    format!("translation `{k}` exceeds 240 chars or contains control/bidi chars"),
                    "Use clean single-line text up to 240 characters.",
                );
            }
            if !body.contains(&format!("\"{k}\"")) {
                out.warn(
                    format!("translations.{lang}.{k}"),
                    "unused_translation_key",
                    format!("translation key `{k}` is not referenced elsewhere in extension.json"),
                    "Remove unused translation keys or reference them in manifest labels.",
                );
            }
        }
    }
}

fn lint_bundle_usage(raw_manifest: &Value, bundle_src: &str, out: &mut Sink<'_>) {
    for ev in raw_manifest
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if ev.ends_with(".*") {
            continue;
        }
        let found = bundle_src.contains(ev)
            || (ev == "ui.surface" && bundle_src.contains("onSurface"))
            || (ev == "ui.action" && bundle_src.contains("onCommand"));
        if !found {
            out.warn(
                "events",
                "missing_handler",
                format!("declared event `{ev}` was not found in the entry bundle"),
                "Register a handler with irori.registerHook(...) or remove the unused event.",
            );
        }
    }
    let Some(perms) = raw_manifest.get("permissions").and_then(Value::as_object) else {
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
        if active && !markers.iter().any(|m| bundle_src.contains(m)) {
            out.warn(
                format!("permissions.{perm}"),
                "unused_permission",
                format!(
                    "permission `{perm}` is declared but no matching call was found in the bundle"
                ),
                "Remove unused permissions so users see a minimal consent prompt.",
            );
        }
    }
}
