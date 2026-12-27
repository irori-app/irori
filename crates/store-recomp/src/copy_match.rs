//! Unified local copy detection for `Runner::Recomp` across console ROM/ISO
//! folders and installed PC store games (Steam, GOG, Epic, Amazon, ZOOM,
//! itch.io, Xbox, and sideloaded installs).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use irori_core::{GameInfo, Runner, text};

use crate::byod::{self, RomCandidate};
use crate::{RecompStore, rom_index};

/// Query describing one catalog entry during local copy detection.
#[derive(Debug, Clone)]
pub struct CopyScanQuery {
    pub id: String,
    pub origin: Option<String>,
    pub title: String,
    pub game: Option<String>,
}

/// Compact snapshot of an installed PC game in Irori's library used to match
/// PC source ports (`origin == "pc"`) without touching disk or holding locks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPcGame {
    pub runner: Runner,
    pub title: String,
    pub alt_titles: Vec<String>,
    pub install_path: PathBuf,
}

impl InstalledPcGame {
    /// Extract an installed PC game eligible for source-port matching.
    /// Skips uninstalled games, DLCs, console emulators, PSN, and installed
    /// Recomp ports themselves.
    pub fn from_game_info(game: &GameInfo) -> Option<Self> {
        if !game.is_installed || game.is_dlc {
            return None;
        }
        let runner = game.runner();
        if matches!(runner, Runner::Recomp | Runner::Emulation | Runner::Psn) {
            return None;
        }
        let install = game.install.as_ref()?;
        if install.is_dlc {
            return None;
        }
        let raw_path = install.install_path.trim();
        if raw_path.is_empty() {
            return None;
        }
        Some(Self {
            runner,
            title: game.title.clone(),
            alt_titles: game.alt_titles.clone(),
            install_path: PathBuf::from(raw_path),
        })
    }

    /// Collect all installed PC games from a library snapshot.
    pub fn collect_from_library<'a>(
        games: impl IntoIterator<Item = &'a std::sync::Arc<GameInfo>>,
    ) -> Vec<Self> {
        games
            .into_iter()
            .filter_map(|g| Self::from_game_info(g.as_ref()))
            .collect()
    }
}

/// Concrete origin of a locally detected game copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedSource {
    /// Local console ROM or disc image with its uppercase file extension (`"ISO"`, `"RVZ"`, `"Z64"`).
    RomFile(String),
    /// Local console disc dump folder (`default.xex`, `PS3_GAME`, `eboot.bin`, etc.).
    RomDump,
    /// Installed PC game from a connected store or local sideload.
    StoreInstall(Runner),
}

impl DetectedSource {
    /// Short pill label suitable for cover badges and hero cards (`"ISO"`, `"Steam"`, `"GOG"`).
    pub fn short_label(&self) -> String {
        match self {
            Self::RomFile(ext) => {
                if ext.is_empty() {
                    "ROM".to_owned()
                } else {
                    ext.to_ascii_uppercase()
                }
            }
            Self::RomDump => "Dump".to_owned(),
            Self::StoreInstall(runner) => match runner {
                Runner::Steam => "Steam".to_owned(),
                Runner::Gog => "GOG".to_owned(),
                Runner::Legendary => "Epic".to_owned(),
                Runner::Nile => "Amazon".to_owned(),
                Runner::Zoom => "ZOOM".to_owned(),
                Runner::Itch => "itch.io".to_owned(),
                Runner::GameJolt => "Game Jolt".to_owned(),
                Runner::Xbox => "Xbox".to_owned(),
                Runner::BattleNet => "Battle.net".to_owned(),
                Runner::Sideload
                | Runner::Launchers
                | Runner::Emulation
                | Runner::Recomp
                | Runner::Psn => "Local".to_owned(),
                Runner::Extension(_) => runner.short_name().to_owned(),
            },
        }
    }
}

/// Locally detected copy of a game required by a Recomp catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedCopy {
    pub source: DetectedSource,
    pub path: PathBuf,
}

impl DetectedCopy {
    /// Short badge text identifying the source (`"ISO"`, `"RVZ"`, `"Steam"`, `"GOG"`, `"Epic"`).
    pub fn source_badge(&self) -> String {
        self.source.short_label()
    }
}

/// Normalize a PC game title for strict comparison against installed PC store
/// titles: strips parenthesized/bracketed tags, possessive `'s`, common store
/// edition suffixes (`GOTY`, `Complete`, `Triple Thrill Pack`), and unifies
/// Roman numerals (`II`..`VI` -> `2`..`6`) while keeping sequel numbers intact.
pub(crate) fn pc_title_tokens(raw: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let mut depth = 0u32;
    for ch in raw.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(ch),
            _ => {}
        }
    }
    let cleaned = cleaned.replace(['\u{2019}', '\''], "'");
    let mut folded = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        if ch == '\'' {
            folded.push('\'');
        } else {
            text::fold_char(ch, |f| folded.push(f));
        }
    }
    let folded = folded.replace("'s", " ").replace('\'', "");

    const NOISE: &[&str] = &[
        "the",
        "of",
        "and",
        "edition",
        "goty",
        "complete",
        "deluxe",
        "gold",
        "classic",
        "enhanced",
        "remastered",
        "ultimate",
        "definitive",
        "anniversary",
        "collection",
        "trilogy",
        "triple",
        "thrill",
        "pack",
        "bundle",
        "game",
        "year",
        "pc",
        "hd",
    ];

    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|raw_tok| {
            if raw_tok.is_empty() {
                return None;
            }
            let normalized = match raw_tok {
                "ii" => "2",
                "iii" => "3",
                "iv" => "4",
                "v" => "5",
                "vi" => "6",
                other => other,
            };
            let is_digit = normalized.chars().all(|c| c.is_ascii_digit());
            if (!is_digit && normalized.len() < 2) || NOISE.contains(&normalized) {
                return None;
            }
            Some(normalized.to_owned())
        })
        .collect()
}

/// Candidate normalized token lists for an installed game title (including the
/// base title before `" + "` for store bundles such as `"Diablo + Hellfire"`).
fn installed_title_variants(game: &InstalledPcGame) -> Vec<Vec<String>> {
    let mut variants = Vec::new();
    for raw in
        std::iter::once(game.title.as_str()).chain(game.alt_titles.iter().map(String::as_str))
    {
        let full = pc_title_tokens(raw);
        if !full.is_empty() && !variants.contains(&full) {
            variants.push(full);
        }
        if let Some((base, _)) = raw.split_once(" + ") {
            let base_tokens = pc_title_tokens(base);
            if !base_tokens.is_empty() && !variants.contains(&base_tokens) {
                variants.push(base_tokens);
            }
        }
    }
    variants
}

/// Pre-tokenized index of installed PC games so batch copy scans look up each
/// PC source port in O(1) instead of re-tokenizing every installed game per query.
struct PcGameIndex<'a> {
    installed: &'a [InstalledPcGame],
    by_tokens: HashMap<Vec<String>, usize>,
}

impl<'a> PcGameIndex<'a> {
    fn build(installed: &'a [InstalledPcGame]) -> Self {
        let mut by_tokens = HashMap::with_capacity(installed.len());
        for (idx, game) in installed.iter().enumerate() {
            for variant in installed_title_variants(game) {
                by_tokens.entry(variant).or_insert(idx);
            }
        }
        Self {
            installed,
            by_tokens,
        }
    }

    fn find(&self, candidate_titles: &[&str]) -> Option<DetectedCopy> {
        let mut best_idx: Option<usize> = None;
        for title in candidate_titles {
            let toks = pc_title_tokens(title);
            if toks.is_empty() {
                continue;
            }
            if let Some(&idx) = self.by_tokens.get(&toks) {
                best_idx = Some(best_idx.map_or(idx, |cur| cur.min(idx)));
            }
        }
        let game = self.installed.get(best_idx?)?;
        Some(DetectedCopy {
            source: DetectedSource::StoreInstall(game.runner.clone()),
            path: game.install_path.clone(),
        })
    }
}

/// Find the best matching installed PC game for any of `candidate_titles`
/// (typically `[entry.game, group.title]`).
pub fn match_installed_pc_game(
    installed: &[InstalledPcGame],
    candidate_titles: &[&str],
) -> Option<DetectedCopy> {
    if installed.is_empty() {
        return None;
    }
    let targets: Vec<Vec<String>> = candidate_titles
        .iter()
        .map(|t| pc_title_tokens(t))
        .filter(|toks| !toks.is_empty())
        .collect();
    if targets.is_empty() {
        return None;
    }

    for game in installed {
        let variants = installed_title_variants(game);
        if targets.iter().any(|t| variants.iter().any(|v| v == t)) {
            return Some(DetectedCopy {
                source: DetectedSource::StoreInstall(game.runner.clone()),
                path: game.install_path.clone(),
            });
        }
    }
    None
}

/// Convert matching installed PC games into BYOD `RomCandidate` items so the
/// guided setup modal offers the Steam/GOG/Epic folder in 1 click.
pub fn find_pc_library_candidates(
    installed: &[InstalledPcGame],
    candidate_titles: &[&str],
) -> Vec<RomCandidate> {
    if installed.is_empty() {
        return Vec::new();
    }
    let targets: Vec<Vec<String>> = candidate_titles
        .iter()
        .map(|t| pc_title_tokens(t))
        .filter(|toks| !toks.is_empty())
        .collect();
    if targets.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for game in installed {
        let variants = installed_title_variants(game);
        if targets.iter().any(|t| variants.iter().any(|v| v == t)) {
            let store = DetectedSource::StoreInstall(game.runner.clone()).short_label();
            out.push(RomCandidate {
                path: game.install_path.clone(),
                label: format!("{store} · {}", game.title),
                from_emulation: false,
                exact_match: true,
            });
        }
    }
    out
}

impl RecompStore {
    /// Scan `iroriRomFolders`, `iroriRecompSources`, and (in production)
    /// auto-discovered multi-disk ROM folders for candidates matching `app`.
    pub async fn suggest_roms(&self, app: &str) -> Vec<RomCandidate> {
        self.suggest_copies(app, Vec::new()).await
    }

    /// Scan both installed PC store games (`installed_pc`, for `origin == "pc"`)
    /// and local ROM/ISO folders for BYOD candidates matching `app`.
    pub async fn suggest_copies(
        &self,
        app: &str,
        installed_pc: Vec<InstalledPcGame>,
    ) -> Vec<RomCandidate> {
        let (rec, game_name) = {
            let state = self.state.read();
            let Some(rec) = state.installed.get(app).cloned() else {
                return Vec::new();
            };
            let game_name = state
                .catalog
                .as_ref()
                .and_then(|c| c.find(app))
                .and_then(|e| e.game.clone());
            (rec, game_name)
        };
        let settings = (self.settings)();
        let auto_discover = self.auto_discover_roms;
        Self::blocking(move || {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            let is_pc = rec
                .origin
                .as_deref()
                .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
            if is_pc && !installed_pc.is_empty() {
                let mut titles: Vec<&str> = Vec::with_capacity(2);
                if let Some(g) = game_name.as_deref().filter(|s| !s.trim().is_empty()) {
                    titles.push(g);
                }
                titles.push(rec.title.as_str());
                for cand in find_pc_library_candidates(&installed_pc, &titles) {
                    if seen.insert(cand.path.clone()) {
                        out.push(cand);
                    }
                }
            }
            let extra = if auto_discover {
                rom_index::discover_rom_roots()
            } else {
                Vec::new()
            };
            let search_title = game_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(rec.title.as_str());
            for cand in byod::find_rom_candidates_with_extras(
                &settings,
                &extra,
                rec.origin.as_deref(),
                search_title,
            ) {
                if seen.insert(cand.path.clone()) {
                    out.push(cand);
                }
            }
            out.truncate(12);
            out
        })
        .await
        .unwrap_or_default()
    }

    /// Discover non-empty ROM folders across home and mounted drives that are
    /// not yet added to `iroriRomFolders` or `iroriRecompSources`.
    pub async fn discover_unlinked_rom_folders(&self) -> Vec<PathBuf> {
        if !self.auto_discover_roms {
            return Vec::new();
        }
        let settings = (self.settings)();
        Self::blocking(move || rom_index::unlinked_discovered_roots(&settings))
            .await
            .unwrap_or_default()
    }

    /// Build a single-pass ROM index across configured and auto-discovered
    /// multi-disk ROM folders and match installed PC store games (`origin == "pc"`),
    /// returning each matching app id with its concrete [`DetectedCopy`].
    pub async fn scan_detected_copies(
        &self,
        queries: Vec<CopyScanQuery>,
        installed_pc: Vec<InstalledPcGame>,
    ) -> HashMap<String, DetectedCopy> {
        if queries.is_empty() {
            return HashMap::new();
        }
        let settings = (self.settings)();
        let auto_discover = self.auto_discover_roms;
        Self::blocking(move || {
            let extra = if auto_discover {
                rom_index::discover_rom_roots()
            } else {
                Vec::new()
            };
            let index = rom_index::RomIndex::scan(&settings, &extra);
            let has_pc_queries = queries.iter().any(|q| {
                q.origin
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case("pc"))
            });
            let pc_index = (has_pc_queries && !installed_pc.is_empty())
                .then(|| PcGameIndex::build(&installed_pc));
            let mut found = HashMap::new();
            for q in queries {
                let is_pc = q
                    .origin
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case("pc"));
                if is_pc {
                    let Some(pc_idx) = pc_index.as_ref() else {
                        continue;
                    };
                    let mut titles: Vec<&str> = Vec::with_capacity(2);
                    if let Some(g) = q.game.as_deref().filter(|s| !s.trim().is_empty()) {
                        titles.push(g);
                    }
                    titles.push(q.title.as_str());
                    if let Some(copy) = pc_idx.find(&titles) {
                        found.insert(q.id, copy);
                    }
                } else {
                    let matched = index.find_match(q.origin.as_deref(), &q.title).or_else(|| {
                        q.game
                            .as_deref()
                            .filter(|g| !g.eq_ignore_ascii_case(&q.title))
                            .and_then(|g| index.find_match(q.origin.as_deref(), g))
                    });
                    if let Some(copy) = matched {
                        found.insert(q.id, copy);
                    }
                }
            }
            found
        })
        .await
        .unwrap_or_default()
    }

    /// Build a single-pass ROM index across configured and auto-discovered
    /// multi-disk ROM folders and return the subset of `queries` `(app_id, origin, title)`
    /// that already have a matching copy on disk.
    pub async fn scan_ready_apps(
        &self,
        queries: Vec<(String, Option<String>, String)>,
    ) -> HashSet<String> {
        let mapped = queries
            .into_iter()
            .map(|(id, origin, title)| CopyScanQuery {
                id,
                origin,
                title,
                game: None,
            })
            .collect();
        self.scan_detected_copies(mapped, Vec::new())
            .await
            .into_keys()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use irori_core::InstalledInfo;

    use super::*;

    fn pc_game(runner: Runner, title: &str, path: &str) -> InstalledPcGame {
        InstalledPcGame {
            runner,
            title: title.into(),
            alt_titles: Vec::new(),
            install_path: PathBuf::from(path),
        }
    }

    #[test]
    fn matches_pc_store_editions_and_roman_numerals() {
        let installed = vec![
            pc_game(
                Runner::Steam,
                "RollerCoaster Tycoon 2: Triple Thrill Pack",
                "/steam/rct2",
            ),
            pc_game(
                Runner::Gog,
                "The Elder Scrolls III: Morrowind® Game of the Year Edition",
                "/gog/morrowind",
            ),
            pc_game(Runner::Gog, "Diablo + Hellfire", "/gog/diablo"),
            pc_game(
                Runner::Gog,
                "Heroes of Might & Magic 3: Complete",
                "/gog/homm3",
            ),
        ];

        let rct = match_installed_pc_game(&installed, &["RollerCoaster Tycoon 2"]).unwrap();
        assert_eq!(rct.source, DetectedSource::StoreInstall(Runner::Steam));
        assert_eq!(rct.source_badge(), "Steam");
        assert_eq!(rct.path, PathBuf::from("/steam/rct2"));

        let mw =
            match_installed_pc_game(&installed, &["The Elder Scrolls III: Morrowind"]).unwrap();
        assert_eq!(mw.source, DetectedSource::StoreInstall(Runner::Gog));
        assert_eq!(mw.source_badge(), "GOG");

        let d1 = match_installed_pc_game(&installed, &["Diablo"]).unwrap();
        assert_eq!(d1.path, PathBuf::from("/gog/diablo"));

        let h3 = match_installed_pc_game(&installed, &["Heroes of Might and Magic III"]).unwrap();
        assert_eq!(h3.path, PathBuf::from("/gog/homm3"));
    }

    #[test]
    fn rejects_sequels_and_wrong_titles() {
        let installed = vec![
            pc_game(Runner::Steam, "Diablo III", "/steam/d3"),
            pc_game(Runner::Steam, "Diablo II: Resurrected", "/steam/d2r"),
            pc_game(Runner::Steam, "RollerCoaster Tycoon 3", "/steam/rct3"),
            pc_game(Runner::Steam, "DOOM Eternal", "/steam/doom-eternal"),
        ];

        assert!(match_installed_pc_game(&installed, &["Diablo"]).is_none());
        assert!(match_installed_pc_game(&installed, &["RollerCoaster Tycoon 2"]).is_none());
        assert!(match_installed_pc_game(&installed, &["DOOM"]).is_none());
    }

    #[test]
    fn from_game_info_skips_uninstalled_dlc_and_emulators() {
        let mut g = GameInfo {
            runner: Some(Runner::Steam),
            title: "RollerCoaster Tycoon 2".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: "/steam/rct2".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(InstalledPcGame::from_game_info(&g).is_some());

        g.is_installed = false;
        assert!(InstalledPcGame::from_game_info(&g).is_none());

        g.is_installed = true;
        g.is_dlc = true;
        assert!(InstalledPcGame::from_game_info(&g).is_none());

        g.is_dlc = false;
        g.runner = Some(Runner::Emulation);
        assert!(InstalledPcGame::from_game_info(&g).is_none());
    }

    #[test]
    fn pc_game_index_preserves_first_installed_match_order() {
        let installed = vec![
            pc_game(Runner::Gog, "Diablo + Hellfire", "/gog/diablo"),
            pc_game(Runner::Steam, "Diablo", "/steam/diablo"),
        ];
        let idx = PcGameIndex::build(&installed);
        let direct = match_installed_pc_game(&installed, &["Diablo", "Diablo + Hellfire"]);
        let indexed = idx.find(&["Diablo", "Diablo + Hellfire"]);
        assert_eq!(indexed, direct);
        assert_eq!(
            indexed.as_ref().map(|c| c.path.as_path()),
            Some(std::path::Path::new("/gog/diablo"))
        );
    }
}
