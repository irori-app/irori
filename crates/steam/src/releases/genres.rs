//! Translate Steam tags into a short list of distinct genre names.

/// Map high-signal Steam tag IDs to clean human-readable genre labels.
fn tag_id_to_genre(tag_id: u32) -> Option<&'static str> {
    match tag_id {
        19 => Some("Action"),
        122 => Some("RPG"),
        9 => Some("Strategy"),
        492 => Some("Indie"),
        21 => Some("Adventure"),
        599 => Some("Simulation"),
        1663 => Some("FPS"),
        4231 => Some("Action RPG"),
        3839 | 1667 => Some("Horror"),
        1716 | 3959 => Some("Roguelike"),
        699 => Some("Racing"),
        701 => Some("Sports"),
        1664 => Some("Puzzle"),
        1625 => Some("Platformer"),
        1695 => Some("Open World"),
        1685 => Some("Co-op"),
        3859 => Some("Multiplayer"),
        1662 => Some("Survival"),
        _ => None,
    }
}

pub(super) fn release_genres(tags: Vec<u32>) -> Vec<String> {
    let mut genres = Vec::new();
    for tag_id in tags {
        if let Some(g) = tag_id_to_genre(tag_id)
            && !genres.iter().any(|existing| existing == g)
        {
            genres.push(g.to_string());
            if genres.len() >= 3 {
                break;
            }
        }
    }
    genres
}
