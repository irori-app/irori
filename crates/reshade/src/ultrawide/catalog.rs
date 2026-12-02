//! Declarative Ultrawide fix catalog schema, built-in engine recipes, and
//! deterministic candidate ranking (specific verified catalog fix > live
//! Lyall/ThirteenAG release > generic engine INI recipe).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Origin of an ultrawide fix candidate for display and ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixSourceKind {
    /// Verified entry from the community JSON catalog (highest confidence).
    CommunityCatalog,
    /// Live release discovered from Lyall's Codeberg repositories.
    LyallCodeberg,
    /// Live Unity ultrawide release from `p1xel8ted/UltrawideFixes`.
    P1xel8ted,
    /// Live release from `RoseTheFlower/UltrawideIndex`.
    RoseUltrawideIndex,
    /// Live release discovered from `ThirteenAG/WidescreenFixesPack`.
    ThirteenAg,
    /// Built-in generic engine recipe (e.g. Unreal Engine `Engine.ini`).
    GenericEngine,
    /// User-selected local archive or manual assisted HexPatch.
    LocalManual,
}

impl FixSourceKind {
    /// Human-readable source attribution (brand names stay untranslated).
    pub fn label(self) -> &'static str {
        match self {
            FixSourceKind::CommunityCatalog => "Community Catalog",
            FixSourceKind::LyallCodeberg => "Lyall (Codeberg)",
            FixSourceKind::P1xel8ted => "p1xel8ted (GitHub)",
            FixSourceKind::RoseUltrawideIndex => "UltrawideIndex (GitHub)",
            FixSourceKind::ThirteenAg => "ThirteenAG WidescreenFixesPack",
            FixSourceKind::GenericEngine => "Unreal Engine INI",
            FixSourceKind::LocalManual => "Local / Manual",
        }
    }
}

/// One key/value substitution in a `.ini` or `.cfg` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IniPatch {
    /// Relative path inside the fix or game folder (ignored for `ConfigIniPatch`
    /// where the parent strategy supplies the file path).
    #[serde(default)]
    pub file: String,
    /// Section name without brackets (e.g. `"/Script/Engine.LocalPlayer"` or `"Resolution"`).
    pub section: String,
    pub key: String,
    /// Value template supporting `{width}`, `{height}`, `{aspect_ratio}`,
    /// `{fov}`, `{center_hud}` (`true`/`false`).
    pub value: String,
}

/// Declarative pattern-based hexadecimal patch specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HexPatchSpec {
    /// Target file relative to the game install folder (empty uses main detected exe).
    #[serde(default)]
    pub target_file: String,
    /// Hex pattern with optional `??` wildcards (e.g. `"39 8E E3 3F"`).
    pub find_pattern: String,
    /// Replacement hex pattern supporting `{aspect_f32_le}`, `{aspect_f64_le}`,
    /// `{width_u32_le}`, `{height_u32_le}`.
    pub replace_pattern: String,
    /// Exact number of occurrences expected; aborts safely if mismatch.
    #[serde(default)]
    pub expected_matches: Option<usize>,
}

/// Strategy describing how a fix is applied and reverted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FixStrategy {
    /// Official `.zip` or `.7z` archive containing an ASI loader/plugin/DLLs.
    ArchiveMod {
        url: String,
        /// Optional expected SHA-256 hex digest (verified strictly when present).
        #[serde(default)]
        sha256: Option<String>,
        /// Subdirectory inside the game folder to extract into (default: exe folder).
        #[serde(default)]
        subdir: Option<String>,
        /// Preferred proxy DLL file name (e.g. `"winmm.dll"`, `"version.dll"`).
        #[serde(default)]
        proxy_dll: Option<String>,
        /// Whether the loader DLL may be safely renamed to avoid conflicts with
        /// ReShade or OptiScaler.
        #[serde(default)]
        renamable_proxy: bool,
        #[serde(default)]
        ini_patches: Vec<IniPatch>,
    },
    /// Surgical `.ini` / `.cfg` patch inside the game folder or Wine prefix.
    ConfigIniPatch {
        /// Path supporting `%LOCALAPPDATA%`, `%APPDATA%`, `%USERPROFILE%`, or
        /// `<game>` prefix; empty auto-discovers Unreal Engine `Engine.ini`.
        #[serde(default)]
        config_path: String,
        ini_patches: Vec<IniPatch>,
    },
    /// Pattern-verified binary hex patch with automatic `.irori-original` backup.
    HexPatch(HexPatchSpec),
    /// Declarative launch flags passed after `%command%` (or directly on non-Steam).
    LaunchArgs { args: Vec<String> },
}

/// One entry in a community JSON catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UltrawideCatalogEntry {
    pub id: String,
    pub title: String,
    pub version: String,
    pub homepage: Option<String>,
    pub notes: Option<String>,
    pub steam_app_ids: Vec<String>,
    pub gog_ids: Vec<String>,
    pub titles: Vec<String>,
    pub exes: Vec<String>,
    pub strategy: Option<FixStrategy>,
}

/// Top-level community Ultrawide JSON catalog document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UltrawideCatalog {
    pub version: u32,
    pub entries: Vec<UltrawideCatalogEntry>,
}

/// A matched ultrawide fix candidate ready for presentation and 1-click install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UltrawideFixCandidate {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source: FixSourceKind,
    pub homepage: Option<String>,
    pub notes: Option<String>,
    pub strategy: FixStrategy,
    /// Higher score ranks first; specific matches always outrank generic recipes.
    pub rank_score: u32,
}

/// Fold a title or repository name to lowercase ASCII alphanumerics for fuzzy matching.
pub(crate) fn fold_title(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Match and rank all available ultrawide fix candidates for a game.
///
/// Order: Community Catalog exact AppID/exe match > Live Lyall / ThirteenAG >
/// Generic Unreal Engine INI recipe (detected from install layout or engine list).
#[allow(clippy::too_many_arguments)]
pub fn match_and_rank(
    game_title: &str,
    steam_app_id: Option<&str>,
    gog_id: Option<&str>,
    detected_exe: Option<&Path>,
    game_dir: Option<&Path>,
    known_engines: &[String],
    catalog: &UltrawideCatalog,
    live_candidates: &[UltrawideFixCandidate],
) -> Vec<UltrawideFixCandidate> {
    let folded_title = fold_title(game_title);
    let exe_name = detected_exe
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase());

    let mut out: Vec<UltrawideFixCandidate> = Vec::new();

    // 1. Community JSON catalog entries + curated built-in verified recipes
    let builtins = builtin_catalog_entries();
    let all_catalog_entries = catalog.entries.iter().chain(builtins.iter());
    for entry in all_catalog_entries {
        if out.iter().any(|c| c.id == entry.id) {
            continue;
        }
        let Some(strategy) = entry.strategy.clone() else {
            continue;
        };
        let mut score = 0u32;
        if let Some(sid) = steam_app_id
            && entry.steam_app_ids.iter().any(|s| s == sid)
        {
            score = score.max(1000);
        }
        if let Some(gid) = gog_id
            && entry.gog_ids.iter().any(|g| g == gid)
        {
            score = score.max(980);
        }
        if let Some(exe) = &exe_name
            && entry.exes.iter().any(|e| e.eq_ignore_ascii_case(exe))
        {
            score = score.max(920);
        }
        if !folded_title.is_empty()
            && (fold_title(&entry.title) == folded_title
                || entry.titles.iter().any(|t| fold_title(t) == folded_title))
        {
            score = score.max(880);
        }
        if score > 0 {
            out.push(UltrawideFixCandidate {
                id: entry.id.clone(),
                name: entry.title.clone(),
                version: entry.version.clone(),
                source: FixSourceKind::CommunityCatalog,
                homepage: entry.homepage.clone(),
                notes: entry.notes.clone(),
                strategy,
                rank_score: score,
            });
        }
    }

    // 2. Live candidates from Lyall (Codeberg) & ThirteenAG (GitHub)
    for live in live_candidates {
        let cand_fold = fold_title(&live.name);
        let stripped = cand_fold
            .trim_end_matches("ultrawideandwider")
            .trim_end_matches("widescreenfix")
            .trim_end_matches("ultrawidefix")
            .trim_end_matches("ultrawide")
            .trim_end_matches("widescreen")
            .trim_end_matches("fix")
            .to_string();
        if stripped.len() < 4 || folded_title.len() < 4 {
            continue;
        }
        let exact = stripped == folded_title || cand_fold == folded_title;
        let same_trailing_digits = trailing_digits(&stripped) == trailing_digits(&folded_title);
        let contains = same_trailing_digits
            && ((folded_title.contains(&stripped) && stripped.len() >= 6)
                || (stripped.contains(&folded_title) && folded_title.len() >= 6));
        if exact || contains {
            let bonus = if exact { 850 } else { 700 };
            let source_tie = match live.source {
                FixSourceKind::LyallCodeberg => 25,
                FixSourceKind::P1xel8ted => 20,
                FixSourceKind::RoseUltrawideIndex => 15,
                FixSourceKind::ThirteenAg => 10,
                _ => 0,
            };
            if !out.iter().any(|c| c.id == live.id) {
                let mut cloned = live.clone();
                cloned.rank_score = bonus + source_tie;
                out.push(cloned);
            }
        }
    }

    // 3. Built-in generic Unreal Engine INI recipe (MaintainYFOV)
    let is_unreal = known_engines
        .iter()
        .any(|e| e.to_ascii_lowercase().contains("unreal"))
        || exe_name
            .as_deref()
            .is_some_and(|e| e.contains("win64-shipping.exe") || e.contains("win32-shipping.exe"))
        || game_dir.is_some_and(|d| d.join("Engine/Binaries").is_dir());

    if is_unreal {
        out.push(UltrawideFixCandidate {
            id: "builtin-unreal-maintain-yfov".into(),
            name: "Unreal Engine MaintainYFOV (Engine.ini)".into(),
            version: "built-in".into(),
            source: FixSourceKind::GenericEngine,
            homepage: None,
            notes: Some(
                "Sets AspectRatioAxisConstraint=AspectRatio_MaintainYFOV in Engine.ini so 21:9/32:9 monitors expand horizontally instead of cropping vertically."
                    .into(),
            ),
            strategy: FixStrategy::ConfigIniPatch {
                config_path: String::new(),
                ini_patches: vec![IniPatch {
                    file: String::new(),
                    section: "/Script/Engine.LocalPlayer".into(),
                    key: "AspectRatioAxisConstraint".into(),
                    value: "AspectRatio_MaintainYFOV".into(),
                }],
            },
            rank_score: 400,
        });
    }

    out.sort_by(|a, b| {
        b.rank_score
            .cmp(&a.rank_score)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

fn trailing_digits(s: &str) -> &str {
    let idx = s.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
    &s[idx..]
}

fn hex_16_9_recipe(
    id: &str,
    title: &str,
    steam_id: &str,
    exe: &str,
    notes: &str,
) -> UltrawideCatalogEntry {
    UltrawideCatalogEntry {
        id: id.into(),
        title: title.into(),
        version: "built-in".into(),
        homepage: None,
        notes: Some(notes.into()),
        steam_app_ids: vec![steam_id.into()],
        gog_ids: Vec::new(),
        titles: vec![title.into()],
        exes: vec![exe.into()],
        strategy: Some(FixStrategy::HexPatch(HexPatchSpec {
            target_file: exe.into(),
            find_pattern: "39 8E E3 3F".into(),
            replace_pattern: "{aspect_f32_le}".into(),
            expected_matches: None,
        })),
    }
}

/// Curated built-in recipes for popular PC games that require a verified
/// executable aspect-ratio HexPatch or Unreal Engine INI tweak and do not have
/// standalone Lyall/ThirteenAG archive releases.
pub fn builtin_catalog_entries() -> Vec<UltrawideCatalogEntry> {
    vec![
        hex_16_9_recipe(
            "builtin-detroit-become-human",
            "Detroit: Become Human",
            "1222140",
            "DetroitBecomeHuman.exe",
            "Removes 16:9 pillarboxing by updating the hardcoded 16:9 aspect float in DetroitBecomeHuman.exe for your monitor resolution. Original binary is backed up for 1-click revert.",
        ),
        UltrawideCatalogEntry {
            id: "builtin-ff7-remake-intergrade".into(),
            title: "FINAL FANTASY VII REMAKE INTERGRADE".into(),
            version: "built-in".into(),
            homepage: None,
            notes: Some(
                "Applies Unreal Engine MaintainYFOV in Engine.ini so 21:9/32:9 monitors expand horizontally."
                    .into(),
            ),
            steam_app_ids: vec!["1462040".into()],
            gog_ids: Vec::new(),
            titles: vec![
                "FINAL FANTASY VII REMAKE INTERGRADE".into(),
                "Final Fantasy VII Remake".into(),
            ],
            exes: vec!["ff7remake_.exe".into()],
            strategy: Some(FixStrategy::ConfigIniPatch {
                config_path: String::new(),
                ini_patches: vec![IniPatch {
                    file: String::new(),
                    section: "/Script/Engine.LocalPlayer".into(),
                    key: "AspectRatioAxisConstraint".into(),
                    value: "AspectRatio_MaintainYFOV".into(),
                }],
            }),
        },
        hex_16_9_recipe(
            "builtin-nier-automata",
            "NieR:Automata",
            "524220",
            "NieRAutomata.exe",
            "Updates the 16:9 aspect float in NieRAutomata.exe for 21:9/32:9 monitors with automatic .irori-original backup.",
        ),
        hex_16_9_recipe(
            "builtin-mgsv-tpp",
            "METAL GEAR SOLID V: THE PHANTOM PAIN",
            "287700",
            "mgsvtpp.exe",
            "Updates the 16:9 aspect float in mgsvtpp.exe for ultrawide displays with automatic backup.",
        ),
        hex_16_9_recipe(
            "builtin-sekiro",
            "Sekiro: Shadows Die Twice",
            "814380",
            "sekiro.exe",
            "Updates the 16:9 aspect float in sekiro.exe for ultrawide displays with automatic backup.",
        ),
        hex_16_9_recipe(
            "builtin-dark-souls-3",
            "DARK SOULS III",
            "374320",
            "DarkSoulsIII.exe",
            "Updates the 16:9 aspect float in DarkSoulsIII.exe for ultrawide displays with automatic backup.",
        ),
        hex_16_9_recipe(
            "builtin-re2",
            "Resident Evil 2",
            "883710",
            "re2.exe",
            "Removes 16:9 cutscene/gameplay aspect lock in re2.exe with automatic backup.",
        ),
        hex_16_9_recipe(
            "builtin-re3",
            "Resident Evil 3",
            "952060",
            "re3.exe",
            "Removes 16:9 aspect lock in re3.exe with automatic backup.",
        ),
        hex_16_9_recipe(
            "builtin-re-village",
            "Resident Evil Village",
            "1196590",
            "re8.exe",
            "Removes 16:9 aspect lock in re8.exe with automatic backup.",
        ),
    ]
}
