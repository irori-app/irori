use super::*;
use irori_packs::share::studio::widgets_edit::stage_link as link;

#[test]
fn every_zone_combination_keeps_the_native_collection_reachable() {
    for bits in 0..(1 << ZONES.len()) {
        let mut panel = Panel::default();
        for (i, pane) in ZONES.into_iter().enumerate() {
            if bits & (1 << i) != 0 {
                let mut tile = Tile::new(Source::Clock);
                tile.layout.zone = pane.zone().unwrap();
                panel.tiles.push(tile);
            }
        }
        for size in [20, 25, 30] {
            let panes = layout(&panel, size);
            assert_eq!(panes.len(), panel.tiles.len() + 1);
            let area: u32 = panes
                .values()
                .map(|v| u32::from(v[2]) * u32::from(v[3]))
                .sum();
            assert_eq!(area, 10000);
            panel.desk.stage = Some(Box::new(Stage {
                panes,
                ..Stage::default()
            }));
            assert!(panel.valid(), "{bits} at {size}%");
            let stage = panel.desk.stage.as_ref().unwrap();
            assert!(stage.fits(&panel, 100., 48.));
            assert!(!stage.fits(&panel, 20., 10.));
        }
    }
}

#[test]
fn linking_a_copy_reuses_the_source_and_preserves_each_fallback() {
    let mut p = Panel::default();
    let mut reserved = Tile::new(Source::News);
    reserved.id = "part-1".into();
    p.tiles.extend([reserved, Tile::new(Source::Clock)]);
    assert_eq!(link(&mut p, 1), Some(2));
    assert_eq!(link(&mut p, 2), Some(3));
    assert!(p.valid());
    assert_eq!(p.tiles[1].id, "part-2");
    let saved = p.snapshot();
    p.tiles[1].parts = Tile::new(Source::Playtime).parts;
    p.tiles[2].layout.zone = Zone::Right;
    let mut resolved = p.clone();
    resolved.expand_links();
    assert_eq!(resolved.tiles[2].layout.zone, Zone::Right);
    assert_eq!(resolved.tiles[2].parts, p.tiles[1].parts);
    assert_eq!(resolved.tiles[3].parts, p.tiles[1].parts);
    p.tiles.remove(1);
    p.expand_links();
    assert_eq!(p.tiles[1].parts, saved.tiles[2].parts);
    p.restore(saved.clone());
    assert_eq!(p.snapshot(), saved);
    p.tiles.resize(LIMIT, Tile::new(Source::Clock));
    assert_eq!(link(&mut p, 1), None);
}
