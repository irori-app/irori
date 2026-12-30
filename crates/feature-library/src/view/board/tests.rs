use super::*;
use crate::filter::{CategoryFilter, ViewFilter};

#[test]
fn first_matching_layout_tracks_active_filters_and_width() {
    let scene: irori_ui::pack_theme::scenes::Scene = serde_json::from_str(include_str!(
        "../../../../packs/examples/prisma-library.json"
    ))
    .unwrap();
    let doc = scene.prepare("desktop.library").unwrap();
    let mut f = ViewFilter::default();
    let which = |f: &ViewFilter, width| {
        let chosen = selected_layout(&doc, f, width)?;
        doc.cards
            .as_ref()?
            .layouts
            .iter()
            .position(|l| std::ptr::eq(l, chosen))
    };
    assert_eq!(which(&f, 31.), None);
    assert_eq!(which(&f, 32.), Some(3));
    f.platform = Some(irori_core::InstallPlatform::Linux);
    assert_eq!(which(&f, 70.), Some(2));
    f.categories.insert(CategoryFilter::Named("Arcade".into()));
    assert_eq!(which(&f, 70.), Some(1));
    f.favourites_only = true;
    assert_eq!(which(&f, 70.), Some(0));
    f.favourites_only = false;
    f.categories.clear();
    f.smart_categories.insert("Arcade".into());
    assert_eq!(which(&f, 70.), Some(1));
    f.ext_collections.insert("favourites".into());
    assert_eq!(which(&f, 70.), Some(0));
}
