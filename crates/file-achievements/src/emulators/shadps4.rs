//! Pure-Rust shadPS4 local trophy parser for both legacy
//! `user/game_data/<CUSA>/trophy/trophy00/Xml/TROP.XML` (or `trophy00.xml`)
//! and modern `home/<user>/trophy/NPWR*_00.XML` trophy XML files, plus local
//! `TROP*.PNG` icon lookup.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Achievement, AchievementSource};
use quick_xml::Reader;
use quick_xml::events::Event;

use super::{
    EmulatorTrophySet, MAX_TROPHY_FILE_BYTES, TrophyGrade, find_child_ci, find_trophy_icon,
    normalize_title, ps_timestamp_to_rfc3339, read_psf_string,
};

#[derive(Debug, Clone)]
struct RawTrophy {
    id: u32,
    hidden: bool,
    grade: TrophyGrade,
    unlocked: bool,
    timestamp: Option<String>,
    name: String,
    detail: String,
}

/// Parse a shadPS4 trophy XML file (`trophy00.xml`, `TROP.XML`, or
/// `NPWR*_00.XML`) and resolve local `TROP*.PNG` icons in `icon_dirs`.
pub fn parse_xml(bytes: &[u8], xml_path: &Path, icon_dirs: &[&Path]) -> Result<EmulatorTrophySet> {
    if bytes.len() as u64 > MAX_TROPHY_FILE_BYTES {
        bail!("shadPS4 trophy XML exceeds maximum size");
    }
    let start = bytes
        .iter()
        .position(|&b| b == b'<')
        .context("shadPS4 trophy XML contains no markup")?;
    let xml_slice = bytes.get(start..).context("shadPS4 XML slice")?;
    let mut reader = Reader::from_reader(xml_slice);
    reader.config_mut().trim_text(false);

    let mut title_id = String::new();
    let mut title_name = String::new();
    let mut raw_trophies = Vec::new();
    let mut buf = Vec::with_capacity(2048);
    let mut current: Option<RawTrophy> = None;
    let mut field: Option<Field> = None;
    let mut text = String::new();

    #[derive(Clone, Copy)]
    enum Field {
        NpCommId,
        TitleName,
        Name,
        Detail,
    }

    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = e.local_name().as_ref().to_ascii_lowercase();
                if current.is_none() && tag == "trophy" {
                    current = parse_trophy_attrs(&e);
                } else {
                    field = match (current.is_some(), tag.as_str()) {
                        (false, "npcommid") => Some(Field::NpCommId),
                        (false, "title-name") => Some(Field::TitleName),
                        (true, "name") => Some(Field::Name),
                        (true, "detail" | "description") => Some(Field::Detail),
                        _ => None,
                    };
                    if field.is_some() {
                        text.clear();
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = e.local_name().as_ref().to_ascii_lowercase();
                if current.is_none()
                    && tag == "trophy"
                    && let Some(t) = parse_trophy_attrs(&e)
                {
                    raw_trophies.push(t);
                }
            }
            Ok(Event::Text(e)) if field.is_some() => {
                text.push_str(&e.xml10_content());
            }
            Ok(Event::CData(e)) if field.is_some() => {
                text.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if field.is_some() => {
                if let Ok(Some(c)) = e.resolve_char_ref() {
                    text.push(c);
                } else if let Some(s) =
                    quick_xml::escape::resolve_predefined_entity(&e.xml10_content())
                {
                    text.push_str(s);
                }
            }
            Ok(Event::End(e)) => {
                let tag = e.local_name().as_ref().to_ascii_lowercase();
                if let Some(f) = field.take() {
                    let trimmed = text.trim().to_string();
                    match f {
                        Field::NpCommId if title_id.is_empty() => title_id = trimmed,
                        Field::TitleName if title_name.is_empty() => title_name = trimmed,
                        Field::Name => {
                            if let Some(t) = current.as_mut() {
                                t.name = trimmed;
                            }
                        }
                        Field::Detail => {
                            if let Some(t) = current.as_mut() {
                                t.detail = trimmed;
                            }
                        }
                        _ => {}
                    }
                    text.clear();
                }
                if tag == "trophy"
                    && let Some(t) = current.take()
                {
                    raw_trophies.push(t);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => bail!("malformed shadPS4 trophy XML: {e}"),
            _ => {}
        }
    }

    let achievements = raw_trophies
        .into_iter()
        .map(|t| {
            let icon = find_trophy_icon(icon_dirs, t.id);
            let id = format!("{:03}", t.id);
            let name = if t.name.is_empty() {
                format!("Trophy {id}")
            } else {
                t.name
            };
            Achievement {
                id: id.clone(),
                key: id,
                visible: !t.hidden,
                name,
                description: t.detail,
                image_unlocked: icon.clone(),
                image_locked: icon,
                rarity_label: t.grade.label().to_string(),
                unlocked_at: t.unlocked.then(|| t.timestamp.unwrap_or_default()),
                points: t.grade.points(),
                source: Some(AchievementSource::Psn),
                ..Default::default()
            }
        })
        .collect();

    Ok(EmulatorTrophySet {
        title_id,
        title_name,
        achievements,
        watch_files: vec![xml_path.to_path_buf()],
    })
}

fn parse_trophy_attrs(e: &quick_xml::events::BytesStart<'_>) -> Option<RawTrophy> {
    let mut id: Option<u32> = None;
    let mut hidden = false;
    let mut grade = TrophyGrade::Bronze;
    let mut unlocked = false;
    let mut timestamp: Option<String> = None;

    for attr in e.attributes().flatten() {
        let key = attr.key.local_name().as_ref().to_ascii_lowercase();
        let val = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .unwrap_or_default();
        let v = val.trim();
        match key.as_str() {
            "id" => id = v.parse::<u32>().ok(),
            "hidden" => {
                hidden = matches!(v.to_ascii_lowercase().as_str(), "yes" | "true" | "1");
            }
            "ttype" | "type" => {
                if let Some(g) = TrophyGrade::parse(v) {
                    grade = g;
                }
            }
            "unlockstate" | "unlocked" => {
                unlocked = matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "1");
            }
            "timestamp" if !v.is_empty() && v != "0" => {
                if let Ok(num) = v.parse::<u64>() {
                    timestamp = ps_timestamp_to_rfc3339(num);
                } else if v.contains('T') {
                    timestamp = Some(v.to_string());
                }
            }
            _ => {}
        }
    }

    Some(RawTrophy {
        id: id?,
        hidden,
        grade,
        unlocked,
        timestamp,
        name: String::new(),
        detail: String::new(),
    })
}

/// Load a shadPS4 trophy XML file from disk, searching its parent and sibling
/// `Icons` directories for `TROP*.PNG` artwork.
pub fn load_xml_file(xml_path: &Path) -> Result<EmulatorTrophySet> {
    let bytes =
        std::fs::read(xml_path).with_context(|| format!("reading {}", xml_path.display()))?;
    let mut icon_dirs_owned = Vec::new();
    if let Some(parent) = xml_path.parent() {
        icon_dirs_owned.push(parent.to_path_buf());
        icon_dirs_owned.push(parent.join("Icons"));
        if let Some(grandparent) = parent.parent() {
            icon_dirs_owned.push(grandparent.join("Icons"));
            icon_dirs_owned.push(grandparent.join("icons"));
        }
    }
    let refs: Vec<&Path> = icon_dirs_owned.iter().map(PathBuf::as_path).collect();
    parse_xml(&bytes, xml_path, &refs)
}

/// Discover a shadPS4 trophy XML matching a PS4 game path (`CUSAxxxxx`) or title.
pub fn discover(
    game_path: &Path,
    title: &str,
    shadps4_user_dirs: &[PathBuf],
) -> Option<EmulatorTrophySet> {
    if shadps4_user_dirs.is_empty() {
        return None;
    }
    let (cusa_id, psf_title) = inspect_ps4_game(game_path);

    // 1. Direct CUSA title-id lookup under `user/game_data/<CUSA>/...`.
    if let Some(ref cusa) = cusa_id {
        for root in shadps4_user_dirs {
            for candidate in cusa_trophy_xml_candidates(root, cusa) {
                if candidate.is_file()
                    && let Ok(mut set) = load_xml_file(&candidate)
                    && !set.achievements.is_empty()
                {
                    if set.title_id.is_empty() {
                        set.title_id = cusa.clone();
                    }
                    return Some(set);
                }
            }
        }
    }

    // 2. Modern `home/*/trophy/*.xml` and fallback scan matched by normalized title.
    let mut targets = Vec::new();
    for t in [psf_title.as_deref(), Some(title)].into_iter().flatten() {
        let norm = normalize_title(t);
        if !norm.is_empty() && !targets.contains(&norm) {
            targets.push(norm);
        }
    }
    if targets.is_empty() {
        return None;
    }

    for root in shadps4_user_dirs {
        for xml in collect_profile_trophy_xmls(root) {
            let Ok(set) = load_xml_file(&xml) else {
                continue;
            };
            if set.achievements.is_empty() {
                continue;
            }
            let norm_set = normalize_title(&set.title_name);
            if !norm_set.is_empty() && targets.iter().any(|t| t == &norm_set) {
                return Some(set);
            }
        }
    }
    None
}

fn cusa_trophy_xml_candidates(root: &Path, cusa: &str) -> Vec<PathBuf> {
    let base = root.join("user").join("game_data").join(cusa);
    let mut out = Vec::new();
    for sub in [
        base.join("trophy/trophy00/Xml"),
        base.join("trophy/trophy00"),
        base.join("TrophyFiles/trophy00/Xml"),
        base.join("TrophyFiles/trophy00"),
    ] {
        for name in ["TROP.XML", "trophy00.xml"] {
            if let Some(found) = find_child_ci(&sub, name) {
                out.push(found);
            }
        }
    }
    out
}

fn collect_profile_trophy_xmls(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let home = root.join("home");
    if let Ok(users) = std::fs::read_dir(&home) {
        for user in users.flatten() {
            let trophy_dir = user.path().join("trophy");
            if let Ok(files) = std::fs::read_dir(&trophy_dir) {
                for entry in files.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                    {
                        out.push(path);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn inspect_ps4_game(game_path: &Path) -> (Option<String>, Option<String>) {
    let game_dir = if game_path.is_dir() {
        Some(game_path)
    } else {
        game_path.parent()
    };
    let sfo = game_dir
        .map(|d| d.join("sce_sys"))
        .and_then(|d| find_child_ci(&d, "param.sfo"));
    let psf_id = sfo.as_deref().and_then(|p| read_psf_string(p, "TITLE_ID"));
    let psf_title = sfo.as_deref().and_then(|p| read_psf_string(p, "TITLE"));
    let cusa = psf_id.or_else(|| extract_cusa_id(game_path));
    (cusa, psf_title)
}

fn extract_cusa_id(path: &Path) -> Option<String> {
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy().to_ascii_uppercase();
        if let Some(idx) = s.find("CUSA")
            && let Some(cand) = s.get(idx..idx + 9)
            && cand
                .get(4..)
                .is_some_and(|d| d.len() == 5 && d.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(cand.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shadps4_trophy00_xml_and_profile_xml_with_icons() {
        let dir = tempfile::tempdir().unwrap();
        let user_root = dir.path().join("shadPS4");

        // Layout 1: user/game_data/CUSA03173/trophy/trophy00/{Xml/trophy00.xml, Icons/TROP000.PNG}
        let xml_dir = user_root.join("user/game_data/CUSA03173/trophy/trophy00/Xml");
        let icons_dir = user_root.join("user/game_data/CUSA03173/trophy/trophy00/Icons");
        std::fs::create_dir_all(&xml_dir).unwrap();
        std::fs::create_dir_all(&icons_dir).unwrap();
        std::fs::write(icons_dir.join("TROP000.PNG"), b"\x89PNG").unwrap();
        let xml_path = xml_dir.join("trophy00.xml");
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<trophyconf version="1.1">
  <npcommid>NPWR05818_00</npcommid>
  <title-name>Bloodborne</title-name>
  <trophy id="000" hidden="false" type="platinum" unlockstate="true" timestamp="1744067152">
    <name>Bloodborne</name>
    <detail>All trophies acquired. Hats off!</detail>
  </trophy>
  <trophy id="001" hidden="true" type="bronze" unlockstate="false">
    <name>Yharnam Sunrise</name>
    <detail>You lived through the hunt.</detail>
  </trophy>
</trophyconf>"#;
        std::fs::write(&xml_path, xml).unwrap();

        let game_eboot = dir.path().join("games/CUSA03173/eboot.bin");
        let found = discover(&game_eboot, "Bloodborne", std::slice::from_ref(&user_root)).unwrap();
        assert_eq!(found.title_id, "NPWR05818_00");
        assert_eq!(found.achievements.len(), 2);
        assert_eq!(found.watch_files, vec![xml_path]);

        assert_eq!(found.achievements[0].id, "000");
        assert!(found.achievements[0].visible);
        assert_eq!(found.achievements[0].points, 300);
        assert_eq!(found.achievements[0].rarity_label, "Platinum");
        assert_eq!(
            found.achievements[0].unlocked_at.as_deref(),
            irori_core::util::rfc3339_from_unix(1_744_067_152).as_deref()
        );
        assert!(
            found.achievements[0]
                .image_unlocked
                .ends_with("TROP000.PNG")
        );
        assert_eq!(found.achievements[0].source, Some(AchievementSource::Psn));

        assert_eq!(found.achievements[1].id, "001");
        assert!(!found.achievements[1].visible);
        assert_eq!(found.achievements[1].points, 15);
        assert!(!found.achievements[1].is_unlocked());

        // Layout 2: modern home/1000/trophy/NPWR99999_00.XML matched by title
        let profile_dir = user_root.join("home/1000/trophy");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let modern_xml = profile_dir.join("NPWR99999_00.XML");
        std::fs::write(
            &modern_xml,
            r#"<trophyconf><npcommid>NPWR99999_00</npcommid><title-name>Gravity Rush 2</title-name>
               <trophy id="005" hidden="no" ttype="S" unlockstate="true" timestamp="1700000000">
                 <name>Sky High</name><detail>Reach the clouds</detail>
               </trophy></trophyconf>"#,
        )
        .unwrap();
        let modern = discover(
            Path::new("/roms/ps4/gravity/eboot.bin"),
            "Gravity Rush 2",
            std::slice::from_ref(&user_root),
        )
        .unwrap();
        assert_eq!(modern.title_id, "NPWR99999_00");
        assert_eq!(modern.achievements.len(), 1);
        assert_eq!(modern.achievements[0].points, 30);
        assert_eq!(modern.watch_files, vec![modern_xml]);
    }
}
