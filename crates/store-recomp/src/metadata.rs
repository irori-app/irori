//! Rich metadata mapping from `CatalogEntry` and cached GitHub releases into
//! Irori's `GameInfo` and `ExtraInfo` models.

use irori_core::{CriticScore, ExtraInfo, GameMode, InstallPlatform, game_mode};
use irori_recomp_api::CatalogEntry;

use crate::catalog::ParsedRelease;

pub(crate) fn clean_opt(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn push_unique_ci(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if !trimmed.is_empty() && !out.iter().any(|g| g.eq_ignore_ascii_case(trimmed)) {
        out.push(trimmed.to_owned());
    }
}

/// Genres for library filtering and the Game Page (`about.genres`, falling back
/// to the port's single `genre` field).
pub fn entry_genres(entry: &CatalogEntry) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(about) = &entry.about {
        for g in &about.genres {
            push_unique_ci(&mut out, g);
        }
    }
    if out.is_empty()
        && let Some(genre) = &entry.genre
    {
        for part in genre.split([',', '/']) {
            push_unique_ci(&mut out, part);
        }
    }
    out
}

/// Normalized [`GameMode`] list mapped from `about.modes`.
pub fn entry_game_modes(entry: &CatalogEntry) -> Vec<GameMode> {
    let Some(about) = &entry.about else {
        return Vec::new();
    };
    let mut modes = Vec::new();
    for raw in &about.modes {
        let folded: String = raw
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .flat_map(char::to_lowercase)
            .collect();
        match folded.as_str() {
            "singleplayer" | "single" | "solo" => modes.push(GameMode::Single),
            "cooperative" | "coop" => modes.push(GameMode::Coop),
            "splitscreen" | "sharedscreen" | "local" | "couch" => modes.push(GameMode::Local),
            "multiplayer" | "battleroyale" | "online" | "lan" => modes.push(GameMode::Online),
            s if s.contains("massivelymultiplayer") || s == "mmo" || s == "mmorpg" => {
                modes.push(GameMode::Mmo);
            }
            _ => {
                if let Some(found) = GameMode::from_search(raw)
                    && found.len() == 1
                {
                    modes.extend(found);
                }
            }
        }
    }
    game_mode::normalized(modes)
}

/// Critic rating (1..=100) from `about.rating`.
pub fn entry_rating(entry: &CatalogEntry) -> Option<u8> {
    entry
        .about
        .as_ref()?
        .rating
        .filter(|&r| (1..=100).contains(&r))
        .map(|r| r as u8)
}

/// Original game release date (`about.released`), falling back to port release date.
pub fn entry_release_date(entry: &CatalogEntry) -> Option<String> {
    entry
        .about
        .as_ref()
        .and_then(|a| clean_opt(&a.released))
        .or_else(|| clean_opt(&entry.released))
}

/// Primary developer (`about.developer`), falling back to port author.
pub fn entry_developer(entry: &CatalogEntry) -> Option<String> {
    entry
        .about
        .as_ref()
        .and_then(|a| clean_opt(&a.developer))
        .or_else(|| clean_opt(&entry.author))
}

/// Original publisher (`about.publisher`).
pub fn entry_publisher(entry: &CatalogEntry) -> Option<String> {
    entry.about.as_ref().and_then(|a| clean_opt(&a.publisher))
}

/// Additional searchable titles (original game title and series name).
pub fn entry_alt_titles(title: &str, entry: &CatalogEntry) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |raw: Option<&str>| {
        let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        if !trimmed.eq_ignore_ascii_case(title.trim())
            && !out.iter().any(|t: &String| t.eq_ignore_ascii_case(trimmed))
        {
            out.push(trimmed.to_owned());
        }
    };
    push_unique(entry.game.as_deref());
    if let Some(about) = &entry.about {
        push_unique(about.series.as_deref());
    }
    out
}

/// Port tags deduplicated against `genres`.
pub fn entry_tags(entry: &CatalogEntry, genres: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for tag in &entry.tags {
        let trimmed = tag.trim();
        if trimmed.is_empty()
            || genres.iter().any(|g| g.eq_ignore_ascii_case(trimmed))
            || out.iter().any(|t: &String| t.eq_ignore_ascii_case(trimmed))
        {
            continue;
        }
        out.push(trimmed.to_owned());
    }
    out
}

/// All platforms offered by `entry`, ensuring `installed` is always included.
pub fn entry_platforms(
    entry: &CatalogEntry,
    installed: Option<InstallPlatform>,
) -> Vec<InstallPlatform> {
    let mut platforms = Vec::new();
    for (sys, plat) in [
        ("linux", InstallPlatform::Linux),
        ("macos", InstallPlatform::Mac),
        ("windows", InstallPlatform::Windows),
    ] {
        if entry.supports_system(sys) {
            platforms.push(plat);
        }
    }
    if let Some(plat) = installed
        && !platforms.contains(&plat)
    {
        platforms.push(plat);
    }
    platforms
}

/// Build rich Markdown for the Game Page `About` tab from `CatalogEntry`.
pub fn build_extra_description(entry: &CatalogEntry) -> Option<String> {
    let mut sections: Vec<String> = Vec::new();

    let blurb = clean_opt(&entry.blurb);
    let desc = clean_opt(&entry.description);
    let adds = clean_opt(&entry.adds);

    let mut overview_parts: Vec<String> = Vec::new();
    match (blurb, desc) {
        (Some(b), Some(d)) => {
            let b_lower = b.to_ascii_lowercase();
            let d_lower = d.to_ascii_lowercase();
            if d_lower.contains(&b_lower) {
                overview_parts.push(d);
            } else if b_lower.contains(&d_lower) {
                overview_parts.push(b);
            } else {
                overview_parts.push(b);
                overview_parts.push(d);
            }
        }
        (Some(b), None) => overview_parts.push(b),
        (None, Some(d)) => overview_parts.push(d),
        (None, None) => {}
    }

    if let Some(extra_adds) = adds {
        let already = overview_parts.iter().any(|p| {
            p.to_ascii_lowercase()
                .contains(&extra_adds.to_ascii_lowercase())
        });
        if !already {
            overview_parts.push(extra_adds);
        }
    }

    if !overview_parts.is_empty() {
        sections.push(overview_parts.join("\n\n"));
    }

    let features: Vec<&str> = entry
        .features
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !features.is_empty() {
        let mut block = String::from("### Port features\n");
        for feat in features {
            block.push_str("\n- ");
            block.push_str(feat);
        }
        sections.push(block);
    }

    if let Some(summary) = entry.about.as_ref().and_then(|a| clean_opt(&a.summary)) {
        let duplicate = sections.iter().any(|s| {
            s.to_ascii_lowercase()
                .contains(&summary.to_ascii_lowercase())
        });
        if !duplicate {
            let heading = match clean_opt(&entry.game) {
                Some(game) => format!("### About {game}"),
                None => "### Original game".to_owned(),
            };
            sections.push(format!("{heading}\n\n{summary}"));
        }
    }

    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

/// Build [`ExtraInfo`] from a catalog entry and optional cached GitHub release.
pub fn build_extra_info(entry: &CatalogEntry, release: Option<&ParsedRelease>) -> ExtraInfo {
    let mut developers = Vec::new();
    for dev in [entry_developer(entry), clean_opt(&entry.author)] {
        if let Some(d) = dev
            && !developers
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&d))
        {
            developers.push(d);
        }
    }

    let changelog = release.and_then(|rel| {
        let body = rel.body.as_deref()?;
        clean_release_notes(rel.name.as_deref(), &rel.tag_name, body)
    });

    ExtraInfo {
        description: build_extra_description(entry),
        short_description: entry.best_blurb().map(str::to_owned),
        release_date: entry_release_date(entry),
        store_url: entry.repo_url(),
        changelog,
        genres: entry_genres(entry),
        game_modes: entry_game_modes(entry),
        developers,
        score: entry_rating(entry).and_then(|r| CriticScore::new("IGDB", f64::from(r))),
        ..Default::default()
    }
}

/// Sanitize GitHub release Markdown so `<picture>` download-badge blocks and
/// `<details>` wrappers render cleanly in Irori's Markdown `Changelog` tab.
pub fn clean_release_notes(title: Option<&str>, tag: &str, raw_body: &str) -> Option<String> {
    let normalized = raw_body.replace("\r\n", "\n").replace('\r', "\n");
    let no_pictures = strip_tag_block_ci(&normalized, "picture");
    let no_sources = strip_single_tag_ci(&no_pictures, "source");
    let no_imgs = strip_single_tag_ci(&no_sources, "img");
    let no_empty_links = strip_empty_anchors_ci(&no_imgs);
    let no_details = strip_wrapper_tags_ci(&no_empty_links, &["details", "summary"]);
    let pruned = drop_empty_download_sections(&no_details);
    let collapsed = collapse_blank_lines(&pruned);
    let body = collapsed.trim();
    if body.is_empty() {
        return None;
    }

    let heading_text = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(tag.trim());
    if heading_text.is_empty() {
        return Some(body.to_owned());
    }
    let first_line = body.lines().next().unwrap_or("").trim();
    let already_titled = first_line.starts_with('#')
        && (first_line
            .to_ascii_lowercase()
            .contains(&heading_text.to_ascii_lowercase())
            || (!tag.trim().is_empty()
                && first_line
                    .to_ascii_lowercase()
                    .contains(&tag.trim().to_ascii_lowercase())));
    if already_titled {
        Some(body.to_owned())
    } else {
        Some(format!("## {heading_text}\n\n{body}"))
    }
}

fn find_tag_open_ci(haystack: &str, from: usize, tag: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let tag_bytes = tag.as_bytes();
    let mut i = from;
    while i + 1 + tag_bytes.len() < bytes.len() {
        if bytes[i] == b'<' && bytes[i + 1..i + 1 + tag_bytes.len()].eq_ignore_ascii_case(tag_bytes)
        {
            let next = bytes[i + 1 + tag_bytes.len()];
            if next == b'>' || next == b'/' || next.is_ascii_whitespace() {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn find_tag_close_ci(haystack: &str, from: usize, tag: &str) -> Option<(usize, usize)> {
    let bytes = haystack.as_bytes();
    let tag_bytes = tag.as_bytes();
    let mut i = from;
    while i + 2 + tag_bytes.len() < bytes.len() {
        if bytes[i] == b'<'
            && bytes[i + 1] == b'/'
            && bytes[i + 2..i + 2 + tag_bytes.len()].eq_ignore_ascii_case(tag_bytes)
        {
            let mut j = i + 2 + tag_bytes.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'>' {
                return Some((i, j + 1));
            }
        }
        i += 1;
    }
    None
}

fn strip_tag_block_ci(input: &str, tag: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(start) = find_tag_open_ci(input, pos, tag) {
        out.push_str(input.get(pos..start).unwrap_or_default());
        if let Some((_, close_end)) = find_tag_close_ci(input, start + 1, tag) {
            pos = close_end;
        } else if let Some(gt) = input.get(start..).and_then(|s| s.find('>')) {
            pos = start + gt + 1;
        } else {
            pos = input.len();
            break;
        }
    }
    out.push_str(input.get(pos..).unwrap_or_default());
    out
}

fn strip_single_tag_ci(input: &str, tag: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(start) = find_tag_open_ci(input, pos, tag) {
        out.push_str(input.get(pos..start).unwrap_or_default());
        if let Some(gt) = input.get(start..).and_then(|s| s.find('>')) {
            pos = start + gt + 1;
        } else {
            pos = input.len();
            break;
        }
    }
    out.push_str(input.get(pos..).unwrap_or_default());
    out
}

fn strip_empty_anchors_ci(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(start) = find_tag_open_ci(input, pos, "a") {
        let Some(gt_rel) = input.get(start..).and_then(|s| s.find('>')) else {
            break;
        };
        let content_start = start + gt_rel + 1;
        if let Some((close_start, close_end)) = find_tag_close_ci(input, content_start, "a")
            && input
                .get(content_start..close_start)
                .is_some_and(|s| s.trim().is_empty())
        {
            out.push_str(input.get(pos..start).unwrap_or_default());
            pos = close_end;
            continue;
        }
        out.push_str(input.get(pos..content_start).unwrap_or_default());
        pos = content_start;
    }
    out.push_str(input.get(pos..).unwrap_or_default());
    out
}

fn strip_wrapper_tags_ci(input: &str, tags: &[&str]) -> String {
    let mut current = input.to_owned();
    for tag in tags {
        let no_open = strip_single_tag_ci(&current, tag);
        let mut out = String::with_capacity(no_open.len());
        let mut pos = 0;
        while let Some((start, end)) = find_tag_close_ci(&no_open, pos, tag) {
            out.push_str(no_open.get(pos..start).unwrap_or_default());
            pos = end;
        }
        out.push_str(no_open.get(pos..).unwrap_or_default());
        current = out;
    }
    current
}

fn drop_empty_download_sections(input: &str) -> String {
    let lines: Vec<&str> = input.lines().collect();
    let mut keep = vec![true; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        let heading = trimmed.trim_start_matches('#').trim();
        if trimmed.starts_with('#')
            && (heading.eq_ignore_ascii_case("download")
                || heading.eq_ignore_ascii_case("downloads"))
        {
            let mut j = i + 1;
            let mut has_body = false;
            while j < lines.len() {
                let next = lines[j].trim();
                if next.starts_with('#') {
                    break;
                }
                if !next.is_empty() {
                    has_body = true;
                    break;
                }
                j += 1;
            }
            if !has_body {
                for slot in &mut keep[i..j] {
                    *slot = false;
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    lines
        .into_iter()
        .zip(keep)
        .filter_map(|(line, ok)| ok.then_some(line))
        .collect::<Vec<_>>()
        .join("\n")
}

fn collapse_blank_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut blanks = 0usize;
    for line in input.lines() {
        if line.trim().is_empty() {
            blanks += 1;
            if blanks <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            blanks = 0;
            out.push_str(line.trim_end());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use irori_recomp_api::AboutInfo;

    use super::*;

    #[test]
    fn maps_about_metadata_and_rich_description() {
        let entry = CatalogEntry {
            id: "shipwright".into(),
            name: "Ship of Harkinian".into(),
            game: Some("The Legend of Zelda: Ocarina of Time".into()),
            origin: Some("n64".into()),
            repo: Some("HarbourMasters/Shipwright".into()),
            author: Some("HarbourMasters".into()),
            blurb: Some("Ocarina of Time as a native PC game.".into()),
            description: Some(String::new()),
            features: vec!["Save states".into(), "Custom asset mods".into()],
            tags: vec!["Save States".into(), "Adventure".into(), "Mods".into()],
            about: Some(AboutInfo {
                summary: Some("Classic N64 action-adventure.".into()),
                developer: Some("Nintendo EAD".into()),
                publisher: Some("Nintendo".into()),
                released: Some("1998-11-21".into()),
                genres: vec!["Puzzle".into(), "Adventure".into()],
                modes: vec!["Single player".into(), "Split screen".into()],
                rating: Some(92),
                series: Some("The Legend of Zelda".into()),
                url: Some("https://www.igdb.com/games/oot".into()),
            }),
            ..Default::default()
        };

        let genres = entry_genres(&entry);
        assert_eq!(genres, vec!["Puzzle", "Adventure"]);
        assert_eq!(
            entry_game_modes(&entry),
            vec![GameMode::Single, GameMode::Local]
        );
        assert_eq!(entry_rating(&entry), Some(92));
        assert_eq!(entry_developer(&entry).as_deref(), Some("Nintendo EAD"));
        assert_eq!(entry_publisher(&entry).as_deref(), Some("Nintendo"));
        assert_eq!(entry_release_date(&entry).as_deref(), Some("1998-11-21"));
        assert_eq!(entry_tags(&entry, &genres), vec!["Save States", "Mods"]);
        assert_eq!(
            entry_alt_titles("Ship of Harkinian", &entry),
            vec![
                "The Legend of Zelda: Ocarina of Time",
                "The Legend of Zelda"
            ]
        );

        let extra = build_extra_info(&entry, None);
        let desc = extra.description.as_deref().unwrap_or("");
        assert!(desc.contains("Ocarina of Time as a native PC game."));
        assert!(desc.contains("### Port features"));
        assert!(desc.contains("- Save states"));
        assert!(desc.contains("### About The Legend of Zelda: Ocarina of Time"));
        assert!(desc.contains("Classic N64 action-adventure."));
        assert_eq!(
            extra.score,
            Some(CriticScore {
                source: "IGDB".into(),
                score: 92,
            })
        );
    }

    #[test]
    fn cleans_github_release_notes_html_badges_and_details() {
        let raw = concat!(
            "# Download\r\n",
            "<a href=\"https://example.com/win.zip\">\r\n",
            "  <picture>\r\n",
            "    <source media=\"(prefers-color-scheme: dark)\" srcset=\"https://example.com/a\">\r\n",
            "    <img alt=\"Windows\" src=\"https://example.com/b\">\r\n",
            "  </picture>\r\n",
            "</a>\r\n\r\n",
            "## Changes\r\n",
            "Quiet patch release.\r\n\r\n",
            "## What's Changed\r\n",
            "<details>\r\n\r\n",
            "* Fix crash\r\n\r\n",
            "</details>\r\n"
        );
        let cleaned = clean_release_notes(Some("Dewey Bravo 9.3.1"), "9.3.1", raw).unwrap();
        assert!(cleaned.starts_with("## Dewey Bravo 9.3.1\n\n## Changes"));
        assert!(!cleaned.contains("# Download"));
        assert!(!cleaned.contains("<picture"));
        assert!(!cleaned.contains("<details"));
        assert!(cleaned.contains("* Fix crash"));
    }
}
