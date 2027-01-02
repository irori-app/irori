//! The ROM library's covers from LaunchBox's box art
//! (`irori_extras::launchbox`).
//!
//! Each game is looked up once per index in its system's LaunchBox games by
//! title, and its cover is the box of its own region (from the file name's
//! badges: `(Europe)` asks for the European box). A game LaunchBox doesn't
//! have keeps libretro's thumbnail; a cover the user chose wins over both,
//! since the library lays the user's art over the store's.
//!
//! An arcade set is named after its MAME machine (`3countb.zip`); while the
//! index is there, it takes its machine's game name from LaunchBox's MAME
//! list ("3 Count Bout", with a clone's version as tags), and is looked up
//! by that name. A title the game was given otherwise is kept.
//!
//! The database is downloaded on request ([`Covers::refresh`] with `force`,
//! which the UI does after turning `iroriLaunchBox` on), or on its own while
//! that setting is on, the library has games and the index is due (once a
//! week). Only what the store was built with downloads: the test
//! constructors have no address, so tests never reach LaunchBox.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use irori_extras::launchbox::{self, Index, Lookup, MameName, MameNames};
pub use irori_extras::launchbox::{BoxArt, LaunchBoxDetails, LaunchBoxGame, Refreshed};
use parking_lot::RwLock;

use irori_core::GameInfo;

use crate::RomEntry;
use crate::names;

/// Systems whose games are MAME machines named by their short name, as
/// ES-DE names those of its `arcade` platform.
const MACHINE_SYSTEMS: &[&str] = &["arcade", "naomi", "model3"];

/// LaunchBox's platform names for Irori's systems; every system has at
/// least one (a test checks).
pub const PLATFORMS: &[(&str, &str)] = &[
    ("Nintendo Entertainment System", "nes"),
    ("Nintendo Famicom Disk System", "nes"),
    ("Super Nintendo Entertainment System", "snes"),
    ("Nintendo Satellaview", "snes"),
    ("Nintendo 64", "n64"),
    ("Nintendo 64DD", "n64"),
    ("Nintendo Game Boy", "gb"),
    ("Nintendo Game Boy Color", "gbc"),
    ("Nintendo Game Boy Advance", "gba"),
    ("Nintendo DS", "nds"),
    ("Nintendo 3DS", "3ds"),
    ("Nintendo GameCube", "gamecube"),
    ("Nintendo Wii", "wii"),
    ("Nintendo Wii U", "wiiu"),
    ("Nintendo Switch", "switch"),
    ("Nintendo Switch 2", "switch2"),
    ("Sega Master System", "sms"),
    ("Sega Genesis", "genesis"),
    ("Sega Game Gear", "gamegear"),
    ("Sega CD", "segacd"),
    ("Sega Saturn", "saturn"),
    ("Sega Dreamcast", "dreamcast"),
    ("Sega 32X", "32x"),
    ("Sega SG-1000", "sg1000"),
    ("NEC TurboGrafx-16", "pce"),
    ("NEC TurboGrafx-CD", "pcecd"),
    ("NEC PC-FX", "pcfx"),
    ("3DO Interactive Multiplayer", "3do"),
    ("Philips CD-i", "cdi"),
    ("SNK Neo Geo CD", "neogeocd"),
    ("Neo-Geo CD", "neogeocd"),
    ("Amstrad CPC", "amstradcpc"),
    ("Amstrad GX4000", "amstradcpc"),
    ("Atari 2600", "atari2600"),
    ("Atari 5200", "atari5200"),
    ("Atari 7800", "atari7800"),
    ("Atari 800", "atari800"),
    ("Atari XEGS", "atari800"),
    ("Atari ST", "atarist"),
    ("Atari Lynx", "lynx"),
    ("Atari Jaguar", "jaguar"),
    ("Nintendo Virtual Boy", "virtualboy"),
    ("Nintendo Pokemon Mini", "pokemini"),
    ("WonderSwan", "wonderswan"),
    ("WonderSwan Color", "wonderswan"),
    ("SNK Neo Geo Pocket", "ngp"),
    ("SNK Neo Geo Pocket Color", "ngp"),
    ("Microsoft MSX", "msx"),
    ("Microsoft MSX2", "msx"),
    ("ColecoVision", "coleco"),
    ("Mattel Intellivision", "intellivision"),
    ("Magnavox Odyssey 2", "odyssey2"),
    ("Philips Videopac+", "odyssey2"),
    ("Commodore Amiga", "amiga"),
    ("Commodore 64", "c64"),
    ("Sony Playstation", "psx"),
    ("Sony Playstation 2", "ps2"),
    ("Sony Playstation 3", "ps3"),
    ("Sony Playstation 4", "ps4"),
    ("Sony Playstation 5", "ps5"),
    ("Sony PSP", "psp"),
    ("Sony PSP Minis", "psp"),
    ("Sony Playstation Vita", "psvita"),
    ("Microsoft Xbox", "xbox"),
    ("Microsoft Xbox 360", "xbox360"),
    ("Sinclair ZX Spectrum", "zxspectrum"),
    ("GCE Vectrex", "vectrex"),
    ("Sharp X68000", "x68000"),
    ("Sega Model 3", "model3"),
    ("VTech V.Smile", "vsmile"),
    ("Nintendo Game & Watch", "gameandwatch"),
    ("NEC PC-9801", "pc98"),
    ("Sega Naomi", "naomi"),
    ("Sega Naomi 2", "naomi"),
    ("Sammy Atomiswave", "naomi"),
    ("MS-DOS", "dos"),
    ("Windows 3.X", "win3x"),
    ("Windows 9x", "win9x"),
    ("Apple IIGS", "apple2gs"),
    ("DREAMM", "dreamm"),
    ("Interactive Fiction", "if"),
    ("RPG Maker", "rpgmaker"),
    ("ScummVM", "scummvm"),
    ("Arcade", "arcade"),
    ("Windows", "doom"),
];

/// [`PLATFORMS`] as the index takes it.
pub fn platforms() -> HashMap<String, String> {
    PLATFORMS
        .iter()
        .map(|(p, s)| (p.to_string(), s.to_string()))
        .collect()
}

/// Whether LaunchBox's index can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBoxStatus {
    /// Downloaded: games can be looked up.
    Ready,
    /// Being downloaded now.
    Downloading,
    /// Not downloaded yet (or the last download failed).
    Missing,
}

/// Layer 1 LaunchBox art resolved for a matched ROM entry.
#[derive(Debug, Clone, Default)]
pub(crate) struct LaunchBoxArt {
    pub(crate) cover: Option<String>,
    pub(crate) logo: Option<String>,
    pub(crate) fanart: Option<String>,
    pub(crate) media: Vec<String>,
}
/// What a game was matched to, and under which title, pin, and index.
#[derive(Clone)]
struct Checked {
    title: String,
    pin: Option<String>,
    revision: u64,
    game: Option<Arc<LaunchBoxGame>>,
}

/// The ROM library's LaunchBox lookups.
pub(crate) struct Covers {
    index: Index,
    /// Downloads are allowed (the app's store, or a test's own server).
    online: bool,
    checked: RwLock<HashMap<String, Checked>>,
    /// The game of each MAME machine, read with the index.
    machines: RwLock<Arc<MameNames>>,
    /// The index's `updated_at`: lookups made against another are redone.
    revision: RwLock<u64>,
    downloading: AtomicBool,
    /// Serializes concurrent LaunchBox downloads (background due check vs explicit button).
    refresh_lock: tokio::sync::Mutex<()>,
    pin_lookup: RwLock<Option<crate::LaunchBoxPinFn>>,
}

/// Match `entry` against LaunchBox's `lookup`, falling back to ScummVM's
/// `game_id` when the display title (for example a custom or target-derived
/// name) does not match directly.
fn lookup_game<'a>(
    lookup: &'a Lookup<'a>,
    title: &str,
    entry: &RomEntry,
) -> Option<&'a LaunchBoxGame> {
    lookup.find(title).or_else(|| {
        entry
            .scummvm
            .as_ref()
            .and_then(|m| m.game_id.as_deref())
            .and_then(|gid| lookup.find(gid))
    })
}

/// Look up the MAME machine `entry` is in `machines`, when it is an arcade
/// set still titled by its file name.
fn lookup_machine<'a>(machines: &'a MameNames, entry: &RomEntry) -> Option<&'a MameName> {
    if machines.is_empty() || !MACHINE_SYSTEMS.contains(&entry.system.as_str()) {
        return None;
    }
    // Fast path for plain MAME stems (`3countb`, `sf2t`): avoid full name parsing.
    let default_title = (!entry.stem.contains(['(', '[']) && entry.title == entry.stem)
        || entry.title == names::parse(&entry.stem).title;
    if !default_title {
        return None;
    }
    if entry.stem.bytes().any(|b| b.is_ascii_uppercase()) {
        machines.get(&entry.stem.to_ascii_lowercase())
    } else {
        machines.get(&entry.stem)
    }
}

impl Covers {
    /// Lookups in `dir`, downloading from `url` when there is one. The app's
    /// store (LaunchBox's own address) also fetches MAME 2003-Plus's machine
    /// list; a test's server does not.
    pub(crate) fn new(dir: PathBuf, url: Option<String>) -> Self {
        let online = url.is_some();
        let index = match url {
            Some(url) if url == irori_extras::launchbox::METADATA_URL => Index::new(dir),
            url => Index::with_url(dir, url.unwrap_or_default()),
        };
        Self {
            index,
            online,
            checked: RwLock::new(HashMap::new()),
            machines: RwLock::new(Arc::default()),
            revision: RwLock::new(0),
            downloading: AtomicBool::new(false),
            refresh_lock: tokio::sync::Mutex::new(()),
            pin_lookup: RwLock::new(None),
        }
    }

    pub(crate) fn set_pin_lookup(&self, lookup: crate::LaunchBoxPinFn) {
        *self.pin_lookup.write() = Some(lookup);
    }

    fn pin_of(&self, app_name: &str) -> Option<String> {
        let raw = self.pin_lookup.read().as_ref().and_then(|f| f(app_name))?;
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    pub(crate) fn status(&self) -> LaunchBoxStatus {
        if self.downloading.load(Ordering::Relaxed) {
            LaunchBoxStatus::Downloading
        } else if *self.revision.read() > 0 {
            LaunchBoxStatus::Ready
        } else {
            LaunchBoxStatus::Missing
        }
    }

    /// The MAME machine `entry` is, when it is an arcade set still titled
    /// by its file name.
    pub(crate) fn machine(&self, entry: &RomEntry) -> Option<MameName> {
        let machines = self.machines.read();
        lookup_machine(&machines, entry).cloned()
    }

    /// What the library shows for `entry`: its LaunchBox art (box, clear logo,
    /// fanart), cached Libretro probed art, and when it is a MAME machine
    /// ([`Self::machine`]), the machine's name, with its version as tags.
    pub(crate) fn game_info(
        &self,
        entry: &RomEntry,
        probed: Option<&irori_extras::libretro_thumbs::probe::ProbedMedia>,
    ) -> GameInfo {
        let Some(machine) = self.machine(entry) else {
            return crate::game_info(entry, self.art_with_tags(entry, &entry.tags), probed);
        };
        let art = if machine.version.is_empty() {
            self.art_with_tags(entry, &entry.tags)
        } else if entry.tags.is_empty() {
            self.art_with_tags(entry, &machine.version)
        } else {
            let mut tags = entry.tags.clone();
            tags.extend(machine.version.iter().cloned());
            self.art_with_tags(entry, &tags)
        };
        let mut info = crate::game_info(entry, art, probed);
        info.title = machine.name;
        info.tags.extend(machine.version);
        // The sort key follows the name.
        info.finalize()
    }

    /// The game `entry` was matched to, if it was and its title/pin still holds.
    pub(crate) fn game(&self, entry: &RomEntry) -> Option<Arc<LaunchBoxGame>> {
        let revision = *self.revision.read();
        let pin = self.pin_of(&entry.app_name);
        self.checked
            .read()
            .get(&entry.app_name)
            .filter(|c| c.title == entry.title && c.revision == revision && c.pin == pin)
            .and_then(|c| c.game.clone())
    }

    /// Resolve `entry`'s LaunchBox match (honoring per-game `iroriLaunchBoxId`
    /// pins and `"none"`), refreshing its cache entry when the pin changed.
    /// Blocking; call off the UI thread.
    pub(crate) fn resolve_entry(&self, entry: &RomEntry) -> Option<Arc<LaunchBoxGame>> {
        let revision = *self.revision.read();
        let pin = self.pin_of(&entry.app_name);
        if let Some(c) = self.checked.read().get(&entry.app_name)
            && c.title == entry.title
            && c.revision == revision
            && c.pin == pin
        {
            return c.game.clone();
        }
        let state = self.index.state();
        let cur_rev = state.updated_at;
        if cur_rev == 0 {
            return None;
        }
        let game = match pin.as_deref() {
            Some("none") => None,
            Some(raw) => raw
                .parse::<u32>()
                .ok()
                .filter(|&id| id > 0)
                .and_then(|id| self.index.by_id(&entry.system, id))
                .map(Arc::new),
            None => self
                .index
                .load(&entry.system)
                .and_then(|idx| {
                    let machines = self.machines.read().clone();
                    let machine = lookup_machine(&machines, entry);
                    let title = machine.map_or(entry.title.as_str(), |m| m.name.as_str());
                    lookup_game(&Lookup::new(&idx), title, entry).cloned()
                })
                .map(Arc::new),
        };
        self.checked.write().insert(
            entry.app_name.clone(),
            Checked {
                title: entry.title.clone(),
                pin,
                revision: cur_rev,
                game: game.clone(),
            },
        );
        game
    }

    /// Read Layer 2 details from `details.sqlite` for LaunchBox `DatabaseID`. Blocking.
    pub(crate) fn details(&self, id: u32) -> Option<LaunchBoxDetails> {
        self.index.details(id)
    }

    /// The cover of `entry`: its region's box.
    pub(crate) fn cover(&self, entry: &RomEntry) -> Option<String> {
        self.art_with_tags(entry, &entry.tags).cover
    }

    fn art_with_tags(&self, entry: &RomEntry, tags: &[String]) -> LaunchBoxArt {
        let Some(game) = self.game(entry) else {
            return LaunchBoxArt::default();
        };
        LaunchBoxArt {
            cover: launchbox::best(&game.boxes, tags).map(BoxArt::url),
            logo: launchbox::best_logo(&game.logos, game.logo.as_deref(), tags),
            fanart: game.fanart_url(),
            media: launchbox::rank_physical(&game.media, tags),
        }
    }

    /// Look up the entries not looked up against the current index yet.
    /// Returns whether any cover may have changed. Blocking.
    pub(crate) fn match_entries(&self, entries: &[RomEntry]) -> bool {
        let state = self.index.state();
        let revision = state.updated_at;
        let mut changed = false;
        if *self.revision.read() != revision {
            let machines = if revision == 0 {
                MameNames::default()
            } else {
                self.index.mame_names().unwrap_or_default()
            };
            *self.machines.write() = Arc::new(machines);
            *self.revision.write() = revision;
            changed = true;
        }
        if revision == 0 {
            return changed;
        }
        let todo: Vec<(&RomEntry, Option<String>)> = {
            let checked = self.checked.read();
            entries
                .iter()
                .filter_map(|e| {
                    let pin = self.pin_of(&e.app_name);
                    let stale = checked.get(&e.app_name).is_none_or(|c| {
                        c.title != e.title || c.revision != revision || c.pin != pin
                    });
                    stale.then_some((e, pin))
                })
                .collect()
        };
        if todo.is_empty() {
            return changed;
        }
        let mut by_system: HashMap<&str, Vec<(&RomEntry, Option<String>)>> = HashMap::new();
        for (entry, pin) in todo {
            by_system
                .entry(&entry.system)
                .or_default()
                .push((entry, pin));
        }
        let machines = self.machines.read().clone();
        let mut found = Vec::new();
        for (system, entries) in by_system {
            let index = state
                .systems
                .iter()
                .any(|s| s == system)
                .then(|| self.index.load(system))
                .flatten();
            let lookup = index.as_ref().map(Lookup::new);
            for (entry, pin) in entries {
                let machine = lookup_machine(&machines, entry);
                changed |= machine.is_some();
                let title = machine.map_or(entry.title.as_str(), |m| m.name.as_str());
                let game = match pin.as_deref() {
                    Some("none") => None,
                    Some(raw) => raw
                        .parse::<u32>()
                        .ok()
                        .filter(|&id| id > 0)
                        .and_then(|id| {
                            index
                                .as_ref()
                                .and_then(|idx| idx.games.iter().find(|g| g.id == id))
                        })
                        .map(|g| Arc::new(g.clone())),
                    None => lookup
                        .as_ref()
                        .and_then(|l| lookup_game(l, title, entry))
                        .map(|g| Arc::new(g.clone())),
                };
                found.push((
                    entry.app_name.clone(),
                    Checked {
                        title: entry.title.clone(),
                        pin,
                        revision,
                        game,
                    },
                ));
            }
        }
        let mut checked = self.checked.write();
        for (app_name, c) in found {
            changed |=
                c.game.is_some() || checked.get(&app_name).is_some_and(|old| old.game.is_some());
            checked.insert(app_name, c);
        }
        changed
    }

    /// Download the database when due, or always with `force`.
    pub(crate) async fn refresh(&self, force: bool) -> Result<Refreshed> {
        if !self.online {
            if force {
                bail!("LaunchBox's games database can't be downloaded here");
            }
            return Ok(Refreshed::NotDue);
        }
        let _guard = self.refresh_lock.lock().await;
        self.downloading.store(true, Ordering::Relaxed);
        let done = self.index.refresh(&platforms(), force).await;
        self.downloading.store(false, Ordering::Relaxed);
        done
    }

    /// Whether a download would start now, without asking: the index is
    /// due and none runs. Blocking.
    pub(crate) fn is_due(&self) -> bool {
        self.online
            && !self.downloading.load(Ordering::Relaxed)
            && self
                .index
                .state()
                .is_due(&launchbox::table_key(&platforms()), launchbox::now())
    }

    /// The bytes the index takes, if there is one. Blocking.
    pub(crate) fn stored(&self) -> Option<u64> {
        Some(self.index.size()).filter(|n| *n > 0)
    }

    /// Whether the stored LaunchBox index includes physical media entries. Blocking.
    pub(crate) fn has_physical_media(&self) -> bool {
        let state = self.index.state();
        state.has_index() && state.physical_media
    }

    /// Delete the index, after `fs_guard` vetted its folder.
    pub(crate) async fn remove(&self, app: &irori_settings_schema::AppSettings) -> Result<()> {
        let dir = self.index.dir().to_path_buf();
        if dir.exists() {
            irori_core_io::fs_guard::ensure_deletable(&dir, app)?;
        }
        self.index.remove().await
    }

    /// The games of `system` whose names hold `query`. Blocking.
    pub(crate) fn search(&self, system: &str, query: &str, limit: usize) -> Vec<LaunchBoxGame> {
        self.index
            .load(system)
            .map(|index| index.search(query, limit).into_iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl crate::EmulationStore {
    /// LaunchBox's games of `system` whose names hold `query`, each with its
    /// boxes ordered by common regions (used before a ROM is added to the library).
    pub async fn search_launchbox_system(
        &self,
        system: &str,
        query: &str,
    ) -> Result<Vec<LaunchBoxGame>> {
        use anyhow::Context as _;
        let me = self.me.upgrade().context("the store is shutting down")?;
        let system = system.to_string();
        let query = query.to_string();
        let found = irori_core::task::spawn_blocking(move || {
            me.launchbox
                .search(&system, &query, crate::LAUNCHBOX_RESULTS)
        })
        .await
        .context("searching LaunchBox's games stopped")?;
        Ok(found.iter().map(|g| crate::ranked(g, &[])).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_named_has_a_platform() {
        for (_, system) in PLATFORMS {
            assert!(
                irori_engines::systems::get(system).is_some(),
                "{system} is not one of Irori's systems"
            );
        }
        for system in irori_engines::systems::all() {
            assert!(
                PLATFORMS.iter().any(|(_, s)| *s == system.id),
                "{} has no LaunchBox platform",
                system.id
            );
        }
    }

    #[test]
    fn scummvm_lookup_falls_back_to_game_id() {
        let index = irori_extras::launchbox::SystemIndex {
            games: vec![LaunchBoxGame {
                id: 42,
                name: "Blade Runner".into(),
                alternate: Vec::new(),
                boxes: vec![BoxArt {
                    file: "blade-runner.jpg".into(),
                    region: Some("North America".into()),
                    reconstructed: false,
                }],
                logo: None,
                logos: Vec::new(),
                fanart: None,
                media: Vec::new(),
            }],
        };
        let lookup = Lookup::new(&index);
        let entry = RomEntry {
            app_name: "abc123".into(),
            system: "scummvm".into(),
            title: "bladerunner-final-win".into(),
            tags: Vec::new(),
            path: PathBuf::from("/games/bladerunner"),
            discs: Vec::new(),
            size: 0,
            stem: "bladerunner-final-win".into(),
            root: PathBuf::from("/games"),
            exo: None,
            romm: None,
            scummvm: Some(crate::ScummvmMeta {
                target: "bladerunner-final-win".into(),
                from_config: true,
                game_id: Some("bladerunner".into()),
                engine_id: Some("bladerunner".into()),
                config_path: None,
            }),
        };
        let matched = lookup_game(&lookup, &entry.title, &entry);
        assert_eq!(matched.map(|g| g.name.as_str()), Some("Blade Runner"));
    }
}
