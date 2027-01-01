//! Reversible extension filters on the active library view.
use gpui_kit::App;

/// A transient view of a collection. Preserve the user's other filters.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CollectionPreset {
    pub label: String,
    pub selected: bool,
    key: String,
    revision: u64,
}

pub(super) fn collection_presets(cx: &App) -> Vec<CollectionPreset> {
    let Some(model) = irori_library::active_filters(cx) else {
        return Vec::new();
    };
    let selected = &model.read(cx).filter().ext_collections;
    let (revision, collections) = irori_ui::hooks::addons::ext_collections_with_rev(cx);
    collections
        .iter()
        .take(12)
        .map(|c| CollectionPreset {
            label: format!("{} · {}", c.ext_id, c.name),
            selected: selected.contains(&c.key),
            key: c.key.clone(),
            revision,
        })
        .collect()
}

pub(super) fn toggle_collection_preset(preset: CollectionPreset, cx: &mut App) {
    if !collection_presets(cx).contains(&preset) {
        return;
    }
    let Some(model) = irori_library::active_filters(cx) else {
        return;
    };
    model.update(cx, |m, cx| {
        m.update(
            |filter| {
                if !filter.ext_collections.remove(&preset.key) {
                    filter.ext_collections.insert(preset.key);
                }
            },
            cx,
        )
    });
}
