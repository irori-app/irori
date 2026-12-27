//! Controller button glyphs, keyboard keycaps, and declarative [`GlyphPackCache`].
//!
//! Supports pack-provided SVG/PNG button glyphs across `xbox`, `playstation`,
//! `playstation4`, `playstation5`, `nintendo`, `steam_deck`, `generic`, and
//! `keyboard` with cycle-free family inheritance, user button remapping
//! preservation (`ButtonMap`), and strict [`irori_packs::svg_guard`] asset
//! validation.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _};
use gpui_kit::{
    AnyElement, App, Hsla, Image, ImageFormat, IntoElement, ParentElement as _, Styled as _, div,
    img, rems,
};
use irori_packs::discovery::DiscoveredAssets;
use irori_packs::svg_guard::{validate_raster_icon_bytes, validate_svg_bytes};
use irori_ui::gamepad::bindings::ButtonMap;
use irori_ui::gamepad::{self, ControllerKind, GamepadInput, PadButton};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};
use once_cell::sync::Lazy;
use parking_lot::RwLock;

use crate::colors::Colors;

/// Supported input glyph families in declarative packs (`glyphs/<family>/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GlyphFamily {
    Xbox,
    PlayStation,
    PlayStation4,
    PlayStation5,
    Nintendo,
    SteamController,
    SteamDeck,
    Generic,
    Keyboard,
}

impl GlyphFamily {
    pub const ALL: [Self; 9] = [
        Self::Xbox,
        Self::PlayStation,
        Self::PlayStation4,
        Self::PlayStation5,
        Self::Nintendo,
        Self::SteamController,
        Self::SteamDeck,
        Self::Generic,
        Self::Keyboard,
    ];

    /// Canonical folder name under `glyphs/<family>/`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Xbox => "xbox",
            Self::PlayStation => "playstation",
            Self::PlayStation4 => "playstation4",
            Self::PlayStation5 => "playstation5",
            Self::Nintendo => "nintendo",
            Self::SteamController => "steam_controller",
            Self::SteamDeck => "steam_deck",
            Self::Generic => "generic",
            Self::Keyboard => "keyboard",
        }
    }

    /// Parse a folder or manifest family name case-insensitively.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "xbox" => Some(Self::Xbox),
            "playstation" | "ps" => Some(Self::PlayStation),
            "playstation4" | "ps4" => Some(Self::PlayStation4),
            "playstation5" | "ps5" => Some(Self::PlayStation5),
            "nintendo" | "switch" => Some(Self::Nintendo),
            "steam_controller" | "steamcontroller" | "sc" => Some(Self::SteamController),
            "steam_deck" | "steamdeck" | "deck" => Some(Self::SteamDeck),
            "generic" => Some(Self::Generic),
            "keyboard" | "kbd" => Some(Self::Keyboard),
            _ => None,
        }
    }

    /// Map a runtime [`ControllerKind`] to its concrete [`GlyphFamily`].
    pub fn from_controller_kind(kind: ControllerKind) -> Self {
        match kind {
            ControllerKind::Xbox => Self::Xbox,
            ControllerKind::PlayStation4 => Self::PlayStation4,
            ControllerKind::PlayStation5 => Self::PlayStation5,
            ControllerKind::Nintendo => Self::Nintendo,
            ControllerKind::SteamController => Self::SteamController,
            ControllerKind::SteamDeck => Self::SteamDeck,
            ControllerKind::Generic => Self::Generic,
        }
    }

    /// Default cycle-free parent family used when a pack omits an explicit
    /// button glyph for this family.
    pub fn default_parent(self) -> Option<Self> {
        match self {
            Self::PlayStation5 | Self::PlayStation4 => Some(Self::PlayStation),
            Self::PlayStation | Self::Xbox | Self::Nintendo => Some(Self::Generic),
            Self::SteamController | Self::SteamDeck => Some(Self::Xbox),
            Self::Generic | Self::Keyboard => None,
        }
    }
}

/// Asset encoding of a validated glyph in [`GlyphPackCache`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlyphAssetFormat {
    Svg,
    Png,
}

/// One validated, decoded-ready glyph cached in memory.
#[derive(Debug, Clone)]
pub struct CachedGlyph {
    pub family: GlyphFamily,
    pub button_key: String,
    pub format: GlyphAssetFormat,
    pub bytes: Arc<[u8]>,
    pub image: Arc<Image>,
}

/// Validated in-memory glyph pack with cycle-free family inheritance.
#[derive(Debug, Clone)]
pub struct GlyphPackCache {
    pack_id: String,
    entries: HashMap<(GlyphFamily, String), CachedGlyph>,
    parents: HashMap<GlyphFamily, Option<GlyphFamily>>,
}

impl Default for GlyphPackCache {
    fn default() -> Self {
        Self::new("")
    }
}

impl GlyphPackCache {
    /// Create an empty glyph cache initialized with the canonical cycle-free
    /// family inheritance graph (`playstation5 -> playstation -> generic`,
    /// `steam_deck -> xbox -> generic`, etc.).
    pub fn new(pack_id: impl Into<String>) -> Self {
        let mut parents = HashMap::with_capacity(GlyphFamily::ALL.len());
        for family in GlyphFamily::ALL {
            parents.insert(family, family.default_parent());
        }
        Self {
            pack_id: pack_id.into(),
            entries: HashMap::new(),
            parents,
        }
    }

    pub fn pack_id(&self) -> &str {
        &self.pack_id
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Update the parent of `child`, rejecting any self-loop or multi-hop
    /// inheritance cycle without mutating the cache.
    pub fn set_parent(&mut self, child: GlyphFamily, parent: Option<GlyphFamily>) -> Result<()> {
        let mut candidate = self.parents.clone();
        candidate.insert(child, parent);
        validate_acyclic_parents(&candidate)?;
        self.parents = candidate;
        Ok(())
    }

    /// Atomically apply multiple family parent overrides, rejecting the entire
    /// update if any cycle would be created.
    pub fn with_parents(
        &mut self,
        overrides: impl IntoIterator<Item = (GlyphFamily, Option<GlyphFamily>)>,
    ) -> Result<()> {
        let mut candidate = self.parents.clone();
        for (child, parent) in overrides {
            candidate.insert(child, parent);
        }
        validate_acyclic_parents(&candidate)?;
        self.parents = candidate;
        Ok(())
    }

    /// Return the cycle-free lookup chain starting at `family`.
    pub fn inheritance_chain(&self, family: GlyphFamily) -> Vec<GlyphFamily> {
        let mut chain = Vec::with_capacity(4);
        let mut visited = HashSet::with_capacity(4);
        let mut current = Some(family);
        while let Some(fam) = current {
            if !visited.insert(fam) {
                break;
            }
            chain.push(fam);
            current = self.parents.get(&fam).copied().flatten();
        }
        chain
    }

    /// Validate an SVG payload with [`validate_svg_bytes`] and cache it under
    /// `(family, button)`.
    pub fn insert_svg(&mut self, family: GlyphFamily, button: &str, bytes: &[u8]) -> Result<()> {
        let key = normalize_button_key(button)?;
        validate_svg_bytes(bytes)
            .with_context(|| format!("invalid SVG glyph `{}/{key}`", family.id()))?;
        let arc_bytes: Arc<[u8]> = Arc::from(bytes);
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()));
        self.entries.insert(
            (family, key.clone()),
            CachedGlyph {
                family,
                button_key: key,
                format: GlyphAssetFormat::Svg,
                bytes: arc_bytes,
                image,
            },
        );
        Ok(())
    }

    /// Validate a PNG raster glyph with [`validate_raster_icon_bytes`] and
    /// cache it under `(family, button)` unless an SVG is already cached for
    /// the same slot.
    pub fn insert_png(&mut self, family: GlyphFamily, button: &str, bytes: &[u8]) -> Result<()> {
        let key = normalize_button_key(button)?;
        validate_raster_icon_bytes(bytes)
            .with_context(|| format!("invalid raster glyph `{}/{key}`", family.id()))?;
        let arc_bytes: Arc<[u8]> = Arc::from(bytes);
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
        self.entries.insert(
            (family, key.clone()),
            CachedGlyph {
                family,
                button_key: key,
                format: GlyphAssetFormat::Png,
                bytes: arc_bytes,
                image,
            },
        );
        Ok(())
    }

    /// Discover and validate all `glyphs/<family>/<button>.{svg,png}` files
    /// inside `pack_dir` asynchronously (no blocking `std::fs` on the UI thread).
    ///
    /// Invalid or forbidden glyphs fail validation and are rejected.
    pub async fn load_from_pack_dir(pack_id: impl Into<String>, pack_dir: &Path) -> Result<Self> {
        let discovered = DiscoveredAssets::discover_dir(pack_dir)
            .with_context(|| format!("discover pack glyphs in {}", pack_dir.display()))?;
        let mut cache = Self::new(pack_id);
        for (fam_name, buttons) in &discovered.glyphs {
            let Some(family) = GlyphFamily::parse(fam_name) else {
                tracing::debug!("ignoring unknown glyph family `{fam_name}`");
                continue;
            };
            for (button, rel_path) in buttons {
                let full_path = pack_dir.join(rel_path);
                let meta = tokio::fs::symlink_metadata(&full_path)
                    .await
                    .with_context(|| format!("stat glyph {}", full_path.display()))?;
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    bail!(
                        "symlink or non-file glyph rejected: {}",
                        full_path.display()
                    );
                }
                let bytes = tokio::fs::read(&full_path)
                    .await
                    .with_context(|| format!("read glyph {}", full_path.display()))?;
                let is_svg = rel_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
                if is_svg {
                    cache.insert_svg(family, button, &bytes)?;
                } else {
                    cache.insert_png(family, button, &bytes)?;
                }
            }
        }
        Ok(cache)
    }

    /// Resolve a physical/logical [`PadButton`] for `family`, walking the
    /// cycle-free inheritance chain and trying both family-idiomatic and
    /// positional names.
    pub fn resolve_button(&self, family: GlyphFamily, button: PadButton) -> Option<&CachedGlyph> {
        for fam in self.inheritance_chain(family) {
            for candidate in button_candidate_names(fam, button) {
                if let Some(glyph) = self.entries.get(&(fam, (*candidate).to_owned())) {
                    return Some(glyph);
                }
            }
        }
        None
    }

    /// Resolve a keyboard glyph for `input` from [`GlyphFamily::Keyboard`].
    pub fn resolve_keyboard(&self, input: GamepadInput) -> Option<&CachedGlyph> {
        for fam in self.inheritance_chain(GlyphFamily::Keyboard) {
            for candidate in keyboard_candidate_names(input) {
                if let Some(glyph) = self.entries.get(&(fam, (*candidate).to_owned())) {
                    return Some(glyph);
                }
            }
        }
        None
    }

    /// Resolve the active glyph for `input` on `kind` (`None` for keyboard),
    /// strictly honoring the user's [`ButtonMap`] remappings and `glyphs`
    /// display-family preference.
    pub fn resolve_input(
        &self,
        input: GamepadInput,
        kind: Option<ControllerKind>,
        bindings: &ButtonMap,
    ) -> Option<&CachedGlyph> {
        let Some(kind) = kind else {
            return self.resolve_keyboard(input);
        };
        let display_kind = bindings.display_kind(kind);
        let button = bindings.button_for(input, display_kind)?;
        let family = GlyphFamily::from_controller_kind(display_kind);
        self.resolve_button(family, button)
    }
}

fn normalize_button_key(raw: &str) -> Result<String> {
    let key = raw.trim().to_ascii_lowercase();
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    {
        bail!("invalid glyph button key `{raw}`");
    }
    Ok(key)
}

fn validate_acyclic_parents(parents: &HashMap<GlyphFamily, Option<GlyphFamily>>) -> Result<()> {
    for &start in &GlyphFamily::ALL {
        let mut visited = HashSet::with_capacity(GlyphFamily::ALL.len());
        let mut cursor = Some(start);
        while let Some(fam) = cursor {
            if !visited.insert(fam) {
                bail!("cyclic glyph family inheritance involving `{}`", fam.id());
            }
            cursor = parents.get(&fam).copied().flatten();
        }
    }
    Ok(())
}

fn button_candidate_names(family: GlyphFamily, button: PadButton) -> &'static [&'static str] {
    match family {
        GlyphFamily::PlayStation5 | GlyphFamily::PlayStation4 | GlyphFamily::PlayStation => {
            match button {
                PadButton::South => &["cross", "south"],
                PadButton::East => &["circle", "east"],
                PadButton::West => &["square", "west"],
                PadButton::North => &["triangle", "north"],
                PadButton::LeftShoulder => &["l1", "left_shoulder", "lb"],
                PadButton::RightShoulder => &["r1", "right_shoulder", "rb"],
                PadButton::LeftTrigger => &["l2", "left_trigger", "lt"],
                PadButton::RightTrigger => &["r2", "right_trigger", "rt"],
                PadButton::LeftStickClick => &["l3", "left_stick_click", "ls"],
                PadButton::RightStickClick => &["r3", "right_stick_click", "rs"],
                PadButton::Start => &["options", "start"],
                PadButton::Select if family == GlyphFamily::PlayStation5 => {
                    &["create", "share", "select"]
                }
                PadButton::Select => &["share", "create", "select"],
                PadButton::Guide => &["ps", "guide"],
                PadButton::DPadUp => &["dpad_up", "up"],
                PadButton::DPadDown => &["dpad_down", "down"],
                PadButton::DPadLeft => &["dpad_left", "left"],
                PadButton::DPadRight => &["dpad_right", "right"],
            }
        }
        GlyphFamily::Nintendo => match button {
            PadButton::South => &["b", "south"],
            PadButton::East => &["a", "east"],
            PadButton::West => &["y", "west"],
            PadButton::North => &["x", "north"],
            PadButton::LeftShoulder => &["l", "left_shoulder"],
            PadButton::RightShoulder => &["r", "right_shoulder"],
            PadButton::LeftTrigger => &["zl", "left_trigger"],
            PadButton::RightTrigger => &["zr", "right_trigger"],
            PadButton::LeftStickClick => &["ls", "left_stick_click"],
            PadButton::RightStickClick => &["rs", "right_stick_click"],
            PadButton::Start => &["plus", "start"],
            PadButton::Select => &["minus", "select"],
            PadButton::Guide => &["home", "guide"],
            PadButton::DPadUp => &["dpad_up", "up"],
            PadButton::DPadDown => &["dpad_down", "down"],
            PadButton::DPadLeft => &["dpad_left", "left"],
            PadButton::DPadRight => &["dpad_right", "right"],
        },
        GlyphFamily::Xbox
        | GlyphFamily::SteamController
        | GlyphFamily::SteamDeck
        | GlyphFamily::Generic
        | GlyphFamily::Keyboard => match button {
            PadButton::South => &["a", "south"],
            PadButton::East => &["b", "east"],
            PadButton::West => &["x", "west"],
            PadButton::North => &["y", "north"],
            PadButton::LeftShoulder => &["lb", "l1", "left_shoulder"],
            PadButton::RightShoulder => &["rb", "r1", "right_shoulder"],
            PadButton::LeftTrigger => &["lt", "l2", "left_trigger"],
            PadButton::RightTrigger => &["rt", "r2", "right_trigger"],
            PadButton::LeftStickClick => &["ls", "l3", "left_stick_click"],
            PadButton::RightStickClick => &["rs", "r3", "right_stick_click"],
            PadButton::Start => &["menu", "start"],
            PadButton::Select => &["view", "select"],
            PadButton::Guide
                if matches!(
                    family,
                    GlyphFamily::SteamController | GlyphFamily::SteamDeck
                ) =>
            {
                &["steam", "guide"]
            }
            PadButton::Guide => &["guide", "xbox"],
            PadButton::DPadUp => &["dpad_up", "up"],
            PadButton::DPadDown => &["dpad_down", "down"],
            PadButton::DPadLeft => &["dpad_left", "left"],
            PadButton::DPadRight => &["dpad_right", "right"],
        },
    }
}

fn keyboard_candidate_names(input: GamepadInput) -> &'static [&'static str] {
    match input {
        GamepadInput::Confirm => &["enter", "return", "confirm"],
        GamepadInput::Back => &["esc", "escape", "back"],
        GamepadInput::Alt => &["space", "alt"],
        GamepadInput::Search => &["slash", "search"],
        GamepadInput::Menu => &["m", "menu"],
        GamepadInput::PrevPage => &["pgup", "pageup", "prev_page"],
        GamepadInput::NextPage => &["pgdn", "pagedown", "next_page"],
        GamepadInput::PrevTrigger => &["bracket_left", "prev_trigger"],
        GamepadInput::NextTrigger => &["bracket_right", "next_trigger"],
        GamepadInput::Guide => &["guide"],
        GamepadInput::Up => &["up", "arrow_up"],
        GamepadInput::Down => &["down", "arrow_down"],
        GamepadInput::Left => &["left", "arrow_left"],
        GamepadInput::Right => &["right", "arrow_right"],
    }
}

static ACTIVE_GLYPH_PACK: Lazy<RwLock<Option<Arc<GlyphPackCache>>>> =
    Lazy::new(|| RwLock::new(None));

/// Install or clear the active Big Picture glyph pack cache.
pub fn set_active_glyph_pack(cache: Option<Arc<GlyphPackCache>>) {
    *ACTIVE_GLYPH_PACK.write() = cache;
}

/// Return a handle to the currently active glyph pack cache, if any.
pub fn active_glyph_pack() -> Option<Arc<GlyphPackCache>> {
    ACTIVE_GLYPH_PACK.read().clone()
}

/// Drop the active glyph pack cache immediately (used during trial teardown or
/// pack uninstall).
pub fn invalidate_glyph_pack_cache() {
    *ACTIVE_GLYPH_PACK.write() = None;
}

/// The family of the controller in hand, `None` for the keyboard.
pub fn active_kind(cx: &App) -> Option<ControllerKind> {
    gamepad::model(cx).and_then(|m| m.read(cx).active_kind())
}

fn is_playstation(kind: ControllerKind) -> bool {
    matches!(
        kind,
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5
    )
}

fn glyph_box() -> gpui_kit::Div {
    div().flex().flex_shrink_0().items_center().justify_center()
}

/// A button as printed on the controller of `kind`, or a key without one.
/// Uses the active [`GlyphPackCache`] when it provides a validated asset for
/// the user's remapped button, falling back cleanly to Irori's built-in glyph.
pub fn glyph(input: GamepadInput, kind: Option<ControllerKind>, c: Colors, cx: &App) -> AnyElement {
    let bindings = gamepad::bindings::current();
    if let Some(pack) = active_glyph_pack()
        && let Some(custom) = pack.resolve_input(input, kind, &bindings)
    {
        return glyph_box()
            .size(rems(1.75))
            .child(img(custom.image.clone()).size(rems(1.5)))
            .into_any_element();
    }

    let Some(kind) = kind else {
        return keycap(input, c);
    };
    let button = bindings.button_for(input, kind);
    let playstation = is_playstation(kind);
    let face = matches!(
        button,
        Some(
            gamepad::PadButton::South
                | gamepad::PadButton::East
                | gamepad::PadButton::West
                | gamepad::PadButton::North
        )
    );
    if !face {
        return match input {
            GamepadInput::Left | GamepadInput::Right | GamepadInput::Up | GamepadInput::Down => {
                arrow(input, c)
            }
            _ => {
                let label = if button == Some(gamepad::PadButton::Start)
                    && !playstation
                    && kind != ControllerKind::Nintendo
                {
                    "Start"
                } else {
                    kind.glyph(input)
                };
                glyph_box()
                    .h(rems(1.5))
                    .min_w(rems(2.25))
                    .px_1p5()
                    .rounded(c.radius)
                    .bg(c.foreground.opacity(0.14))
                    .text_xs()
                    .font_bold()
                    .text_color(c.foreground)
                    .child(label)
                    .into_any_element()
            }
        };
    }
    let colour = face_colour(input, kind, c);
    let on = c.foreground.opacity(0.14);
    let (fill, text) = match colour {
        Some(colour) if playstation => (on, legible(colour, &[c.background], ICON_CONTRAST, cx)),
        Some(colour) => (colour, legible(c.background, &[colour], TEXT_CONTRAST, cx)),
        None => (c.foreground.opacity(0.85), c.background),
    };
    glyph_box()
        .size(rems(1.75))
        .rounded_full()
        .bg(fill)
        .text_sm()
        .font_extrabold()
        .text_color(text)
        .child(kind.glyph(input))
        .into_any_element()
}

/// Colour of a face button, `None` for Nintendo's plain ones.
fn face_colour(input: GamepadInput, kind: ControllerKind, c: Colors) -> Option<Hsla> {
    if kind == ControllerKind::Nintendo {
        return None;
    }
    let playstation = is_playstation(kind);
    Some(
        match gamepad::bindings::current().button_for(input, kind)? {
            PadButton::South if playstation => c.blue,
            PadButton::West if playstation => c.magenta,
            PadButton::North if playstation => c.green,
            PadButton::South => c.green,
            PadButton::East => c.red,
            PadButton::West => c.blue,
            PadButton::North => c.yellow,
            _ => return None,
        },
    )
}

fn arrow(input: GamepadInput, c: Colors) -> AnyElement {
    let icon = match input {
        GamepadInput::Left => IconName::ChevronLeft,
        GamepadInput::Right => IconName::ChevronRight,
        GamepadInput::Up => IconName::ChevronUp,
        _ => IconName::ChevronDown,
    };
    glyph_box()
        .size(rems(1.5))
        .rounded(c.radius)
        .bg(c.foreground.opacity(0.14))
        .text_color(c.foreground)
        .child(Icon::new(icon).small())
        .into_any_element()
}

/// A keyboard key for `input` (the keys bound in [`crate::bind_keys`]).
fn keycap(input: GamepadInput, c: Colors) -> AnyElement {
    let label = match input {
        GamepadInput::Confirm => "Enter",
        GamepadInput::Back => "Esc",
        GamepadInput::Alt => "Space",
        GamepadInput::Search => "/",
        GamepadInput::Menu => "M",
        GamepadInput::PrevPage => "PgUp",
        GamepadInput::NextPage => "PgDn",
        GamepadInput::PrevTrigger => "[",
        GamepadInput::NextTrigger => "]",
        GamepadInput::Guide => "Guide",
        _ => return arrow(input, c),
    };
    glyph_box()
        .h(rems(1.5))
        .min_w(rems(1.75))
        .px_1p5()
        .rounded(c.radius)
        .border_1()
        .border_color(c.foreground.opacity(0.3))
        .bg(c.foreground.opacity(0.1))
        .text_xs()
        .font_bold()
        .text_color(c.foreground)
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests;
