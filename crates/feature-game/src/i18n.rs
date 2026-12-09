//! Interface text of the game page and its workflows (`game.` keys), plus
//! translated labels for core enums whose own labels are English-only.

use std::sync::Once;

use gpui_kit::SharedString;
use irori_core::{InstallPlatform, StatusKind};
use irori_ui::i18n::{Catalogs, t, t_args};

/// Catalogs of this crate, one per language in `irori_ui::i18n::LANGUAGES`.
pub static CATALOGS: Catalogs = &[
    (
        "en",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/en.json.zst")),
    ),
    (
        "cs",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/cs.json.zst")),
    ),
    (
        "de",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/de.json.zst")),
    ),
    (
        "es",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/es.json.zst")),
    ),
    (
        "fr",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/fr.json.zst")),
    ),
    (
        "it",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/it.json.zst")),
    ),
    (
        "nl",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/nl.json.zst")),
    ),
    (
        "pl",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pl.json.zst")),
    ),
    (
        "pt",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt.json.zst")),
    ),
    (
        "pt_BR",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/pt_BR.json.zst")),
    ),
    (
        "ro",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ro.json.zst")),
    ),
    (
        "sv",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/sv.json.zst")),
    ),
    (
        "tr",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/tr.json.zst")),
    ),
    (
        "ru",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ru.json.zst")),
    ),
    (
        "uk",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/uk.json.zst")),
    ),
    (
        "ja",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ja.json.zst")),
    ),
    (
        "ko",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/ko.json.zst")),
    ),
    (
        "zh_Hans",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hans.json.zst")),
    ),
    (
        "zh_Hant",
        include_bytes!(concat!(env!("OUT_DIR"), "/locales/zh_Hant.json.zst")),
    ),
];

static REGISTER: Once = Once::new();

/// Register [`CATALOGS`] with `irori_ui::i18n`. Runs once however often it
/// is called.
pub(crate) fn register() {
    REGISTER.call_once(|| irori_ui::i18n::register(CATALOGS));
}

/// Present-progressive label of a live status ("Installing", "Verifying"…).
pub(crate) fn status_label(kind: StatusKind) -> SharedString {
    t(match kind {
        StatusKind::Installing => "game.status.installing",
        StatusKind::Importing => "game.status.importing",
        StatusKind::Updating => "game.status.updating",
        StatusKind::Launching => "game.status.launching",
        StatusKind::Playing => "game.status.playing",
        StatusKind::Uninstalling => "game.status.uninstalling",
        StatusKind::Repairing => "game.status.repairing",
        StatusKind::Moving => "game.status.moving",
        StatusKind::Queued => "game.status.queued",
        StatusKind::SyncingSaves => "game.status.syncing_saves",
        StatusKind::Redist => "game.status.redist",
        StatusKind::Extracting => "game.status.extracting",
        StatusKind::Winetricks => "game.status.winetricks",
        StatusKind::Done => "game.status.done",
        StatusKind::Canceled => "game.status.canceled",
        StatusKind::Error => "game.status.error",
    })
}

/// Name of an install platform (operating systems keep their names).
pub(crate) fn platform_label(platform: InstallPlatform) -> SharedString {
    match platform {
        InstallPlatform::Browser => t("game.platform.browser"),
        p => SharedString::from(p.label()),
    }
}

/// Total play time for the stats: "Not played yet" before the first session
/// and "< 1 min" once played for less than a whole minute.
pub(crate) fn playtime_label(minutes: u64, played: bool) -> SharedString {
    match (minutes, played) {
        (0, false) => t("game.info.not_played"),
        (0, true) => t("game.duration.under_minute"),
        _ => format_playtime(minutes),
    }
}

/// Playtime such as "2 h 5 min" or "1,234 h".
pub(crate) fn format_playtime(minutes: u64) -> SharedString {
    irori_ui::i18n::format_playtime_keys(
        minutes,
        "game.duration.minutes",
        "game.duration.hours",
        "game.duration.hours_minutes",
    )
}

/// "{store} is not available" for a store without a backend.
pub(crate) fn store_unavailable(runner: irori_core::Runner) -> anyhow::Error {
    anyhow::anyhow!(t_args(
        "game.error.store_unavailable",
        &[("store", runner.store_name())]
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::path::Path;

    use irori_ui::i18n::LANGUAGES;
    use regex::Regex;

    use super::*;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        irori_ui::i18n::decode_catalog(raw)
            .unwrap_or_else(|e| panic!("{code}.json does not parse: {e}"))
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = Regex::new(r"\{([a-z_]+)\}").expect("regex");
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn every_language_has_a_catalog() {
        let codes: Vec<&str> = CATALOGS.iter().map(|(c, _)| *c).collect();
        let expected: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        assert_eq!(codes, expected);
    }

    #[test]
    fn catalogs_parse_and_match_english() {
        let en = parse("en", CATALOGS[0].1);
        assert!(!en.is_empty());
        for key in en.keys() {
            assert!(
                key.starts_with("game."),
                "{key} is outside the game namespace"
            );
        }
        for (code, json) in CATALOGS.iter() {
            let catalog = parse(code, json);
            let extra: Vec<&String> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(extra.is_empty(), "{code} has unknown keys: {extra:?}");
            for (key, text) in &catalog {
                assert!(!text.trim().is_empty(), "{code}: {key} is empty");
                assert_eq!(
                    placeholders(text),
                    placeholders(&en[key]),
                    "{code}: placeholders of {key}"
                );
            }
        }
    }

    fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn keys_used_in_sources_exist() {
        let en = parse("en", CATALOGS[0].1);
        // Translation calls with a literal key, and keys kept in tables (two
        // or more segments after `game.`, so file names like "game.log" don't
        // match).
        let call = Regex::new(r#"\bt(?:_args)?\(\s*"([^"]+)""#).expect("regex");
        let table = Regex::new(r#""(game\.[a-z0-9_]+\.[a-z0-9_.]+)""#).expect("regex");
        let mut files = Vec::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut used = BTreeSet::new();
        for file in &files {
            let text = std::fs::read_to_string(file).expect("read source");
            for c in call.captures_iter(&text).chain(table.captures_iter(&text)) {
                used.insert((c[1].to_string(), file.display().to_string()));
            }
        }
        assert!(used.len() > 100, "the scan found too few keys");
        let missing: Vec<_> = used.iter().filter(|(k, _)| !en.contains_key(k)).collect();
        assert!(missing.is_empty(), "keys missing from en.json: {missing:?}");
    }

    #[test]
    fn enum_labels_and_durations() {
        register();
        assert_eq!(status_label(StatusKind::Repairing), "Verifying");
        assert_eq!(platform_label(InstallPlatform::Linux), "Linux");
        assert_eq!(platform_label(InstallPlatform::Browser), "Browser");
        assert_eq!(format_playtime(5), "5 min");
        assert_eq!(format_playtime(120), "2 h");
        assert_eq!(format_playtime(125), "2 h 5 min");
        assert_eq!(format_playtime(999 * 60), "999 h");
        assert_eq!(format_playtime(1_000 * 60), "1,000 h");
        assert_eq!(format_playtime(1_234 * 60), "1,234 h");
        assert_eq!(format_playtime(1_234 * 60 + 5), "1,234 h 5 min");
    }
}
