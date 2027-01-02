use super::*;
#[test]
fn clipboard_roundtrip_excludes_history_and_rejects_private_text() {
    let mut p = Panel::default();
    p.tiles.push(Tile::new(Source::Selection));
    p.desk.search.trigger = Trigger::Sidebar;
    p.snapshots.push(p.snapshot());
    p.base = Some(Box::new(p.snapshot()));
    let text = encode(&p).unwrap();
    assert_eq!(decode(&text), Some(p.snapshot()));
    assert!(!text.contains("snapshots"));
    assert!(!text.contains("\"base\""));
    assert!(decode(&" ".repeat(131073)).is_none());
    p.tiles[0].layout.folder = "file:///home/demo".into();
    assert!(encode(&p).is_err());
}
#[test]
fn rejects_invalid_nested_layout() {
    let mut p = Panel::default();
    p.tiles.push(Tile::new(Source::Clock));
    p.snapshots.push(p.snapshot());
    p.snapshots[0].tiles[0].layout.cell = Some(36);
    assert!(decode(&serde_json::to_string(&p).unwrap()).is_none());
    p.snapshots.clear();
    p.desk.search.lines = 1;
    assert!(decode(&serde_json::to_string(&p).unwrap()).is_none());
}
