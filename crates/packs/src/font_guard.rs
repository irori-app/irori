//! Font security validator (`read-fonts`) and session memory budget tracker.
//!
//! Enforces pack font safety limits:
//! - Single font file `<= 2 MiB`
//! - At most `2` font faces per pack
//! - Session font budget `<= 16 MiB` with SHA-256 deduplication
//! - Reserved family name blocklist (`Manrope`, `Noto Sans Mono`,
//!   `.SystemUIFont`, `.ZedSans`, `.ZedMono`, etc.)
//! - Signals a restart warning when the session budget is exceeded or a family
//!   name collides with a different font loaded earlier in the session.

use std::collections::HashMap;

use anyhow::{Context as _, Result, bail};
use read_fonts::tables::name::NameId;
use read_fonts::{FileRef, FontRef, TableProvider as _};
use sha2::{Digest as _, Sha256};

/// Maximum size of a single `.ttf` / `.otf` file (2 MiB).
pub const MAX_FONT_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of font faces allowed in one pack.
pub const MAX_FONTS_PER_PACK: usize = 2;
/// Maximum total font bytes loaded across one app session (16 MiB).
pub const MAX_FONT_SESSION_BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// Maximum family name length in characters.
const MAX_FAMILY_NAME_LEN: usize = 128;

/// Built-in and system font family names that packs may never shadow.
pub const RESERVED_FONT_FAMILIES: &[&str] = &[
    "manrope",
    "noto sans mono",
    ".systemuifont",
    ".zedsans",
    ".zedmono",
    ".applesystemuifont",
    "system",
    "system-ui",
    "ui-sans-serif",
    "ui-serif",
    "ui-monospace",
    "sans-serif",
    "serif",
    "monospace",
    "segoe ui",
    "sf pro",
    "sf pro text",
    "sf pro display",
    "sf mono",
];

/// Validated metadata extracted from a single font file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontInfo {
    pub primary_family: String,
    pub family_names: Vec<String>,
    pub sha256_hex: String,
    pub byte_len: usize,
    pub face_count: u32,
}

/// Reason a restart is recommended when registering a font into the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontRestartReason {
    SessionBudgetExceeded {
        used_bytes: usize,
        requested_bytes: usize,
        limit_bytes: usize,
    },
    FamilyNameCollision {
        family: String,
    },
}

/// Outcome of attempting to register a validated font in [`FontSessionBudget`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontBudgetDecision {
    /// Font was newly admitted within the 16 MiB session budget.
    Accepted,
    /// Identical font bytes (same SHA-256) were already loaded; no extra budget charged.
    AlreadyLoaded,
    /// Font was not loaded live; UI should notify that a restart is required.
    RestartRequired(FontRestartReason),
}

/// Returns `true` if `family` matches a reserved system or Irori typeface name.
pub fn is_reserved_font_family(family: &str) -> bool {
    let norm = family.trim().to_ascii_lowercase();
    if norm.is_empty() || norm.starts_with('.') {
        return true;
    }
    RESERVED_FONT_FAMILIES.contains(&norm.as_str())
}

/// Validate a single `.ttf`, `.otf`, or `.ttc` font payload using `read-fonts`.
pub fn validate_font_bytes(bytes: &[u8]) -> Result<FontInfo> {
    if bytes.is_empty() {
        bail!("font file is empty");
    }
    if bytes.len() > MAX_FONT_FILE_BYTES {
        bail!(
            "font file is {} bytes, exceeding maximum of {MAX_FONT_FILE_BYTES} bytes (2 MiB)",
            bytes.len()
        );
    }

    let file_ref = FileRef::new(bytes).context("parse TrueType/OpenType font container")?;
    let face_count: u32 = match &file_ref {
        FileRef::Font(_) => 1,
        FileRef::Collection(col) => col.len(),
    };
    if face_count == 0 || face_count as usize > MAX_FONTS_PER_PACK {
        bail!(
            "font collection contains {face_count} faces, exceeding limit of {MAX_FONTS_PER_PACK}"
        );
    }

    let mut family_names = Vec::new();
    for (idx, face_res) in file_ref.fonts().enumerate() {
        let face = face_res.with_context(|| format!("parse TrueType/OpenType font face #{idx}"))?;
        // Verify core required tables (`head`, `maxp`) are structurally readable.
        let _head = face
            .head()
            .with_context(|| format!("font face #{idx} missing valid `head` table"))?;
        let _maxp = face
            .maxp()
            .with_context(|| format!("font face #{idx} missing valid `maxp` table"))?;
        let extracted = extract_face_family_names(&face)?;
        if extracted.is_empty() {
            bail!("font face #{idx} has no readable family name in its `name` table");
        }
        for name in extracted {
            if name.chars().count() > MAX_FAMILY_NAME_LEN || name.chars().any(char::is_control) {
                bail!("font family name `{name}` is invalid or too long");
            }
            if is_reserved_font_family(&name) {
                bail!("font family name `{name}` is reserved and cannot be overridden by a pack");
            }
            if !family_names.contains(&name) {
                family_names.push(name);
            }
        }
    }

    let Some(primary_family) = family_names.first().cloned() else {
        bail!("font contains no usable family name");
    };

    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let sha256_hex = hex::encode(hasher.finalize());

    Ok(FontInfo {
        primary_family,
        family_names,
        sha256_hex,
        byte_len: bytes.len(),
        face_count,
    })
}

/// Validate all font files belonging to a single pack, enforcing `<= 2` total faces.
pub fn validate_pack_fonts(files: &[&[u8]]) -> Result<Vec<FontInfo>> {
    if files.len() > MAX_FONTS_PER_PACK {
        bail!(
            "pack includes {} font files, exceeding maximum of {MAX_FONTS_PER_PACK} faces per pack",
            files.len()
        );
    }
    let mut total_faces = 0usize;
    let mut infos = Vec::with_capacity(files.len());
    for raw in files {
        let info = validate_font_bytes(raw)?;
        total_faces = total_faces.saturating_add(info.face_count as usize);
        if total_faces > MAX_FONTS_PER_PACK {
            bail!(
                "pack declares {total_faces} font faces, exceeding maximum of {MAX_FONTS_PER_PACK}"
            );
        }
        infos.push(info);
    }
    Ok(infos)
}

fn extract_face_family_names(face: &FontRef<'_>) -> Result<Vec<String>> {
    let table = face.name().context("missing font name table")?;
    let records = table.name_record();
    // Different records may point to the same long string. Bound both the
    // work per record and the total number of aliases kept for collisions.
    if records.len() > 4096 {
        bail!("too many font name records");
    }
    let mut names = Vec::new();
    for id in [
        NameId::TYPOGRAPHIC_FAMILY_NAME,
        NameId::FAMILY_NAME,
        NameId::FULL_NAME,
    ] {
        for rec in records.iter().filter(|r| r.name_id() == id) {
            let Ok(raw) = rec.string(table.string_data()) else {
                continue;
            };
            let value: String = raw.chars().take(MAX_FAMILY_NAME_LEN + 1).collect();
            if value.chars().count() > MAX_FAMILY_NAME_LEN {
                bail!("font family name is too long");
            }
            let name = value.trim();
            if !name.is_empty() && !names.iter().any(|existing| existing == name) {
                if names.len() >= 256 {
                    bail!("too many font family names");
                }
                names.push(name.to_owned());
            }
        }
    }
    Ok(names)
}

/// Tracks font bytes loaded into GPUI during the current process session.
///
/// Deduplicates identical fonts by SHA-256, caps total live font loads at
/// [`MAX_FONT_SESSION_BUDGET_BYTES`] (16 MiB), and flags a restart warning if a
/// trial/pack tries to register a different font under an already-registered
/// family name or exceeds the session budget.
#[derive(Debug, Default, Clone)]
pub struct FontSessionBudget {
    loaded_by_hash: HashMap<String, usize>,
    family_to_hash: HashMap<String, String>,
    total_bytes: usize,
    restart_recommended: bool,
}

impl FontSessionBudget {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn used_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn restart_recommended(&self) -> bool {
        self.restart_recommended
    }

    /// Admit a validated [`FontInfo`] into the session budget.
    pub fn register(&mut self, info: &FontInfo) -> FontBudgetDecision {
        if self.loaded_by_hash.contains_key(&info.sha256_hex) {
            return FontBudgetDecision::AlreadyLoaded;
        }

        for family in &info.family_names {
            let key = family.to_lowercase();
            if let Some(existing_hash) = self.family_to_hash.get(&key)
                && existing_hash != &info.sha256_hex
            {
                self.restart_recommended = true;
                return FontBudgetDecision::RestartRequired(
                    FontRestartReason::FamilyNameCollision {
                        family: family.clone(),
                    },
                );
            }
        }

        let next_total = self.total_bytes.saturating_add(info.byte_len);
        if next_total > MAX_FONT_SESSION_BUDGET_BYTES {
            self.restart_recommended = true;
            return FontBudgetDecision::RestartRequired(FontRestartReason::SessionBudgetExceeded {
                used_bytes: self.total_bytes,
                requested_bytes: info.byte_len,
                limit_bytes: MAX_FONT_SESSION_BUDGET_BYTES,
            });
        }

        self.loaded_by_hash
            .insert(info.sha256_hex.clone(), info.byte_len);
        for family in &info.family_names {
            self.family_to_hash
                .insert(family.to_lowercase(), info.sha256_hex.clone());
        }
        self.total_bytes = next_total;
        FontBudgetDecision::Accepted
    }
}

#[cfg(test)]
pub(crate) mod test_helpers {
    /// Build a minimal valid TrueType font binary parseable by `ttf-parser`
    /// carrying the given ASCII `family_name` in its `name` table.
    pub fn minimal_ttf(family_name: &str) -> Vec<u8> {
        let head = build_head_table();
        let maxp = build_maxp_table();
        let hhea = build_hhea_table();
        let name = build_name_table(family_name);
        let tables: [(&[u8; 4], Vec<u8>); 4] = [
            (b"head", head),
            (b"hhea", hhea),
            (b"maxp", maxp),
            (b"name", name),
        ];
        assemble_sfnt(&tables)
    }

    fn build_head_table() -> Vec<u8> {
        let mut t = vec![0u8; 54];
        // version 1.0
        t[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        // magicNumber 0x5F0F3CF5
        t[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        // unitsPerEm = 1000
        t[18..20].copy_from_slice(&1000u16.to_be_bytes());
        t
    }

    fn build_maxp_table() -> Vec<u8> {
        let mut t = vec![0u8; 6];
        // version 0.5
        t[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
        // numGlyphs = 1
        t[4..6].copy_from_slice(&1u16.to_be_bytes());
        t
    }

    fn build_hhea_table() -> Vec<u8> {
        let mut t = vec![0u8; 36];
        t[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        t[34..36].copy_from_slice(&1u16.to_be_bytes()); // numberOfHMetrics = 1
        t
    }

    fn build_name_table(family: &str) -> Vec<u8> {
        let utf16: Vec<u8> = family
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        let mut t = Vec::new();
        // format = 0, count = 1, stringOffset = 6 + 12 = 18
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&18u16.to_be_bytes());
        // NameRecord: platformID=3 (Windows), encodingID=1 (Unicode BMP), languageID=0x0409,
        // nameID=1 (FAMILY), length, offset=0
        t.extend_from_slice(&3u16.to_be_bytes());
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&0x0409u16.to_be_bytes());
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&(utf16.len() as u16).to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&utf16);
        t
    }

    fn assemble_sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let num_tables = tables.len() as u16;
        let header_len = 12 + tables.len() * 16;
        let mut out = Vec::new();
        // sfntVersion 0x00010000
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&num_tables.to_be_bytes());
        out.extend_from_slice(&64u16.to_be_bytes()); // searchRange
        out.extend_from_slice(&2u16.to_be_bytes()); // entrySelector
        out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift

        let mut offset = header_len;
        for (tag, data) in tables {
            out.extend_from_slice(*tag);
            out.extend_from_slice(&0u32.to_be_bytes()); // checksum
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let padded = (data.len() + 3) & !3;
            offset += padded;
        }
        for (_, data) in tables {
            out.extend_from_slice(data);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::minimal_ttf;
    use super::*;

    #[test]
    fn validates_good_font_and_blocks_reserved_names() {
        let good = minimal_ttf("Ember Sans");
        let info = validate_font_bytes(&good).unwrap();
        assert_eq!(info.primary_family, "Ember Sans");
        assert_eq!(info.face_count, 1);
        assert_eq!(info.sha256_hex.len(), 64);

        for reserved in [
            "Manrope",
            "manrope",
            "Noto Sans Mono",
            ".SystemUIFont",
            ".ZedSans",
            ".ZedMono",
        ] {
            let font = minimal_ttf(reserved);
            assert!(
                validate_font_bytes(&font).is_err(),
                "expected reserved family `{reserved}` to be rejected"
            );
        }
    }

    #[test]
    fn limits_decoded_family_names_before_trimming() {
        let spaced = format!("{}Cinder", " ".repeat(MAX_FAMILY_NAME_LEN));
        assert!(validate_font_bytes(&minimal_ttf(&spaced)).is_err());
        let allowed = "a".repeat(MAX_FAMILY_NAME_LEN);
        assert_eq!(
            validate_font_bytes(&minimal_ttf(&allowed))
                .unwrap()
                .primary_family,
            allowed
        );
    }

    #[test]
    fn enforces_file_size_and_two_faces_per_pack() {
        let mut oversized = minimal_ttf("Big Font");
        oversized.resize(MAX_FONT_FILE_BYTES + 1, 0);
        assert!(validate_font_bytes(&oversized).is_err());

        let f1 = minimal_ttf("Pack Display");
        let f2 = minimal_ttf("Pack Mono");
        let f3 = minimal_ttf("Pack Extra");
        assert_eq!(validate_pack_fonts(&[&f1, &f2]).unwrap().len(), 2);
        assert!(validate_pack_fonts(&[&f1, &f2, &f3]).is_err());
    }

    #[test]
    fn session_budget_dedups_sha256_and_signals_restart_on_limit_or_collision() {
        let mut budget = FontSessionBudget::new();
        let make_info = |family: &str, hash: &str, byte_len: usize| FontInfo {
            primary_family: family.to_string(),
            family_names: vec![family.to_string()],
            sha256_hex: hash.to_string(),
            byte_len,
            face_count: 1,
        };

        let a = make_info("Custom Sans", "hash_a", 6 * 1024 * 1024);
        assert_eq!(budget.register(&a), FontBudgetDecision::Accepted);
        assert_eq!(budget.used_bytes(), 6 * 1024 * 1024);

        // Identical SHA-256 is deduplicated without double charging.
        assert_eq!(budget.register(&a), FontBudgetDecision::AlreadyLoaded);
        assert_eq!(budget.used_bytes(), 6 * 1024 * 1024);
        assert!(!budget.restart_recommended());

        // Different SHA-256 with same family name triggers collision restart warning.
        let collide = make_info("custom sans", "hash_collide", 1024);
        assert!(matches!(
            budget.register(&collide),
            FontBudgetDecision::RestartRequired(FontRestartReason::FamilyNameCollision { .. })
        ));
        assert!(budget.restart_recommended());

        // Exceeding 16 MiB total session budget triggers restart warning.
        let mut budget2 = FontSessionBudget::new();
        let b = make_info("Font One", "h1", 10 * 1024 * 1024);
        let c = make_info("Font Two", "h2", 7 * 1024 * 1024);
        assert_eq!(budget2.register(&b), FontBudgetDecision::Accepted);
        assert!(matches!(
            budget2.register(&c),
            FontBudgetDecision::RestartRequired(FontRestartReason::SessionBudgetExceeded { .. })
        ));
        assert!(budget2.restart_recommended());
    }
}
