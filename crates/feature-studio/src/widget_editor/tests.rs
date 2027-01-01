use super::*;
#[test]
fn move_preserves_nested_blocks_and_ignores_invalid_drops() {
    let mut tiles: Vec<_> = SOURCES.into_iter().take(LIMIT).map(Tile::new).collect();
    tiles[0].parts.push(Part::new(Source::Text));
    let original = tiles.clone();
    move_tile(&mut tiles, 0, LIMIT - 1);
    assert_eq!(tiles.last(), original.first());
    move_tile(&mut tiles, 0, LIMIT);
    move_tile(&mut tiles, LIMIT, 0);
    move_tile(&mut tiles, LIMIT - 1, 0);
    assert_eq!(tiles, original);
}
