//! Static linter and manifest contribution validator for `irori ext check`.
//!
//! Validates keybindings, palette search keywords, manifest translations,
//! startup/Big Screen moments, global `when` expressions, and cross-checks
//! declared hooks/permissions against the JS/TS bundle.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use serde_json::Value;

use super::validate::{ExtDiagnostic, ExtDiagnosticSeverity};
use crate::ui_slot::surface::has_forbidden_format_char;

/// Maximum declarative keybindings per extension.
pub const MAX_KEYBINDINGS: usize = 16;
/// Maximum palette search providers per extension.
pub const MAX_SEARCH_PROVIDERS: usize = 8;
/// Maximum languages in manifest `translations`.
pub const MAX_TRANSLATION_LANGS: usize = 16;
/// Maximum entries per language in manifest `translations`.
pub const MAX_TRANSLATION_ENTRIES: usize = 400;
/// Maximum library `collections`, `filters`, or `sorts` per extension.
pub const MAX_LIBRARY_VIEWS: usize = 16;
/// Maximum `game_fields` shared across `quick_facts` and `details` per extension.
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
/// Requires `ctrl` or `alt`, accepts `a-z`, `0-9`, or `f1-f12`, and rejects
/// reserved Irori/text-editing shortcuts.
pub fn normalize_keybinding(raw: &str) -> Result<String> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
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
                ensure!(
                    is_valid_binding_key(other),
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

fn is_valid_binding_key(k: &str) -> bool {
    if k.len() == 1 {
        let b = k.as_bytes()[0];
        return b.is_ascii_lowercase() || b.is_ascii_digit();
    }
    if let Some(num) = k.strip_prefix('f') {
        return num
            .parse::<u8>()
            .ok()
            .is_some_and(|n| (1..=12).contains(&n));
    }
    false
}

/// Validate a palette search provider keyword (`2..=16` chars `[a-z][a-z0-9-]*`,
/// excluding built-in palette verbs).
pub fn validate_search_keyword(keyword: &str) -> Result<()> {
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
/// exact-locale -> base-language (e.g. `pt-BR` -> `pt`) -> fallback resolution.
pub fn resolve_manifest_translation<'a>(
    translations: &'a BTreeMap<String, BTreeMap<String, String>>,
    locale: &str,
    key: &'a str,
) -> &'a str {
    let norm = locale.replace('_', "-");
    if let Some(val) = translations
        .get(&norm)
        .or_else(|| translations.get(locale))
        .and_then(|m| m.get(key))
    {
        return val.as_str();
    }
    if let Some((base, _)) = norm.split_once('-')
        && let Some(val) = translations.get(base).and_then(|m| m.get(key))
    {
        return val.as_str();
    }
    key
}

/// Check that a global `when` expression (used on `collections`, `filters`,
/// `sorts`, `hide`, `nav_tabs`, `keybindings`) never references `game.*` fields.
pub fn validate_global_when_expr(field_path: &str, expr: &str) -> Result<()> {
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

/// Run extended manifest contribution checks and static bundle cross-checks.
pub(super) fn lint_manifest_and_bundle(
    raw_manifest: &Value,
    bundle_src: Option<&str>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    if let Some(contributes) = raw_manifest.get("contributes").and_then(Value::as_object) {
        lint_keybindings(contributes.get("keybindings"), diagnostics);
        lint_search_providers(contributes.get("search"), diagnostics);
        lint_moments(contributes.get("moments"), raw_manifest, diagnostics);
        lint_library_contributions(contributes, diagnostics);
        lint_global_when_entries(contributes, diagnostics);
    }
    if let Some(translations) = raw_manifest.get("translations") {
        lint_translations(translations, raw_manifest, diagnostics);
    }
    if let Some(src) = bundle_src {
        lint_bundle_usage(raw_manifest, src, diagnostics);
    }
}

fn diag(
    severity: ExtDiagnosticSeverity,
    field_path: &str,
    file: &str,
    code: &str,
    message: String,
    suggestion: &str,
) -> ExtDiagnostic {
    ExtDiagnostic {
        severity,
        field_path: field_path.to_owned(),
        file: file.to_owned(),
        suggestion: suggestion.to_owned(),
        code: code.to_owned(),
        message,
    }
}

fn lint_keybindings(val: Option<&Value>, diagnostics: &mut Vec<ExtDiagnostic>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    if arr.len() > MAX_KEYBINDINGS {
        diagnostics.push(diag(
            ExtDiagnosticSeverity::Error,
            "contributes.keybindings",
            "extension.json",
            "too_many_keybindings",
            format!(
                "keybindings has {} entries, exceeding limit of {MAX_KEYBINDINGS}",
                arr.len()
            ),
            "Keep at most 16 declarative keybindings per extension.",
        ));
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
                Ok(norm) => {
                    if !seen.insert(norm.clone()) {
                        diagnostics.push(diag(
                            ExtDiagnosticSeverity::Error,
                            &path,
                            "extension.json",
                            "duplicate_keybinding",
                            format!("duplicate keybinding `{norm}`"),
                            "Use a unique shortcut per command.",
                        ));
                    }
                }
                Err(e) => diagnostics.push(diag(
                    ExtDiagnosticSeverity::Error,
                    &path,
                    "extension.json",
                    "invalid_keybinding",
                    format!("{e:#}"),
                    "Use ctrl/alt with optional shift and a-z, 0-9, or f1-f12, avoiding reserved shortcuts.",
                )),
            }
        }
        if let Some(when) = item.get("when").and_then(Value::as_str)
            && let Err(e) = validate_global_when_expr(&path, when)
        {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "invalid_global_when",
                format!("{e:#}"),
                "Reference only global extension data keys in keybinding `when` expressions.",
            ));
        }
    }
}

fn lint_search_providers(val: Option<&Value>, diagnostics: &mut Vec<ExtDiagnostic>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    if arr.len() > MAX_SEARCH_PROVIDERS {
        diagnostics.push(diag(
            ExtDiagnosticSeverity::Error,
            "contributes.search",
            "extension.json",
            "too_many_search_providers",
            format!(
                "search has {} providers, exceeding limit of {MAX_SEARCH_PROVIDERS}",
                arr.len()
            ),
            "Declare at most 8 palette search keywords.",
        ));
    }
    let mut seen = BTreeSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let path = format!("contributes.search[{idx}]");
        let Some(kw) = item.get("keyword").and_then(Value::as_str) else {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "missing_search_keyword",
                "search provider is missing `keyword`".into(),
                "Provide a lowercase keyword matching [a-z][a-z0-9-]* (2..=16 chars).",
            ));
            continue;
        };
        if let Err(e) = validate_search_keyword(kw) {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "invalid_search_keyword",
                format!("{e:#}"),
                "Choose a 2..=16 char lowercase keyword that does not conflict with built-in palette commands.",
            ));
        } else if !seen.insert(kw.to_owned()) {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "duplicate_search_keyword",
                format!("duplicate search keyword `{kw}`"),
                "Each search provider must have a unique keyword.",
            ));
        }
    }
}

fn lint_moments(val: Option<&Value>, raw_manifest: &Value, diagnostics: &mut Vec<ExtDiagnostic>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return;
    };
    let option_ids: BTreeSet<&str> = raw_manifest
        .pointer("/options/fields")
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| f.get("id").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();

    let mut seen_pairs = BTreeSet::new();
    for (idx, m) in arr.iter().enumerate() {
        let path = format!("contributes.moments[{idx}]");
        let on = m.get("on").and_then(Value::as_str).unwrap_or_default();
        if !matches!(on, "boot" | "bigpicture_enter") {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "invalid_moment_trigger",
                format!("moment `on` must be `boot` or `bigpicture_enter`, got `{on}`"),
                "Use `boot` or `bigpicture_enter`.",
            ));
        }
        let modes: Vec<&str> = m
            .get("modes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| vec!["desktop"]);
        for mode in modes {
            if !seen_pairs.insert((on.to_owned(), mode.to_owned())) {
                diagnostics.push(diag(
                    ExtDiagnosticSeverity::Error,
                    &path,
                    "extension.json",
                    "duplicate_moment",
                    format!("duplicate moment for ({on}, {mode})"),
                    "Declare at most one moment per (trigger, mode) pair.",
                ));
            }
        }
        if let Some(setting) = m
            .get("when_setting")
            .or_else(|| m.get("whenSetting"))
            .and_then(Value::as_str)
            && !option_ids.contains(setting)
        {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &path,
                "extension.json",
                "unknown_moment_setting",
                format!("moment `when_setting` `{setting}` is not declared in options.fields"),
                "Declare the boolean setting in `options.fields` so zero-cost preflight can check it.",
            ));
        }
    }
}

fn lint_library_contributions(
    contributes: &serde_json::Map<String, Value>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    for key in ["collections", "filters", "sorts"] {
        if let Some(arr) = contributes.get(key).and_then(Value::as_array)
            && arr.len() > MAX_LIBRARY_VIEWS
        {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &format!("contributes.{key}"),
                "extension.json",
                "too_many_library_views",
                format!(
                    "{key} has {} items, exceeding limit of {MAX_LIBRARY_VIEWS}",
                    arr.len()
                ),
                "Declare at most 16 items.",
            ));
        }
    }
    if let Some(fields) = contributes.get("game_fields").and_then(Value::as_array)
        && fields.len() > MAX_GAME_FIELDS
    {
        diagnostics.push(diag(
            ExtDiagnosticSeverity::Error,
            "contributes.game_fields",
            "extension.json",
            "too_many_game_fields",
            format!(
                "game_fields has {} items, exceeding limit of {MAX_GAME_FIELDS}",
                fields.len()
            ),
            "Keep at most 8 game_fields shared across quick_facts and details.",
        ));
    }
}

fn lint_global_when_entries(
    contributes: &serde_json::Map<String, Value>,
    diagnostics: &mut Vec<ExtDiagnostic>,
) {
    for key in ["collections", "filters", "sorts", "hide", "nav_tabs"] {
        let Some(arr) = contributes.get(key).and_then(Value::as_array) else {
            continue;
        };
        for (idx, item) in arr.iter().enumerate() {
            if let Some(when) = item.get("when").and_then(Value::as_str) {
                let path = format!("contributes.{key}[{idx}].when");
                if let Err(e) = validate_global_when_expr(&path, when) {
                    diagnostics.push(diag(
                        ExtDiagnosticSeverity::Error,
                        &path,
                        "extension.json",
                        "invalid_global_when",
                        format!("{e:#}"),
                        "Global contribution `when` expressions cannot read game.* fields.",
                    ));
                }
            }
        }
    }
}

fn lint_translations(val: &Value, raw_manifest: &Value, diagnostics: &mut Vec<ExtDiagnostic>) {
    let Some(langs) = val.as_object() else {
        diagnostics.push(diag(
            ExtDiagnosticSeverity::Error,
            "translations",
            "extension.json",
            "invalid_translations",
            "translations must be an object mapping locale codes to key/value tables".into(),
            "Use {\"pt-BR\": {\"key\": \"Texto\"}}.",
        ));
        return;
    };
    if langs.len() > MAX_TRANSLATION_LANGS {
        diagnostics.push(diag(
            ExtDiagnosticSeverity::Error,
            "translations",
            "extension.json",
            "too_many_translation_langs",
            format!(
                "translations has {} languages, exceeding {MAX_TRANSLATION_LANGS}",
                langs.len()
            ),
            "Keep at most 16 translation tables per manifest.",
        ));
    }
    let manifest_without_translations = {
        let mut cloned = raw_manifest.clone();
        if let Some(obj) = cloned.as_object_mut() {
            obj.remove("translations");
        }
        serde_json::to_string(&cloned).unwrap_or_default()
    };
    for (lang, table) in langs {
        let Some(entries) = table.as_object() else {
            continue;
        };
        if entries.len() > MAX_TRANSLATION_ENTRIES {
            diagnostics.push(diag(
                ExtDiagnosticSeverity::Error,
                &format!("translations.{lang}"),
                "extension.json",
                "too_many_translation_entries",
                format!(
                    "translations.{lang} has {} entries, exceeding {MAX_TRANSLATION_ENTRIES}",
                    entries.len()
                ),
                "Keep at most 400 translation strings per language.",
            ));
        }
        for (k, v) in entries {
            if let Some(s) = v.as_str()
                && (s.chars().count() > 240
                    || s.chars()
                        .any(|c| c.is_control() || has_forbidden_format_char(c)))
            {
                diagnostics.push(diag(
                    ExtDiagnosticSeverity::Error,
                    &format!("translations.{lang}.{k}"),
                    "extension.json",
                    "invalid_translation_value",
                    format!("translation `{k}` exceeds 240 chars or contains control/bidi chars"),
                    "Use clean single-line text up to 240 characters.",
                ));
            }
            if !manifest_without_translations.contains(&format!("\"{k}\"")) {
                diagnostics.push(diag(
                    ExtDiagnosticSeverity::Warning,
                    &format!("translations.{lang}.{k}"),
                    "extension.json",
                    "unused_translation_key",
                    format!("translation key `{k}` is not referenced elsewhere in extension.json"),
                    "Remove unused translation keys or reference them in manifest labels.",
                ));
            }
        }
    }
}

fn lint_bundle_usage(raw_manifest: &Value, bundle_src: &str, diagnostics: &mut Vec<ExtDiagnostic>) {
    if let Some(events) = raw_manifest.get("events").and_then(Value::as_array) {
        for ev in events.iter().filter_map(Value::as_str) {
            if ev.ends_with(".*") {
                continue;
            }
            let mentioned = bundle_src.contains(ev)
                || (ev == "ui.surface" && bundle_src.contains("onSurface"))
                || (ev == "ui.action" && bundle_src.contains("onCommand"));
            if !mentioned {
                diagnostics.push(diag(
                    ExtDiagnosticSeverity::Warning,
                    "events",
                    "extension.json",
                    "missing_handler",
                    format!("declared event `{ev}` was not found in the entry bundle"),
                    "Register a handler with irori.registerHook(...) or remove the unused event.",
                ));
            }
        }
    }
    if let Some(perms) = raw_manifest.get("permissions").and_then(Value::as_object) {
        let checks: &[(&str, &[&str])] = &[
            ("kv", &["host.kv.", "irori.kv.", "storage."]),
            (
                "secrets",
                &["host.secrets.", "irori.secrets.", "getSecret", "get_secret"],
            ),
            ("hosts", &["host.http.", "irori.http.", "https://", "http"]),
            ("fs_read_roots", &["host.fs.", "irori.fs."]),
        ];
        for &(perm, markers) in checks {
            let active = perms.get(perm).is_some_and(|v| {
                v.as_bool() == Some(true) || v.as_array().is_some_and(|a| !a.is_empty())
            });
            if active && !markers.iter().any(|m| bundle_src.contains(m)) {
                diagnostics.push(diag(
                    ExtDiagnosticSeverity::Warning,
                    &format!("permissions.{perm}"),
                    "extension.json",
                    "unused_permission",
                    format!("permission `{perm}` is declared but no matching call was found in the bundle"),
                    "Remove unused permissions so users see a minimal consent prompt.",
                ));
            }
        }
    }
}
