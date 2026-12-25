//! Pure slot metadata, override helpers, and file-type validation for the
//! per-game Artwork settings panel.

use std::path::Path;

use gpui_kit::SharedString;
use irori_core::{ArtSlotKind, GameInfo, GameOverrides, Runner};
use irori_extras::launchbox::{PhysicalMedium, medium_for_system};
use irori_ui::art_picker::ArtSlot;
use irori_ui::i18n::t;

/// The art slots managed by the per-game Artwork panel.
pub(crate) const SLOTS: [ArtSlot; 5] = [
    ArtSlot::Cover,
    ArtSlot::Wide,
    ArtSlot::Background,
    ArtSlot::Logo,
    ArtSlot::Icon,
];

/// Whether a user screenshot makes sense for `slot`.
///
/// Opaque 16:9 screenshots are never usable as transparent Logos or square
/// desktop Icons, so only Cover, Wide cover, and Background offer the picker.
pub(crate) fn accepts_screenshot(slot: ArtSlot) -> bool {
    matches!(slot, ArtSlot::Cover | ArtSlot::Wide | ArtSlot::Background)
}

/// Whether `runner` comes from local entries rather than an online store
/// catalog (so reset/cache copy avoids referring to "the store").
pub(crate) fn is_local_runner(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Sideload | Runner::Emulation | Runner::Launchers
    )
}

/// Map a UI [`ArtSlot`] to its persistent [`ArtSlotKind`].
pub(crate) const fn slot_kind(slot: ArtSlot) -> ArtSlotKind {
    match slot {
        ArtSlot::Cover => ArtSlotKind::Cover,
        ArtSlot::Wide => ArtSlotKind::Wide,
        ArtSlot::Background => ArtSlotKind::Background,
        ArtSlot::Logo => ArtSlotKind::Logo,
        ArtSlot::Icon => ArtSlotKind::Icon,
    }
}

/// Clear the art overrides managed by this panel (including physical media and
/// any cleared-slot tombstones) while keeping title, square art, game modes,
/// and all other overrides intact.
pub(crate) fn clear_all_art(overrides: &GameOverrides) -> GameOverrides {
    let mut next = overrides.clone();
    next.art_cover = None;
    next.art_wide = None;
    next.art_background = None;
    next.art_logo = None;
    next.art_media = None;
    next.art_icon = None;
    next.cleared_art.clear();
    next
}

/// Explicitly clear `slot` so auto-filled art is removed and stays empty on
/// future automatic or bulk artwork lookups.
pub(crate) fn clear_auto_slot(overrides: &GameOverrides, slot: ArtSlot) -> GameOverrides {
    let mut next = overrides.clone();
    match slot {
        ArtSlot::Cover => next.art_cover = None,
        ArtSlot::Wide => next.art_wide = None,
        ArtSlot::Background => next.art_background = None,
        ArtSlot::Logo => next.art_logo = None,
        ArtSlot::Icon => next.art_icon = None,
    }
    next.cleared_art.insert(slot_kind(slot));
    next
}

/// Count how many managed art slots currently carry a custom override (`File`,
/// `Web`, or a physical-media override).
pub(crate) fn custom_count(
    overrides: &GameOverrides,
    store: Option<&GameInfo>,
    from_exe: bool,
    has_exe_icon: bool,
) -> usize {
    let slot_count = SLOTS
        .into_iter()
        .filter(|&slot| {
            matches!(
                source_with_exe(overrides, store, slot, from_exe, has_exe_icon),
                Source::File | Source::Web
            )
        })
        .count();
    slot_count + usize::from(overrides.art_media.is_some())
}

/// Whether `path` has an extension that can carry cutout transparency (`.png` or `.webp`).
pub(crate) fn is_physical_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("webp"))
}

/// Effective physical-media candidates shown for an emulated game after
/// applying `overrides.art_media`.
pub(crate) fn effective_physical_media(
    overrides: &GameOverrides,
    store: Option<&GameInfo>,
) -> Vec<String> {
    match overrides.art_media.as_deref() {
        Some(v) if v.trim().is_empty() => Vec::new(),
        Some(v) => vec![v.trim().to_owned()],
        None => store.map(|g| g.art_media.clone()).unwrap_or_default(),
    }
}

/// Whether the optional physical-media override row should appear in
/// `Game Settings -> Artwork`.
pub(crate) fn show_physical_media_row(runner: Runner, enabled: bool) -> bool {
    enabled && runner == Runner::Emulation
}

/// Console-aware label for the physical-media override row.
pub(crate) fn physical_media_label(system: Option<&str>) -> SharedString {
    match system.and_then(medium_for_system) {
        Some(PhysicalMedium::Cartridge) => t("settings.art.media_cartridge"),
        Some(PhysicalMedium::Disc) => t("settings.art.media_disc"),
        None => t("settings.art.media_either"),
    }
}

/// Image formats the art store reads for non-icon slots.
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
/// Formats accepted by the Icon slot (regular images, `.ico`, and Windows `.exe`).
const ICON_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "ico", "exe"];

/// Where a slot's art comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Store,
    /// Filled automatically into `StoreFacts` (not provided by the native store).
    Auto,
    /// Extracted automatically from the game's Windows `.exe`.
    Program,
    /// A local file (picked, extracted from an `.exe`, or a screenshot).
    File,
    /// An address on the web (SteamGridDB or web search).
    Web,
    None,
}

/// The override field holding `slot`.
pub(crate) fn override_of(o: &GameOverrides, slot: ArtSlot) -> Option<&str> {
    match slot {
        ArtSlot::Cover => o.art_cover.as_deref(),
        ArtSlot::Wide => o.art_wide.as_deref(),
        ArtSlot::Background => o.art_background.as_deref(),
        ArtSlot::Logo => o.art_logo.as_deref(),
        ArtSlot::Icon => o.art_icon.as_deref(),
    }
}

/// Canonical form for comparing two art references so a local path and its
/// `file://` URL (as `SideloadStore` exposes it) compare equal.
pub(crate) fn canonical_art(value: &str) -> String {
    let trimmed = value.trim();
    if let Ok(parsed) = url::Url::parse(trimmed)
        && parsed.scheme() == "file"
        && let Ok(path) = parsed.to_file_path()
    {
        return path.to_string_lossy().into_owned();
    }
    trimmed.to_string()
}

/// The store's own art for `slot`.
///
/// For sideloaded apps, `SideloadStore` mirrors `background_art` into
/// `art_square` when `cover_art` is empty so grid tiles still have a fallback.
/// Read `art_cover` directly here so clearing Cover in "Edit app" does not
/// bleed the background image into the Cover slot.
pub(crate) fn store_art(game: &GameInfo, slot: ArtSlot) -> Option<&str> {
    match slot {
        ArtSlot::Cover if game.runner() == irori_core::Runner::Sideload => {
            game.art_cover.as_deref()
        }
        ArtSlot::Cover => game.cover_art(),
        ArtSlot::Wide => game.art_wide.as_deref(),
        ArtSlot::Background => game.art_background.as_deref(),
        ArtSlot::Logo => game.art_logo.as_deref(),
        ArtSlot::Icon => game.art_icon.as_deref(),
    }
    .filter(|s| !s.is_empty())
}

/// `overrides` with `slot` set to `value`. A value equal to the store's art
/// (or empty) removes the override, so later store changes apply again.
pub(crate) fn with_art(
    overrides: &GameOverrides,
    store: Option<&GameInfo>,
    slot: ArtSlot,
    value: Option<String>,
) -> GameOverrides {
    let original = store.and_then(|g| store_art(g, slot)).map(canonical_art);
    let value = value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && Some(canonical_art(v)) != original);
    let mut next = overrides.clone();
    if value.is_some() {
        next.cleared_art.remove(&slot_kind(slot));
    }
    match slot {
        ArtSlot::Cover => next.art_cover = value,
        ArtSlot::Wide => next.art_wide = value,
        ArtSlot::Background => next.art_background = value,
        ArtSlot::Logo => next.art_logo = value,
        ArtSlot::Icon => next.art_icon = value,
    }
    next
}

/// Where the art shown for `slot` comes from (non-exe-aware form).
#[cfg(test)]
pub(crate) fn source(overrides: &GameOverrides, store: Option<&GameInfo>, slot: ArtSlot) -> Source {
    source_with_exe(overrides, store, slot, false, false)
}

/// Where the art shown for `slot` comes from, accounting for `from_exe` on
/// `ArtSlot::Icon`.
pub(crate) fn source_with_exe(
    overrides: &GameOverrides,
    store: Option<&GameInfo>,
    slot: ArtSlot,
    from_exe: bool,
    has_exe_icon: bool,
) -> Source {
    source_with_auto(overrides, store, slot, from_exe, has_exe_icon, false)
}

/// Where the art shown for `slot` comes from, accounting for `from_exe` on
/// `ArtSlot::Icon`, auto-filled `StoreFacts` art, and explicit `cleared_art`
/// tombstones.
pub(crate) fn source_with_auto(
    overrides: &GameOverrides,
    store: Option<&GameInfo>,
    slot: ArtSlot,
    from_exe: bool,
    has_exe_icon: bool,
    has_auto_art: bool,
) -> Source {
    let cleared = overrides.is_art_cleared(slot_kind(slot));
    match override_of(overrides, slot) {
        Some(v) if v.starts_with("http://") || v.starts_with("https://") => Source::Web,
        Some(_) => Source::File,
        None if slot == ArtSlot::Icon
            && !cleared
            && from_exe
            && has_exe_icon
            && store.is_none_or(|g| {
                g.runner() != irori_core::Runner::Sideload || store_art(g, ArtSlot::Icon).is_none()
            }) =>
        {
            Source::Program
        }
        None if store.and_then(|g| store_art(g, slot)).is_some() => Source::Store,
        None if !cleared && has_auto_art => Source::Auto,
        None => Source::None,
    }
}

/// Whether a picked file is an image the art store can show.
pub(crate) fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether a picked file is accepted by the Icon slot (images, `.ico`, or `.exe`).
pub(crate) fn is_icon_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ICON_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether `path` is a Windows executable whose embedded icon can be extracted.
pub(crate) fn is_exe(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

pub(crate) fn slot_id(slot: ArtSlot) -> &'static str {
    match slot {
        ArtSlot::Cover => "cover",
        ArtSlot::Wide => "wide",
        ArtSlot::Background => "background",
        ArtSlot::Logo => "logo",
        ArtSlot::Icon => "icon",
    }
}

pub(crate) fn slot_label(slot: ArtSlot) -> SharedString {
    match slot {
        ArtSlot::Cover => t("settings.art.cover"),
        ArtSlot::Wide => t("settings.art.wide"),
        ArtSlot::Background => t("settings.art.background"),
        ArtSlot::Logo => t("settings.art.logo"),
        ArtSlot::Icon => t("settings.art.icon"),
    }
}

pub(crate) fn slot_hint(slot: ArtSlot) -> SharedString {
    match slot {
        ArtSlot::Cover => t("settings.art.cover_hint"),
        ArtSlot::Wide => t("settings.art.wide_hint"),
        ArtSlot::Background => t("settings.art.background_hint"),
        ArtSlot::Logo => t("settings.art.logo_hint"),
        ArtSlot::Icon => t("settings.art.icon_hint"),
    }
}
