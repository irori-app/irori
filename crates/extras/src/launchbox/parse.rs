//! Reading LaunchBox's `Metadata.xml` as a stream.
//!
//! The file is over half a gigabyte: a flat list of `<Game>`,
//! `<GameAlternateName>` and `<GameImage>` records under `<LaunchBox>`,
//! joined by `DatabaseID`. It is read one event at a time and only what the
//! box art needs is kept: games on the platforms the caller names, their
//! alternate names and their front boxes. Every field is capped, every list
//! is capped, and a run of text without markup longer than
//! [`MAX_TEXT_RUN`] stops the read, so no input makes the reader hold much
//! more than the index it builds.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, BufReader, Read};

use anyhow::{Context as _, Result};
use quick_xml::Reader;
use quick_xml::events::Event;

use irori_core::{GameMode, game_mode};

use super::physical::{may_have_alpha, push_physical_image};
use super::{BoxArt, LaunchBoxDetails, LaunchBoxGame, PhysicalArt, PhysicalKind, SystemIndex};

/// The longest field value kept; longer names and file names are dropped.
pub(super) const MAX_FIELD: usize = 512;
/// The longest game overview kept (bytes); longer ones are truncated cleanly.
const MAX_OVERVIEW: usize = 8192;
/// The most games kept across every platform.
const MAX_GAMES: usize = 400_000;
/// The most boxes kept across every game.
const MAX_BOXES: usize = 1_500_000;
/// The most extra images (screenshots, fanarts, logos) kept across all games.
const MAX_EXTRA_IMAGES: usize = 2_000_000;
/// The most alternate names kept per game.
const MAX_ALTERNATES: usize = 16;
/// The most boxes kept per game.
const MAX_BOXES_PER_GAME: usize = 64;
/// The most screenshots kept per game.
const MAX_SCREENSHOTS_PER_GAME: usize = 12;
/// The most fanarts or logos kept per game.
const MAX_ART_PER_GAME: usize = 8;
/// The most physical media cutouts kept across all games.
const MAX_MEDIA: usize = 1_500_000;
/// The longest run of bytes without a `<`: one text node (an `Overview`) is
/// a few kilobytes; a file with a longer one is not LaunchBox's.
pub(crate) const MAX_TEXT_RUN: usize = 1 << 20;

/// Image types that are the front of a box.
const FRONT: &str = "Box - Front";
const FRONT_RECONSTRUCTED: &str = "Box - Front - Reconstructed";
const CLEAR_LOGO: &str = "Clear Logo";
const FANART_BG: &str = "Fanart - Background";
const SHOT_GAMEPLAY: &str = "Screenshot - Gameplay";
const SHOT_TITLE: &str = "Screenshot - Game Title";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExtraImageKind {
    Logo,
    Fanart,
    Screenshot,
}

/// A record being read.
#[derive(Default)]
struct Record {
    kind: Kind,
    name: String,
    id: Option<u32>,
    platform: String,
    overview: String,
    release_date: String,
    developer: String,
    publisher: String,
    series: String,
    genres: String,
    rating: String,
    cooperative: Option<bool>,
    max_players: Option<u32>,
    file: String,
    image_type: String,
    region: String,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[default]
    Other,
    Game,
    Alternate,
    Image,
}

/// A game kept while reading.
struct Kept {
    system: usize,
    platform: String,
    game: LaunchBoxGame,
    details: LaunchBoxDetails,
}

/// Read `Metadata.xml` from `input`, keeping the games whose LaunchBox
/// platform `platforms` maps to a system id. Returns each system's games
/// that have at least one front box, sorted by name.
#[cfg(test)]
pub fn read(
    input: impl Read,
    platforms: &HashMap<String, String>,
) -> Result<BTreeMap<String, SystemIndex>> {
    read_with_details(input, platforms).map(|(systems, _)| systems)
}

/// Read `Metadata.xml` into both Layer 1 (`SystemIndex` per system) and
/// Layer 2 (`LaunchBoxDetails` per kept game).
pub fn read_with_details(
    input: impl Read,
    platforms: &HashMap<String, String>,
) -> Result<(BTreeMap<String, SystemIndex>, Vec<LaunchBoxDetails>)> {
    let systems: Vec<&String> = {
        let mut s: Vec<&String> = platforms.values().collect();
        s.sort();
        s.dedup();
        s
    };
    let system_of = |platform: &str| {
        platforms
            .get(platform)
            .and_then(|id| systems.iter().position(|s| *s == id))
    };

    let mut reader =
        Reader::from_reader(BufReader::with_capacity(64 * 1024, BoundedRuns::new(input)));
    let mut buf = Vec::with_capacity(8 * 1024);
    let mut depth = 0usize;
    let mut record = Record::default();
    let mut field: Option<&'static str> = None;
    let mut value = String::new();

    let mut acc = Accumulator::default();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .context("LaunchBox's games database isn't valid XML")?;
        match event {
            Event::Start(e) => {
                depth += 1;
                let name = e.local_name();
                match depth {
                    2 => {
                        record = Record {
                            kind: match name.as_ref() {
                                "Game" => Kind::Game,
                                "GameAlternateName" => Kind::Alternate,
                                "GameImage" => Kind::Image,
                                _ => Kind::Other,
                            },
                            ..Default::default()
                        };
                    }
                    3 if record.kind != Kind::Other => {
                        field = wanted_field(record.kind, name.as_ref());
                        value.clear();
                    }
                    _ => {}
                }
            }
            Event::Text(t) if field.is_some() => {
                push_capped_to(&mut value, &t.xml10_content(), field_cap(field));
            }
            Event::CData(t) if field.is_some() => {
                push_capped_to(&mut value, t.as_ref(), field_cap(field));
            }
            Event::GeneralRef(r) if field.is_some() => {
                let cap = field_cap(field);
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    let mut tmp = [0u8; 4];
                    push_capped_to(&mut value, c.encode_utf8(&mut tmp), cap);
                } else if let Some(s) =
                    quick_xml::escape::resolve_predefined_entity(&r.xml10_content())
                {
                    push_capped_to(&mut value, s, cap);
                }
            }
            Event::End(_) => {
                if depth == 3
                    && let Some(f) = field.take()
                {
                    assign_field(&mut record, f, &value);
                } else if depth == 2 {
                    let done = std::mem::take(&mut record);
                    acc.finish(done, &system_of);
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    Ok(acc.into_outputs(&systems))
}

fn field_cap(field: Option<&'static str>) -> usize {
    if field == Some("overview") {
        MAX_OVERVIEW
    } else {
        MAX_FIELD
    }
}

fn assign_field(record: &mut Record, f: &'static str, value: &str) {
    let v = value.trim();
    if f == "overview" {
        if !v.is_empty() {
            record.overview = v.to_owned();
        }
        return;
    }
    // A non-overview field at the cap was cut: better nothing than a wrong name.
    if value.len() >= MAX_FIELD {
        return;
    }
    match f {
        "name" => record.name = v.to_owned(),
        "id" => record.id = v.parse().ok(),
        "platform" => record.platform = v.to_owned(),
        "release_date" => record.release_date = v.to_owned(),
        "developer" => record.developer = v.to_owned(),
        "publisher" => record.publisher = v.to_owned(),
        "series" => record.series = v.to_owned(),
        "genres" => record.genres = v.to_owned(),
        "rating" => record.rating = v.to_owned(),
        "cooperative" => record.cooperative = parse_xml_bool(v),
        "max_players" => record.max_players = v.parse().ok(),
        "file" => record.file = v.to_owned(),
        "type" => record.image_type = v.to_owned(),
        "region" => record.region = v.to_owned(),
        _ => {}
    }
}

fn parse_xml_bool(s: &str) -> Option<bool> {
    if s.eq_ignore_ascii_case("true") {
        Some(true)
    } else if s.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

fn parse_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() >= 10 {
        let prefix = s.get(..10)?;
        let b = prefix.as_bytes();
        if b[0..4].iter().all(u8::is_ascii_digit)
            && b[4] == b'-'
            && b[5..7].iter().all(u8::is_ascii_digit)
            && b[7] == b'-'
            && b[8..10].iter().all(u8::is_ascii_digit)
        {
            return Some(prefix.to_owned());
        }
    }
    if s.len() == 4 && s.bytes().all(|c| c.is_ascii_digit()) {
        return Some(s.to_owned());
    }
    None
}

fn parse_rating(raw: &str) -> Option<u8> {
    let val: f64 = raw.trim().parse().ok()?;
    if !val.is_finite() || val <= 0.0 || val > 5.0 {
        return None;
    }
    let scaled = (val * 20.0).round() as i64;
    u8::try_from(scaled.clamp(1, 100)).ok()
}

fn parse_genres(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(';') {
        let trimmed = part.trim();
        if !trimmed.is_empty() && !out.iter().any(|g: &String| g.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn parse_game_modes(cooperative: Option<bool>, max_players: Option<u32>) -> Vec<GameMode> {
    let mut modes = Vec::new();
    if max_players.is_some_and(|n| n >= 1) {
        modes.push(GameMode::Single);
    }
    if max_players.is_some_and(|n| n > 1) {
        modes.push(GameMode::Local);
    }
    if cooperative == Some(true) {
        modes.push(GameMode::Coop);
    }
    game_mode::normalized(modes)
}

/// The field of a `kind` record an element holds, if it is one we keep.
fn wanted_field(kind: Kind, element: &str) -> Option<&'static str> {
    match (kind, element) {
        (Kind::Game, "Name") | (Kind::Alternate, "AlternateName") => Some("name"),
        (Kind::Game, "Platform") => Some("platform"),
        (Kind::Game, "Overview") => Some("overview"),
        (Kind::Game, "ReleaseDate") => Some("release_date"),
        (Kind::Game, "Developer") => Some("developer"),
        (Kind::Game, "Publisher") => Some("publisher"),
        (Kind::Game, "Series") => Some("series"),
        (Kind::Game, "Genres") => Some("genres"),
        (Kind::Game, "CommunityRating") => Some("rating"),
        (Kind::Game, "Cooperative") => Some("cooperative"),
        (Kind::Game, "MaxPlayers") => Some("max_players"),
        (Kind::Image, "FileName") => Some("file"),
        (Kind::Image, "Type") => Some("type"),
        (Kind::Image, "Region") => Some("region"),
        (_, "DatabaseID") => Some("id"),
        _ => None,
    }
}

pub(super) fn push_capped(value: &mut String, s: &str) {
    push_capped_to(value, s, MAX_FIELD);
}

fn push_capped_to(value: &mut String, s: &str, cap: usize) {
    if value.len() >= cap {
        return;
    }
    for c in s.chars() {
        if value.len() + c.len_utf8() > cap {
            if cap == MAX_FIELD {
                // Marks short fields as cut so assign_field drops them cleanly.
                while value.len() < cap {
                    value.push(' ');
                }
            }
            return;
        }
        value.push(c);
    }
}

fn add_alternate(game: &mut LaunchBoxGame, name: String) {
    if !name.is_empty()
        && name != game.name
        && game.alternate.len() < MAX_ALTERNATES
        && !game.alternate.contains(&name)
    {
        game.alternate.push(name);
    }
}

fn push_extra_image(kept: &mut Kept, kind: ExtraImageKind, file: String) -> bool {
    let mut added = false;
    match kind {
        ExtraImageKind::Logo => {
            if kept.game.logo.is_none() {
                kept.game.logo = Some(file.clone());
                added = true;
            }
            if kept.details.logos.len() < MAX_ART_PER_GAME && !kept.details.logos.contains(&file) {
                kept.details.logos.push(file);
                added = true;
            }
        }
        ExtraImageKind::Fanart => {
            if kept.game.fanart.is_none() {
                kept.game.fanart = Some(file.clone());
                added = true;
            }
            if kept.details.fanarts.len() < MAX_ART_PER_GAME
                && !kept.details.fanarts.contains(&file)
            {
                kept.details.fanarts.push(file);
                added = true;
            }
        }
        ExtraImageKind::Screenshot => {
            if kept.details.screenshots.len() < MAX_SCREENSHOTS_PER_GAME
                && !kept.details.screenshots.contains(&file)
            {
                kept.details.screenshots.push(file);
                added = true;
            }
        }
    }
    added
}

/// An image's file name as LaunchBox's image server serves it: one plain
/// name, so it can't make the address point anywhere else.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Default)]
struct Accumulator {
    games: HashMap<u32, Kept>,
    elsewhere: HashSet<u32>,
    early_boxes: Vec<(u32, BoxArt)>,
    early_media: Vec<(u32, PhysicalArt)>,
    early_extra_images: Vec<(u32, ExtraImageKind, String)>,
    early_names: Vec<(u32, String)>,
    boxes: usize,
    media: usize,
    extra_images: usize,
}

impl Accumulator {
    fn finish(&mut self, record: Record, system_of: &dyn Fn(&str) -> Option<usize>) {
        let Some(id) = record.id else { return };
        match record.kind {
            Kind::Game => self.finish_game(id, record, system_of),
            Kind::Alternate => {
                if let Some(kept) = self.games.get_mut(&id) {
                    add_alternate(&mut kept.game, record.name);
                } else if !self.elsewhere.contains(&id) && self.early_names.len() < MAX_GAMES {
                    self.early_names.push((id, record.name));
                }
            }
            Kind::Image => self.finish_image(id, record),
            Kind::Other => {}
        }
    }

    fn finish_game(&mut self, id: u32, record: Record, system_of: &dyn Fn(&str) -> Option<usize>) {
        if record.name.is_empty() || self.games.contains_key(&id) {
            return;
        }
        match system_of(&record.platform) {
            Some(system) if self.games.len() < MAX_GAMES => {
                let details = LaunchBoxDetails {
                    id,
                    overview: (!record.overview.is_empty()).then_some(record.overview),
                    release_date: parse_date(&record.release_date),
                    developer: (!record.developer.is_empty()).then_some(record.developer),
                    publisher: (!record.publisher.is_empty()).then_some(record.publisher),
                    series: (!record.series.is_empty()).then_some(record.series),
                    genres: parse_genres(&record.genres),
                    game_modes: parse_game_modes(record.cooperative, record.max_players),
                    rating: parse_rating(&record.rating),
                    screenshots: Vec::new(),
                    fanarts: Vec::new(),
                    logos: Vec::new(),
                };
                self.games.insert(
                    id,
                    Kept {
                        system,
                        platform: record.platform,
                        game: LaunchBoxGame {
                            id,
                            name: record.name,
                            alternate: Vec::new(),
                            boxes: Vec::new(),
                            logo: None,
                            fanart: None,
                            media: Vec::new(),
                        },
                        details,
                    },
                );
            }
            _ => {
                self.elsewhere.insert(id);
            }
        }
    }

    fn finish_image(&mut self, id: u32, record: Record) {
        if !plain_file_name(&record.file) || self.elsewhere.contains(&id) {
            return;
        }
        match record.image_type.as_str() {
            FRONT | FRONT_RECONSTRUCTED => {
                if self.boxes >= MAX_BOXES {
                    return;
                }
                let art = BoxArt {
                    file: record.file,
                    region: Some(record.region).filter(|r| !r.is_empty()),
                    reconstructed: record.image_type == FRONT_RECONSTRUCTED,
                };
                if let Some(kept) = self.games.get_mut(&id) {
                    if kept.game.boxes.len() < MAX_BOXES_PER_GAME {
                        kept.game.boxes.push(art);
                        self.boxes += 1;
                    }
                } else {
                    self.early_boxes.push((id, art));
                    self.boxes += 1;
                }
            }
            CLEAR_LOGO => self.record_extra_image(id, ExtraImageKind::Logo, record.file),
            FANART_BG => self.record_extra_image(id, ExtraImageKind::Fanart, record.file),
            SHOT_GAMEPLAY | SHOT_TITLE => {
                self.record_extra_image(id, ExtraImageKind::Screenshot, record.file)
            }
            other => {
                if let Some(kind) = PhysicalKind::from_xml(other)
                    && may_have_alpha(&record.file)
                    && self.media < MAX_MEDIA
                {
                    let art = PhysicalArt {
                        file: record.file,
                        region: Some(record.region).filter(|r| !r.is_empty()),
                        kind,
                    };
                    if let Some(kept) = self.games.get_mut(&id) {
                        if push_physical_image(&kept.platform, &mut kept.game.media, art) {
                            self.media += 1;
                        }
                    } else {
                        self.early_media.push((id, art));
                        self.media += 1;
                    }
                }
            }
        }
    }

    fn record_extra_image(&mut self, id: u32, kind: ExtraImageKind, file: String) {
        if self.extra_images >= MAX_EXTRA_IMAGES {
            return;
        }
        if let Some(kept) = self.games.get_mut(&id) {
            if push_extra_image(kept, kind, file) {
                self.extra_images += 1;
            }
        } else {
            self.early_extra_images.push((id, kind, file));
            self.extra_images += 1;
        }
    }

    fn into_outputs(
        mut self,
        systems: &[&String],
    ) -> (BTreeMap<String, SystemIndex>, Vec<LaunchBoxDetails>) {
        for (id, art) in self.early_boxes {
            if let Some(kept) = self.games.get_mut(&id)
                && kept.game.boxes.len() < MAX_BOXES_PER_GAME
            {
                kept.game.boxes.push(art);
            }
        }
        for (id, art) in self.early_media {
            if let Some(kept) = self.games.get_mut(&id) {
                push_physical_image(&kept.platform, &mut kept.game.media, art);
            }
        }
        for (id, kind, file) in self.early_extra_images {
            if let Some(kept) = self.games.get_mut(&id) {
                push_extra_image(kept, kind, file);
            }
        }
        for (id, name) in self.early_names {
            if let Some(kept) = self.games.get_mut(&id) {
                add_alternate(&mut kept.game, name);
            }
        }

        let mut out: BTreeMap<String, SystemIndex> = BTreeMap::new();
        let mut details = Vec::new();
        for kept in self.games.into_values() {
            if !kept.details.is_empty() {
                details.push(kept.details);
            }
            if kept.game.boxes.is_empty() {
                continue;
            }
            out.entry(systems[kept.system].clone())
                .or_default()
                .games
                .push(kept.game);
        }
        for index in out.values_mut() {
            index
                .games
                .sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        }
        (out, details)
    }
}

/// A reader that fails once more than [`MAX_TEXT_RUN`] bytes pass without a
/// `<`, which bounds the size of any one event the XML reader buffers.
pub(super) struct BoundedRuns<R> {
    inner: R,
    run: usize,
}

impl<R> BoundedRuns<R> {
    pub(super) fn new(inner: R) -> Self {
        Self { inner, run: 0 }
    }
}

impl<R: Read> Read for BoundedRuns<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(out)?;
        let read = &out[..n];
        // The run this read ends, and the one it leaves open.
        let first = read.iter().position(|b| *b == b'<').unwrap_or(n);
        let longest = self.run + first;
        self.run = match read.iter().rposition(|b| *b == b'<') {
            Some(last) => n - last - 1,
            None => longest,
        };
        if longest > MAX_TEXT_RUN || self.run > MAX_TEXT_RUN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a text in LaunchBox's games database is far too long",
            ));
        }
        Ok(n)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FIXTURE: &str = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>Super Mario Bros. 3</Name>
    <Overview>Bowser &amp; his children are back.</Overview>
    <DatabaseID>10</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
    <Genres />
  </Game>
  <Game>
    <Name>Sonic &amp; Knuckles</Name>
    <DatabaseID>20</DatabaseID>
    <Platform>Sega Genesis</Platform>
  </Game>
  <Game>
    <Name>Halo: Combat Evolved</Name>
    <DatabaseID>1</DatabaseID>
    <Platform>Windows</Platform>
  </Game>
  <Game>
    <Name>Boxless</Name>
    <DatabaseID>30</DatabaseID>
    <Platform>Nintendo Entertainment System</Platform>
  </Game>
  <Platform><Name>Nintendo Entertainment System</Name></Platform>
  <GameAlternateName>
    <AlternateName>Super Mario Bros. 3 (Famicom)</AlternateName>
    <DatabaseID>10</DatabaseID>
    <Region>Japan</Region>
  </GameAlternateName>
  <GameAlternateName>
    <AlternateName>Halo 1</AlternateName>
    <DatabaseID>1</DatabaseID>
  </GameAlternateName>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>aaaa-1111.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
    <CRC32>1</CRC32>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>bbbb-2222.png</FileName>
    <Type>Box - Front</Type>
    <Region>Japan</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cccc-3333.png</FileName>
    <Type>Box - Front - Reconstructed</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>dddd-4444.png</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>../escape.png</FileName>
    <Type>Box - Front</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>eeee-5555.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>Europe</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>1</DatabaseID>
    <FileName>ffff-6666.jpg</FileName>
    <Type>Box - Front</Type>
  </GameImage>
</LaunchBox>"#;

    pub(crate) fn platforms() -> HashMap<String, String> {
        [
            ("Nintendo Entertainment System", "nes"),
            ("Nintendo Famicom Disk System", "nes"),
            ("Sega Genesis", "genesis"),
        ]
        .into_iter()
        .map(|(p, s)| (p.to_string(), s.to_string()))
        .collect()
    }

    #[test]
    fn keeps_front_boxes_of_the_named_platforms() {
        let out = read(FIXTURE.as_bytes(), &platforms()).unwrap();
        assert_eq!(out.keys().collect::<Vec<_>>(), ["genesis", "nes"]);

        let nes = &out["nes"].games;
        // "Boxless" has no box and Halo is on a platform nobody asked for.
        assert_eq!(nes.len(), 1);
        let smb3 = &nes[0];
        assert_eq!(smb3.id, 10);
        assert_eq!(smb3.name, "Super Mario Bros. 3");
        assert_eq!(smb3.alternate, ["Super Mario Bros. 3 (Famicom)"]);
        let files: Vec<&str> = smb3.boxes.iter().map(|b| b.file.as_str()).collect();
        // The screenshot and the file name with a path are left out.
        assert_eq!(files, ["aaaa-1111.jpg", "bbbb-2222.png", "cccc-3333.png"]);
        assert_eq!(smb3.boxes[0].region.as_deref(), Some("North America"));
        assert!(!smb3.boxes[0].reconstructed);
        assert_eq!(smb3.boxes[2].region, None);
        assert!(smb3.boxes[2].reconstructed);

        // Entities are read.
        assert_eq!(out["genesis"].games[0].name, "Sonic & Knuckles");
    }

    #[test]
    fn images_listed_before_their_game_still_join_it() {
        let xml = r#"<LaunchBox>
  <GameImage><DatabaseID>7</DatabaseID><FileName>x.png</FileName><Type>Box - Front</Type></GameImage>
  <GameAlternateName><AlternateName>Rockman</AlternateName><DatabaseID>7</DatabaseID></GameAlternateName>
  <Game><Name>Mega Man</Name><DatabaseID>7</DatabaseID><Platform>Nintendo Famicom Disk System</Platform></Game>
</LaunchBox>"#;
        let out = read(xml.as_bytes(), &platforms()).unwrap();
        let game = &out["nes"].games[0];
        assert_eq!(game.boxes.len(), 1);
        assert_eq!(game.alternate, ["Rockman"]);
    }

    #[test]
    fn cut_fields_are_dropped() {
        let long = "A".repeat(MAX_FIELD + 10);
        let xml = format!(
            "<LaunchBox><Game><Name>{long}</Name><DatabaseID>1</DatabaseID>\
             <Platform>Sega Genesis</Platform></Game>\
             <GameImage><DatabaseID>1</DatabaseID><FileName>a.png</FileName>\
             <Type>Box - Front</Type></GameImage></LaunchBox>"
        );
        let out = read(xml.as_bytes(), &platforms()).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn a_text_without_end_stops_the_read() {
        let mut xml = String::from("<LaunchBox><Game><Overview>");
        xml.push_str(&"x".repeat(MAX_TEXT_RUN + 1));
        xml.push_str("</Overview></Game></LaunchBox>");
        let err = read(xml.as_bytes(), &platforms()).unwrap_err();
        assert!(format!("{err:#}").contains("far too long"), "{err:#}");
    }

    #[test]
    fn bounded_runs_count_across_reads() {
        let data = b"<a>xxxx<b>yy";
        let mut r = BoundedRuns::new(io::BufReader::with_capacity(3, &data[..]));
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);
        // "b>yy" since the last `<`.
        assert_eq!(r.run, 4);
    }

    #[test]
    fn broken_xml_is_an_error() {
        assert!(read("<LaunchBox><Game></LaunchBox>".as_bytes(), &platforms()).is_err());
    }
}
