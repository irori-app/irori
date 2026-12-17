//! The library's translation catalogs (`library.` keys) and the labels it
//! gives to values owned by other crates (statuses, sort orders, playtime).

use std::sync::Once;

use irori_core::StatusKind;
use irori_services::{LibrarySort, ScoreProvider};
use irori_ui::i18n::{Catalogs, t, t_args};

/// One key-split catalog per interface language, English first.
pub static CATALOGS: Catalogs = irori_ui::i18n::WORKSPACE_CATALOGS.scoped("library.");

/// Hand [`CATALOGS`] to the translation registry, once per process.
pub(crate) fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| irori_ui::i18n::register(CATALOGS));
}

/// Label of a game's live status ("Installing", "Verifying"…).
pub(crate) fn status_label(kind: StatusKind) -> String {
    let key = match kind {
        StatusKind::Installing => "library.status.installing",
        StatusKind::Importing => "library.status.importing",
        StatusKind::Updating => "library.status.updating",
        StatusKind::Launching => "library.status.launching",
        StatusKind::Playing => "library.status.playing",
        StatusKind::Uninstalling => "library.status.uninstalling",
        StatusKind::Repairing => "library.status.verifying",
        StatusKind::Moving => "library.status.moving",
        StatusKind::Queued => "library.status.queued",
        StatusKind::SyncingSaves => "library.status.syncing_saves",
        StatusKind::Redist => "library.status.redist",
        StatusKind::Extracting => "library.status.extracting",
        StatusKind::Winetricks => "library.status.winetricks",
        StatusKind::Done => "library.status.done",
        StatusKind::Canceled => "library.status.canceled",
        StatusKind::Error => "library.status.error",
    };
    t(key).to_string()
}

/// "Queued · #2": a waiting download with its place in line, or plain
/// "Queued" when it has none (a paused download that is the queue's own).
pub(crate) fn queued_label(place: Option<usize>) -> String {
    match place {
        Some(place) => t_args("library.status.queued_at", &[("place", &place.to_string())]),
        None => t("library.status.queued"),
    }
    .to_string()
}

/// Name of a sort order.
pub(crate) fn sort_label(sort: LibrarySort) -> String {
    let key = match sort {
        LibrarySort::Title => "library.sort.title",
        LibrarySort::LastPlayed => "library.sort.last_played",
        LibrarySort::Playtime => "library.sort.playtime",
        LibrarySort::InstallSize => "library.sort.install_size",
        LibrarySort::InstalledFirst => "library.sort.installed_first",
        LibrarySort::ReleaseDate => "library.sort.release_date",
        LibrarySort::DateAdded => "library.sort.date_added",
        LibrarySort::Score => "library.sort.score",
        LibrarySort::TimesPlayed => "library.sort.times_played",
        LibrarySort::Rating => "library.sort.rating",
        LibrarySort::RecentActivity => "library.sort.recent_activity",
    };
    t(key).to_string()
}

/// Name of a review score provider (`Any` translated, brand names untouched).
pub(crate) fn score_provider_label(provider: ScoreProvider) -> String {
    match provider {
        ScoreProvider::Default => t("library.sort.score_provider.any").to_string(),
        other => other.brand_name().to_string(),
    }
}

/// Name of a sort order, naming the active review score provider when set.
pub(crate) fn sort_summary_label(sort: LibrarySort, provider: ScoreProvider) -> String {
    if sort == LibrarySort::Score && !provider.is_default() {
        t_args(
            "library.sort.score_with_provider",
            &[("provider", provider.brand_name())],
        )
        .to_string()
    } else {
        sort_label(sort)
    }
}

/// "45 min", "2 h", "2 h 5 min", "1,234 h".
pub(crate) fn playtime(minutes: u64) -> String {
    irori_ui::i18n::format_playtime_keys(
        minutes,
        "library.playtime.minutes",
        "library.playtime.hours",
        "library.playtime.hours_minutes",
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::path::Path;

    use irori_ui::i18n::LANGUAGES;

    use super::CATALOGS;

    fn parse(code: &str, raw: &[u8]) -> HashMap<String, String> {
        CATALOGS
            .decode_locale(raw)
            .unwrap_or_else(|e| panic!("{code}.json is invalid: {e}"))
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = regex::Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn every_catalog_parses() {
        for &(code, raw) in CATALOGS.locales {
            let catalog = parse(code, raw);
            assert!(!catalog.is_empty(), "{code}.json is empty");
            for (key, value) in &catalog {
                assert!(
                    key.starts_with("library."),
                    "{code}: {key} is outside library."
                );
                assert!(!value.trim().is_empty(), "{code}: {key} is blank");
            }
        }
    }

    #[test]
    fn every_language_matches_english() {
        let en = CATALOGS.decode("en").expect("en catalog");
        for lang in LANGUAGES {
            let Some(&(_, raw)) = CATALOGS.locales.iter().find(|(c, _)| *c == lang.code) else {
                panic!("no library catalog for {}", lang.code);
            };
            let catalog = parse(lang.code, raw);
            let extra: Vec<_> = catalog.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(extra.is_empty(), "{}: extra keys {extra:?}", lang.code);
            for (key, text) in &catalog {
                assert_eq!(
                    placeholders(text),
                    placeholders(&en[key]),
                    "{}: placeholders of {key}",
                    lang.code
                );
            }
        }
        assert_eq!(CATALOGS.locales.len(), LANGUAGES.len());
    }

    fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn every_used_key_exists() {
        let en = CATALOGS.decode("en").expect("en catalog");
        // Every `library.` literal: arguments of `t`/`t_args` and keys chosen
        // in a `match` before being translated.
        let re = regex::Regex::new(r#""(library\.[a-z0-9_.]+)""#).expect("regex");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        sources(&manifest.join("src"), &mut files);
        sources(&manifest.join("../ui/src"), &mut files);
        let mut used = BTreeSet::new();
        for file in files {
            let src = std::fs::read_to_string(&file).expect("read source");
            for cap in re.captures_iter(&src) {
                assert!(
                    en.contains_key(&cap[1]),
                    "{} uses unknown key {}",
                    file.display(),
                    &cap[1]
                );
                used.insert(cap[1].to_string());
            }
        }
        assert!(
            used.len() > 100,
            "only {} keys found; is the pattern stale?",
            used.len()
        );
        let mut unused: Vec<&String> = en.keys().filter(|k| !used.contains(*k)).collect();
        unused.sort();
        assert!(
            unused.is_empty(),
            "keys in library en.json never referenced in sources: {unused:?}"
        );
    }

    #[test]
    fn playtime_formats_thousands_separators_for_large_hours() {
        super::register();
        assert_eq!(super::playtime(45), "45 min");
        assert_eq!(super::playtime(120), "2 h");
        assert_eq!(super::playtime(125), "2 h 5 min");
        assert_eq!(super::playtime(999 * 60), "999 h");
        assert_eq!(super::playtime(1_000 * 60), "1,000 h");
        assert_eq!(super::playtime(1_234 * 60), "1,234 h");
        assert_eq!(super::playtime(1_234 * 60 + 5), "1,234 h 5 min");
        assert_eq!(super::playtime(12_345 * 60 + 30), "12,345 h 30 min");
    }
}
