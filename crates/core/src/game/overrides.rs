//! Per-game user overrides (`GameOverrides`), bulk metadata edits
//! (`MetadataEdit`), artwork slot tombstones (`ArtSlotKind`), and links
//! (`GameLink`).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::GameInfo;

/// Validate a single filename (no path separators, NUL bytes, or `.`/`..`).
pub fn valid_track_filename(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return None;
    }
    Some(trimmed)
}

/// Normalize an optional main-track filename to a trimmed single filename.
pub fn sanitize_track_filename(raw: Option<&str>) -> Option<String> {
    raw.and_then(valid_track_filename).map(str::to_owned)
}

/// Canonical artwork slot identifier for explicit per-slot tombstones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtSlotKind {
    Cover,
    Square,
    Wide,
    Background,
    Logo,
    Icon,
}

impl ArtSlotKind {
    /// All six artwork slots in canonical display order.
    pub const ALL: [Self; 6] = [
        Self::Cover,
        Self::Square,
        Self::Wide,
        Self::Background,
        Self::Logo,
        Self::Icon,
    ];
}

/// Per-game metadata kept by the launcher itself (not the store).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameOverrides {
    pub title: Option<String>,
    pub art_cover: Option<String>,
    pub art_square: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_wide: Option<String>,
    pub art_background: Option<String>,
    pub art_logo: Option<String>,
    /// Optional physical-media cutout override for emulated games:
    /// `Some("")` hides automatic cartridge/disc art, `Some(url_or_path)` replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_media: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_icon: Option<String>,
    /// Slots the user explicitly cleared, preventing automatic or bulk artwork
    /// fill (and learned `StoreFacts` gaps) from repopulating them until the
    /// user chooses new art or resets artwork overrides.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cleared_art: BTreeSet<ArtSlotKind>,
    /// The game's modes as the user set them, replacing what stores and
    /// wikis say (an empty list says the game has none of them).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::game_mode::lenient_option"
    )]
    pub game_modes: Option<Vec<crate::GameMode>>,
    /// How this copy joins other stores' copies of the game in one library
    /// entry, as the user decided: `Some(key)` joins the game with that
    /// `GameId::key()`, `Some("")` keeps it apart from copies Irori would
    /// match by itself, `None` lets Irori match it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<String>,
    /// The user picked this copy as the one its entry plays and installs
    /// (an installed copy still goes first).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default_copy: bool,
    /// Web pages the user keeps with the game (a wiki, a mod site, a
    /// guide), in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<GameLink>,
    /// The developer as the user wrote it, replacing the store's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    /// The publisher as the user wrote it, replacing the store's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    /// The genres as the user listed them, replacing the store's and the
    /// store page's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genres: Option<Vec<String>>,
    /// Local preview video chosen by the user (never synced across devices).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_video: Option<String>,
    /// Local theme music chosen by the user (never synced across devices).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_audio: Option<String>,
    /// Filename of the track to play first when `preview_audio` is a folder
    /// (local-only, never synced across devices).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_audio_main_track: Option<String>,
    /// When true, leave the game off Big Picture's Home shelves while keeping
    /// it visible and searchable in Library.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_from_home: bool,
    /// Optional custom sort title override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_title: Option<String>,
    /// Optional local description override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional local release date override (`YYYY`, `YYYY-MM`, or `YYYY-MM-DD`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// Optional franchise/series override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Optional theme tags override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub themes: Option<Vec<String>>,
    /// Optional critic score override (0..=100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critic_score: Option<u8>,
    /// Optional age ratings override (e.g. `ESRB:M`, `PEGI:18`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_ratings: Option<Vec<String>>,
}

/// A change of several games' details at once ("Edit details…"): each part
/// `None` leaves that detail as it is, `Some(None)` gives it back to the
/// store, `Some(Some(_))` sets it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataEdit {
    pub developer: Option<Option<String>>,
    pub publisher: Option<Option<String>>,
    pub genres: Option<Option<Vec<String>>>,
}

impl MetadataEdit {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Apply it to one game's overrides.
    pub fn apply(&self, o: &mut GameOverrides) {
        let text = |v: &Option<String>| {
            v.as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        if let Some(v) = &self.developer {
            o.developer = text(v);
        }
        if let Some(v) = &self.publisher {
            o.publisher = text(v);
        }
        if let Some(v) = &self.genres {
            o.genres = v.as_ref().map(|list| {
                let mut out: Vec<String> = Vec::new();
                for g in list.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(g)) {
                        out.push(g.to_string());
                    }
                }
                out
            });
        }
    }
}

impl GameOverrides {
    /// Whether any field replaces the store's value.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Update `preview_audio` and clear `preview_audio_main_track` whenever
    /// the path changes or is cleared.
    pub fn set_preview_audio(&mut self, next: Option<String>) {
        let cleaned = next.and_then(|s| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        if self.preview_audio != cleaned {
            self.preview_audio = cleaned;
            self.preview_audio_main_track = None;
        }
    }

    /// Set `preview_audio_main_track` to a sanitized single filename, or `None`.
    pub fn set_preview_audio_main_track(&mut self, next: Option<&str>) {
        self.preview_audio_main_track = sanitize_track_filename(next);
    }

    /// Whether the user explicitly cleared `slot` so automatic or bulk artwork
    /// fill will not repopulate it.
    pub fn is_art_cleared(&self, slot: ArtSlotKind) -> bool {
        self.cleared_art.contains(&slot)
    }

    /// Whether display fields (title or art overrides) would change `game`.
    pub fn would_change_display(&self, game: &GameInfo) -> bool {
        self.title.as_deref().is_some_and(|t| t != game.title)
            || self
                .art_cover
                .as_deref()
                .is_some_and(|c| game.art_cover.as_deref() != Some(c))
            || self
                .art_square
                .as_deref()
                .is_some_and(|s| game.art_square.as_deref() != Some(s))
            || self
                .art_wide
                .as_deref()
                .is_some_and(|w| game.art_wide.as_deref() != Some(w))
            || self
                .art_background
                .as_deref()
                .is_some_and(|b| game.art_background.as_deref() != Some(b))
            || self
                .art_logo
                .as_deref()
                .is_some_and(|l| game.art_logo.as_deref() != Some(l))
            || self
                .art_icon
                .as_deref()
                .is_some_and(|i| game.art_icon.as_deref() != Some(i) || !game.custom_art_icon)
            || self.art_media.as_deref().is_some_and(|m| {
                let trimmed = m.trim();
                if trimmed.is_empty() {
                    !game.art_media.is_empty()
                } else {
                    game.art_media.len() != 1
                        || game.art_media.first().map(String::as_str) != Some(trimmed)
                }
            })
    }

    /// Whether [`Self::apply_metadata`] would modify `game`.
    pub fn would_change_metadata(&self, game: &GameInfo) -> bool {
        self.developer
            .as_deref()
            .is_some_and(|d| game.developer.as_deref() != Some(d))
            || self
                .publisher
                .as_deref()
                .is_some_and(|p| game.publisher.as_deref() != Some(p))
            || self.genres.as_ref().is_some_and(|g| *g != game.genres)
    }

    /// Lay the user's details over `game`'s: developer, publisher, genres.
    pub fn apply_metadata(&self, game: &mut GameInfo) {
        if let Some(d) = &self.developer {
            game.developer = Some(d.clone());
        }
        if let Some(p) = &self.publisher {
            game.publisher = Some(p.clone());
        }
        if let Some(g) = &self.genres {
            game.genres = g.clone();
        }
    }
}

/// A web page the user keeps with a game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct GameLink {
    /// What the user calls it; empty shows the page's host.
    pub name: String,
    /// An `https://` or `http://` address.
    pub url: String,
}

impl GameLink {
    /// A link to `url` named `name`, when `url` is a web address (a bare
    /// host gets `https://`). Names and addresses are trimmed.
    pub fn new(name: &str, url: &str) -> Option<Self> {
        let url = url.trim();
        let url = if url.contains("://") {
            url.to_owned()
        } else {
            format!("https://{url}")
        };
        let lower = url.to_ascii_lowercase();
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))?;
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let valid = host.contains('.')
            && !host.starts_with('.')
            && !url.chars().any(|c| c.is_whitespace() || c.is_control());
        valid.then(|| Self {
            name: name.trim().to_owned(),
            url,
        })
    }

    /// The name to show: the user's, else the page's host without `www.`.
    pub fn label(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let rest = self
            .url
            .split_once("://")
            .map_or(self.url.as_str(), |(_, r)| r);
        let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        host.strip_prefix("www.").unwrap_or(host).to_owned()
    }
}
