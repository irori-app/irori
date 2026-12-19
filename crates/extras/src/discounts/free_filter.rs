//! DLC and add-on filtering for keyless free-to-claim giveaways across Epic,
//! GamerPower, and ITAD.

const DLC_FREEBIE_MARKERS: &[&str] = &[
    "costume pack",
    "starter pack",
    "skin pack",
    "character pack",
    "weapon pack",
    "booster pack",
    "item pack",
    "cosmetic pack",
    "expansion pack",
    "season pass",
    "soundtrack",
    "in-game item",
    "in-game loot",
    "in-game content",
    "add-on",
];

fn contains_ascii_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    let mut start = 0;
    while let Some(pos) = haystack.get(start..).and_then(|s| s.find(needle)) {
        let abs = start + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_ok = abs + nlen == bytes.len() || !bytes[abs + nlen].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + nlen;
    }
    false
}

/// True when an Epic Games `offerType` represents an add-on/DLC rather than a
/// standalone game.
pub(crate) fn is_epic_addon_offer(offer_type: Option<&str>) -> bool {
    matches!(
        offer_type,
        Some("ADD_ON" | "DLC" | "VIRTUAL_CURRENCY" | "CONSUMABLE")
    )
}

/// True when a giveaway title or description clearly identifies DLC, a starter
/// pack, cosmetics, or soundtrack instead of a base game.
pub(crate) fn is_dlc_freebie(title: &str, extra: &str) -> bool {
    for text in [title, extra] {
        let lower = text.to_ascii_lowercase();
        if contains_ascii_word(&lower, "dlc")
            || contains_ascii_word(&lower, "addon")
            || DLC_FREEBIE_MARKERS.iter().any(|m| lower.contains(m))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_epic_addons_and_dlc_freebies_but_keeps_base_games() {
        assert!(is_epic_addon_offer(Some("ADD_ON")));
        assert!(is_epic_addon_offer(Some("DLC")));
        assert!(!is_epic_addon_offer(Some("BASE_GAME")));
        assert!(!is_epic_addon_offer(None));

        assert!(is_dlc_freebie("Apex Legends Starter Pack", ""));
        assert!(is_dlc_freebie("Fighter Costume Pack", ""));
        assert!(is_dlc_freebie("Game X - DLC", ""));
        assert!(is_dlc_freebie("Free Loot", "Claim this in-game item"));
        assert!(!is_dlc_freebie("Hades II", "Full roguelike game"));
        assert!(!is_dlc_freebie(
            "Endling - Extinction is Forever",
            "Adventure"
        ));
    }
}
