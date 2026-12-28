//! Resolve a fixed group list once for the active theme. Local settings win.
//! Existing shelf expansion handles empty groups and suppressed extensions.
use super::{BpShelfSlot, BpUserOverrides, ResolvedBpPack, ShelfKind};
use irori_core::settings::UiPrefs;
use irori_packs::{
    PackManifest,
    home::HomeSizing,
    regions::{Home, Shelf},
};

pub(super) fn apply(
    resolved: &mut ResolvedBpPack,
    manifest: &PackManifest,
    ui: &UiPrefs,
    overrides: &BpUserOverrides,
) {
    if !ui.pack_layout.home_regions {
        return;
    }
    let Some(bp) = manifest.bigpicture.as_ref() else {
        return;
    };
    let Ok(Some(home)) = Home::read(bp) else {
        return;
    };
    if overrides.layout.is_none() {
        resolved.sizing = HomeSizing {
            density: home.density,
            height: home.hero,
        };
    }
    if overrides.shelves.is_some() || ui.big_picture_shelves.is_some() {
        return;
    }
    resolved.shelves.clear();
    resolved.shelves.extend(
        home.rows
            .iter()
            .filter(|r| !r.hidden)
            .map(|r| match r.shelf {
                Shelf::Installed => BpShelfSlot::Native(ShelfKind::Installed),
                Shelf::ContinuePlaying => BpShelfSlot::Native(ShelfKind::ContinuePlaying),
                Shelf::Collections => BpShelfSlot::AllCollections,
                Shelf::Extensions => BpShelfSlot::AllExtensionShelves,
            }),
    );
}
