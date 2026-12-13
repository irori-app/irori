//! Pure-Rust RPCS3 local trophy parser:
//!
//! * `TROPCONF.SFM`: XML trophy definitions (`<npcommid>`, `<title-name>`,
//!   `<trophy id="..." hidden="..." ttype="...">` with `<name>` and `<detail>`).
//! * `TROPUSR.DAT`: big-endian PS3/RPCS3 binary user progress file (magic
//!   `0x818F54AD`, table type `6` unlock states and RTC microsecond timestamps).
//! * `TROP*.PNG`: local trophy icons in the same `NPWR*` trophy folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{Achievement, AchievementSource};
use quick_xml::Reader;
use quick_xml::events::Event;

use super::{
    EmulatorTrophySet, MAX_TROPHY_FILE_BYTES, TrophyGrade, find_child_ci, find_trophy_icon,
    normalize_title, ps_timestamp_to_rfc3339, read_psf_string,
};

const TROPUSR_MAGIC: u32 = 0x818F_54AD;
const TROPUSR_HEADER_LEN: usize = 48;
const TROPUSR_TABLE_DESC_LEN: usize = 32;
const TROPUSR_ENTRY_HEADER_LEN: usize = 16;
const TROPUSR_TYPE_TIMESTAMPS: u32 = 6;
const MAX_TABLES: usize = 64;
const MAX_ENTRIES_PER_TABLE: usize = 2048;

/// One trophy definition parsed from `TROPCONF.SFM`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrophyDef {
    pub id: u32,
    pub hidden: bool,
    pub grade: TrophyGrade,
    pub name: String,
    pub detail: String,
}

/// Parsed contents of `TROPCONF.SFM`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TropConf {
    pub np_comm_id: String,
    pub title_name: String,
    pub trophies: Vec<TrophyDef>,
}

/// One trophy's unlock state parsed from `TROPUSR.DAT` (table type 6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TropUsrUnlock {
    pub unlocked: bool,
    /// Raw PS3 RTC microsecond timestamp (or Unix seconds), `0` if unknown.
    pub timestamp: u64,
}

/// Parse a `TROPCONF.SFM` file (tolerating an optional binary prefix before `<?xml` / `<`).
pub fn parse_tropconf(bytes: &[u8]) -> Result<TropConf> {
    if bytes.len() as u64 > MAX_TROPHY_FILE_BYTES {
        bail!("TROPCONF.SFM exceeds maximum size");
    }
    let start = bytes
        .iter()
        .position(|&b| b == b'<')
        .context("TROPCONF.SFM contains no XML content")?;
    let xml_slice = bytes.get(start..).context("TROPCONF.SFM XML slice")?;
    let mut reader = Reader::from_reader(xml_slice);
    reader.config_mut().trim_text(false);

    let mut out = TropConf::default();
    let mut buf = Vec::with_capacity(2048);
    let mut in_trophy: Option<TrophyDef> = None;
    let mut field: Option<Field> = None;
    let mut text = String::new();

    #[derive(Clone, Copy)]
    enum Field {
        NpCommId,
        TitleName,
        TrophyName,
        TrophyDetail,
    }

    loop {
        buf.clear();
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = e.local_name().as_ref().to_ascii_lowercase();
                if in_trophy.is_none() && tag == "trophy" {
                    let mut id = None;
                    let mut hidden = false;
                    let mut grade = TrophyGrade::Bronze;
                    for attr in e.attributes().flatten() {
                        let key = attr.key.local_name().as_ref().to_ascii_lowercase();
                        let val = attr
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .unwrap_or_default();
                        match key.as_str() {
                            "id" => id = val.trim().parse::<u32>().ok(),
                            "hidden" => {
                                hidden = matches!(
                                    val.trim().to_ascii_lowercase().as_str(),
                                    "yes" | "true" | "1"
                                );
                            }
                            "ttype" | "type" => {
                                if let Some(g) = TrophyGrade::parse(&val) {
                                    grade = g;
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(id) = id {
                        in_trophy = Some(TrophyDef {
                            id,
                            hidden,
                            grade,
                            name: String::new(),
                            detail: String::new(),
                        });
                    }
                } else {
                    field = match (in_trophy.is_some(), tag.as_str()) {
                        (false, "npcommid") => Some(Field::NpCommId),
                        (false, "title-name") => Some(Field::TitleName),
                        (true, "name") => Some(Field::TrophyName),
                        (true, "detail") => Some(Field::TrophyDetail),
                        _ => None,
                    };
                    if field.is_some() {
                        text.clear();
                    }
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
                        Field::NpCommId if out.np_comm_id.is_empty() => out.np_comm_id = trimmed,
                        Field::TitleName if out.title_name.is_empty() => out.title_name = trimmed,
                        Field::TrophyName => {
                            if let Some(t) = in_trophy.as_mut() {
                                t.name = trimmed;
                            }
                        }
                        Field::TrophyDetail => {
                            if let Some(t) = in_trophy.as_mut() {
                                t.detail = trimmed;
                            }
                        }
                        _ => {}
                    }
                    text.clear();
                }
                if tag == "trophy"
                    && let Some(t) = in_trophy.take()
                {
                    out.trophies.push(t);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => bail!("malformed TROPCONF.SFM XML: {e}"),
            _ => {}
        }
    }
    Ok(out)
}

/// Parse an RPCS3/PS3 binary `TROPUSR.DAT` file and return unlock state keyed by
/// trophy ID.
pub fn parse_tropusr(bytes: &[u8]) -> Result<HashMap<u32, TropUsrUnlock>> {
    if bytes.len() < TROPUSR_HEADER_LEN {
        bail!("TROPUSR.DAT header truncated");
    }
    if bytes.len() as u64 > MAX_TROPHY_FILE_BYTES {
        bail!("TROPUSR.DAT exceeds maximum size");
    }
    let magic = be32(bytes, 0)?;
    if magic != TROPUSR_MAGIC {
        bail!("invalid TROPUSR.DAT magic 0x{magic:08x}");
    }
    let tables_count = be32(bytes, 16)? as usize;
    if tables_count > MAX_TABLES {
        bail!("TROPUSR.DAT table count {tables_count} out of bounds");
    }

    let mut unlocks = HashMap::new();
    for t in 0..tables_count {
        let desc_at = TROPUSR_HEADER_LEN + t * TROPUSR_TABLE_DESC_LEN;
        if desc_at + TROPUSR_TABLE_DESC_LEN > bytes.len() {
            bail!("TROPUSR.DAT table descriptor {t} truncated");
        }
        let entry_type = be32(bytes, desc_at)?;
        let entry_size = be32(bytes, desc_at + 4)? as usize;
        let entry_count = be32(bytes, desc_at + 12)? as usize;
        let offset = be64(bytes, desc_at + 16)? as usize;

        if entry_type != TROPUSR_TYPE_TIMESTAMPS {
            continue;
        }
        if entry_count > MAX_ENTRIES_PER_TABLE {
            bail!("TROPUSR.DAT entry count {entry_count} out of bounds");
        }
        if entry_size < 32 {
            continue;
        }
        // In RPCS3 `TROPUSRTableHeader`, `entry_size` is the payload size (80 bytes)
        // and each record on disk is `16-byte header + entry_size`. Support both
        // `16 + entry_size` and pre-included `entry_size` strides cleanly.
        let stride = if offset
            .checked_add(TROPUSR_ENTRY_HEADER_LEN + entry_size)
            .is_some_and(|end| end <= bytes.len())
            && (entry_count < 2
                || be32(bytes, offset + TROPUSR_ENTRY_HEADER_LEN + entry_size)
                    .is_ok_and(|next_ty| next_ty == TROPUSR_TYPE_TIMESTAMPS))
        {
            TROPUSR_ENTRY_HEADER_LEN + entry_size
        } else {
            entry_size
        };

        for i in 0..entry_count {
            let rec_at = offset
                .checked_add(i.saturating_mul(stride))
                .context("TROPUSR.DAT entry offset overflow")?;
            let payload_at = rec_at + TROPUSR_ENTRY_HEADER_LEN;
            if payload_at + 32 > bytes.len() {
                break;
            }
            if be32(bytes, rec_at)? != TROPUSR_TYPE_TIMESTAMPS {
                continue;
            }
            let trophy_id = be32(bytes, payload_at)?;
            let state = be32(bytes, payload_at + 4)?;
            let ts1 = be64(bytes, payload_at + 16)?;
            let ts2 = be64(bytes, payload_at + 24)?;
            let unlocked = state != 0;
            let timestamp = if ts1 > 0 { ts1 } else { ts2 };
            unlocks.insert(
                trophy_id,
                TropUsrUnlock {
                    unlocked,
                    timestamp,
                },
            );
        }
    }
    Ok(unlocks)
}

/// Load a complete RPCS3 trophy directory (containing `TROPCONF.SFM`, optional
/// `TROPUSR.DAT`, and optional `TROP*.PNG` icons).
pub fn load_trophy_dir(dir: &Path) -> Result<EmulatorTrophySet> {
    let conf_path = find_child_ci(dir, "TROPCONF.SFM")
        .with_context(|| format!("no TROPCONF.SFM in {}", dir.display()))?;
    let conf_bytes =
        std::fs::read(&conf_path).with_context(|| format!("reading {}", conf_path.display()))?;
    let conf = parse_tropconf(&conf_bytes)?;

    let usr_path = find_child_ci(dir, "TROPUSR.DAT").unwrap_or_else(|| dir.join("TROPUSR.DAT"));
    let unlocks = if usr_path.is_file() {
        match std::fs::read(&usr_path).and_then(|b| {
            parse_tropusr(&b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }) {
            Ok(map) => map,
            Err(e) => {
                tracing::debug!("reading {}: {e}", usr_path.display());
                HashMap::new()
            }
        }
    } else {
        HashMap::new()
    };

    let achievements = conf
        .trophies
        .iter()
        .map(|t| {
            let icon = find_trophy_icon(&[dir], t.id);
            let unlocked_at = unlocks.get(&t.id).and_then(|u| {
                if !u.unlocked {
                    return None;
                }
                Some(ps_timestamp_to_rfc3339(u.timestamp).unwrap_or_default())
            });
            let id = format!("{:03}", t.id);
            Achievement {
                id: id.clone(),
                key: id,
                visible: !t.hidden,
                name: t.name.clone(),
                description: t.detail.clone(),
                image_unlocked: icon.clone(),
                image_locked: icon,
                rarity_label: t.grade.label().to_string(),
                unlocked_at,
                points: t.grade.points(),
                source: Some(AchievementSource::Psn),
                ..Default::default()
            }
        })
        .collect();

    Ok(EmulatorTrophySet {
        title_id: conf.np_comm_id,
        title_name: conf.title_name,
        achievements,
        watch_files: vec![usr_path],
    })
}

/// Discover an RPCS3 trophy directory matching a PS3 game path and/or title.
pub fn discover(
    game_path: &Path,
    title: &str,
    trophy_roots: &[PathBuf],
) -> Option<EmulatorTrophySet> {
    if trophy_roots.is_empty() {
        return None;
    }
    let (np_comm_id, psf_title) = inspect_ps3_game(game_path);

    // 1. Direct NP communication ID match (`NPWRxxxxx_00`).
    if let Some(ref npid) = np_comm_id {
        for root in trophy_roots {
            let direct = root.join(npid);
            if direct.is_dir()
                && let Ok(set) = load_trophy_dir(&direct)
                && !set.achievements.is_empty()
            {
                return Some(set);
            }
        }
    }

    // 2. Match by normalized title against `TROPCONF.SFM`'s `<title-name>`.
    let mut target_titles = Vec::new();
    for t in [psf_title.as_deref(), Some(title)].into_iter().flatten() {
        let norm = normalize_title(t);
        if !norm.is_empty() && !target_titles.contains(&norm) {
            target_titles.push(norm);
        }
    }
    if target_titles.is_empty() {
        return None;
    }

    for root in trophy_roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()))
            .map(|e| e.path())
            .collect();
        dirs.sort();
        for dir in dirs {
            let Ok(set) = load_trophy_dir(&dir) else {
                continue;
            };
            if set.achievements.is_empty() {
                continue;
            }
            let norm_set = normalize_title(&set.title_name);
            if !norm_set.is_empty() && target_titles.iter().any(|t| t == &norm_set) {
                return Some(set);
            }
        }
    }
    None
}

/// Inspect a PS3 game folder (or `PS3_GAME/USRDIR/EBOOT.BIN` path) for a bundled
/// `TROPDIR/NPWR*` communication ID and `PARAM.SFO` `TITLE`.
fn inspect_ps3_game(game_path: &Path) -> (Option<String>, Option<String>) {
    let ps3_game_dir = locate_ps3_game_dir(game_path);
    let Some(ps3_dir) = ps3_game_dir else {
        return (None, None);
    };
    let psf_title = find_child_ci(&ps3_dir, "PARAM.SFO").and_then(|p| read_psf_string(&p, "TITLE"));
    let tropdir = ps3_dir.join("TROPDIR");
    let np_comm_id = std::fs::read_dir(&tropdir).ok().and_then(|entries| {
        entries.flatten().find_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (e.file_type().is_ok_and(|t| t.is_dir())
                && name.to_ascii_uppercase().starts_with("NPWR"))
            .then_some(name)
        })
    });
    (np_comm_id, psf_title)
}

fn locate_ps3_game_dir(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        let nested = path.join("PS3_GAME");
        if nested.is_dir() {
            return Some(nested);
        }
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("PS3_GAME"))
        {
            return Some(path.to_path_buf());
        }
    }
    for anc in path.ancestors().take(4) {
        if anc
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("PS3_GAME"))
        {
            return Some(anc.to_path_buf());
        }
    }
    None
}

fn be32(buf: &[u8], at: usize) -> Result<u32> {
    let bytes: [u8; 4] = buf
        .get(at..at + 4)
        .with_context(|| format!("short TROPUSR.DAT u32 at {at}"))?
        .try_into()
        .context("4-byte u32")?;
    Ok(u32::from_be_bytes(bytes))
}

fn be64(buf: &[u8], at: usize) -> Result<u64> {
    let bytes: [u8; 8] = buf
        .get(at..at + 8)
        .with_context(|| format!("short TROPUSR.DAT u64 at {at}"))?
        .try_into()
        .context("8-byte u64")?;
    Ok(u64::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulators::PS_RTC_TO_UNIX_MICROS;

    fn build_tropusr(entries: &[(u32, bool, u64)]) -> Vec<u8> {
        let entry_payload_len = 80usize;
        let record_len = TROPUSR_ENTRY_HEADER_LEN + entry_payload_len;
        let table_offset = TROPUSR_HEADER_LEN + TROPUSR_TABLE_DESC_LEN;
        let total_len = table_offset + entries.len() * record_len;
        let mut buf = vec![0u8; total_len];

        // Header
        buf[0..4].copy_from_slice(&TROPUSR_MAGIC.to_be_bytes());
        buf[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        buf[8..16].copy_from_slice(&(total_len as u64).to_be_bytes());
        buf[16..20].copy_from_slice(&1u32.to_be_bytes()); // 1 table

        // Table descriptor (type 6 = timestamps)
        let d = TROPUSR_HEADER_LEN;
        buf[d..d + 4].copy_from_slice(&TROPUSR_TYPE_TIMESTAMPS.to_be_bytes());
        buf[d + 4..d + 8].copy_from_slice(&(entry_payload_len as u32).to_be_bytes());
        buf[d + 12..d + 16].copy_from_slice(&(entries.len() as u32).to_be_bytes());
        buf[d + 16..d + 24].copy_from_slice(&(table_offset as u64).to_be_bytes());

        for (i, &(id, unlocked, ts)) in entries.iter().enumerate() {
            let rec = table_offset + i * record_len;
            buf[rec..rec + 4].copy_from_slice(&TROPUSR_TYPE_TIMESTAMPS.to_be_bytes());
            buf[rec + 4..rec + 8].copy_from_slice(&(entry_payload_len as u32).to_be_bytes());
            buf[rec + 8..rec + 12].copy_from_slice(&(i as u32).to_be_bytes());
            let p = rec + TROPUSR_ENTRY_HEADER_LEN;
            buf[p..p + 4].copy_from_slice(&id.to_be_bytes());
            buf[p + 4..p + 8].copy_from_slice(&(u32::from(unlocked)).to_be_bytes());
            buf[p + 16..p + 24].copy_from_slice(&ts.to_be_bytes());
            buf[p + 24..p + 32].copy_from_slice(&ts.to_be_bytes());
        }
        buf
    }

    #[test]
    fn parses_rpcs3_tropconf_tropusr_and_discovers_by_npcommid_and_title() {
        let dir = tempfile::tempdir().unwrap();
        let trophy_root = dir.path().join("rpcs3/dev_hdd0/home/00000001/trophy");
        let np_dir = trophy_root.join("NPWR00123_00");
        std::fs::create_dir_all(&np_dir).unwrap();

        let sfm = r#"<?xml version="1.0" encoding="utf-8"?>
<trophyconf version="1.1">
  <npcommid>NPWR00123_00</npcommid>
  <title-name>Demon's Souls</title-name>
  <trophy id="000" hidden="no" ttype="P" pid="-1">
    <name>Toughest Soul Trophy</name>
    <detail>All Trophies Obtained</detail>
  </trophy>
  <trophy id="001" hidden="yes" ttype="G" pid="000">
    <name>Old King's Trophy</name>
    <detail>Conqueror of Old King Doran &amp; Boletaria</detail>
  </trophy>
</trophyconf>"#;
        std::fs::write(np_dir.join("TROPCONF.SFM"), sfm).unwrap();
        std::fs::write(np_dir.join("TROP001.PNG"), b"\x89PNG").unwrap();

        let unlock_unix = 1_700_000_000u64;
        let ps3_rtc = PS_RTC_TO_UNIX_MICROS + unlock_unix * 1_000_000;
        let usr = build_tropusr(&[(0, false, 0), (1, true, ps3_rtc)]);
        std::fs::write(np_dir.join("TROPUSR.DAT"), usr).unwrap();

        // Direct load
        let set = load_trophy_dir(&np_dir).unwrap();
        assert_eq!(set.title_id, "NPWR00123_00");
        assert_eq!(set.title_name, "Demon's Souls");
        assert_eq!(set.achievements.len(), 2);
        assert_eq!(set.watch_files, vec![np_dir.join("TROPUSR.DAT")]);

        assert_eq!(set.achievements[0].id, "000");
        assert!(set.achievements[0].visible);
        assert_eq!(set.achievements[0].points, 300);
        assert_eq!(set.achievements[0].rarity_label, "Platinum");
        assert!(!set.achievements[0].is_unlocked());
        assert_eq!(set.achievements[0].source, Some(AchievementSource::Psn));

        assert_eq!(set.achievements[1].id, "001");
        assert!(!set.achievements[1].visible);
        assert_eq!(set.achievements[1].points, 90);
        assert_eq!(
            set.achievements[1].description,
            "Conqueror of Old King Doran & Boletaria"
        );
        assert_eq!(
            set.achievements[1].unlocked_at.as_deref(),
            irori_core::util::rfc3339_from_unix(unlock_unix as i64).as_deref()
        );
        assert!(set.achievements[1].image_unlocked.ends_with("TROP001.PNG"));

        // Discovery by PS3_GAME/TROPDIR/NPWR00123_00
        let game_dir = dir.path().join("games/DemonsSouls");
        std::fs::create_dir_all(game_dir.join("PS3_GAME/TROPDIR/NPWR00123_00")).unwrap();
        let eboot = game_dir.join("PS3_GAME/USRDIR/EBOOT.BIN");
        std::fs::create_dir_all(eboot.parent().unwrap()).unwrap();
        std::fs::write(&eboot, b"").unwrap();
        let found = discover(&eboot, "Unrelated Name", std::slice::from_ref(&trophy_root)).unwrap();
        assert_eq!(found.title_id, "NPWR00123_00");

        // Discovery by normalized title fallback
        let other_path = dir.path().join("games/demons.iso");
        let by_title = discover(
            &other_path,
            "Demons Souls",
            std::slice::from_ref(&trophy_root),
        )
        .unwrap();
        assert_eq!(by_title.achievements.len(), 2);
    }

    #[test]
    fn rejects_invalid_tropusr_magic() {
        assert!(parse_tropusr(&[0u8; 64]).is_err());
        assert!(parse_tropusr(&[0u8; 8]).is_err());
    }
}
