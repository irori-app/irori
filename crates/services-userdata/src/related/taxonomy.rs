//! Gameplay term taxonomy for related-games matching: separates umbrella terms,
//! mood/aesthetic tie-breakers, and canonical gameplay families.

/// Umbrella terms too broad to establish gameplay similarity on their own.
const BROAD_TERMS: &[&str] = &[
    "action",
    "adventure",
    "indie",
    "casual",
    "singleplayer",
    "single player",
    "free to play",
    "early access",
    "multiplayer",
    "co op",
    "online co op",
    "local co op",
    "controller",
    "full controller support",
    "2d",
    "3d",
];

/// Theme, aesthetic, or mood tags that refine ranking as a tie-breaker but
/// never establish gameplay similarity on their own (preventing e.g. a
/// bullet-hell roguelite from matching an extraction horror game purely on
/// "Survival" + "Horror").
const MOOD_TERMS: &[&str] = &[
    "horror",
    "survival",
    "survival horror",
    "psychological horror",
    "dark",
    "dark fantasy",
    "gore",
    "violent",
    "blood",
    "lovecraftian",
    "pixel graphics",
    "retro",
    "anime",
    "stylized",
    "cartoon",
    "colorful",
    "cute",
    "atmospheric",
    "great soundtrack",
    "story rich",
    "difficult",
    "hardcore",
    "replay value",
    "fast paced",
    "short",
    "relaxing",
    "cozy",
    "funny",
    "comedy",
    "sci fi",
    "science fiction",
    "cyberpunk",
    "fantasy",
    "medieval",
    "post apocalyptic",
    "zombies",
    "space",
    "futuristic",
    "mystery",
    "female protagonist",
    "character customization",
    "procedural generation",
    "permadeath",
    "crafting",
    "loot",
    "choices matter",
    "multiple endings",
];

pub(super) fn is_broad_term(folded: &str) -> bool {
    BROAD_TERMS.contains(&folded)
}

pub(super) fn is_mood_term(folded: &str) -> bool {
    MOOD_TERMS.contains(&folded)
}

/// Broad genre or structural umbrellas that should not qualify a gameplay match
/// on their own when paired only with another umbrella (for example "RPG" +
/// "Strategy" or "Open World" + "Exploration" linking an open-world 3D comedy
/// platformer to a medieval action-RPG).
pub(super) fn is_umbrella_genre(folded: &str) -> bool {
    matches!(
        folded,
        "rpg"
            | "role playing"
            | "role playing rpg"
            | "strategy"
            | "simulation"
            | "combat"
            | "arcade"
            | "open world"
            | "sandbox"
            | "exploration"
            | "third person"
            | "first person"
    )
}

/// Broad genre families that represent a real primary genre pillar (unlike
/// structural tags such as "Open World", "Exploration", or "Combat"), so
/// pairing one with "Open World" or matching theme/setting (e.g. Open World +
/// RPG + Fantasy/Medieval) qualifies even when a game's top tags lack a narrow
/// subgenre tag like "Souls-like" or "Action RPG".
pub(super) fn is_genre_pillar(family: &str) -> bool {
    matches!(family, "rpg" | "action_adventure" | "strategy")
}

/// Core gameplay families distinct enough that when a candidate's primary
/// identity belongs to one of these and the source game does not share it at
/// all, the candidate should be penalized as a cross-genre mismatch.
pub(super) fn is_exclusive_primary_family(family: &str) -> bool {
    matches!(
        family,
        "platformer"
            | "puzzle"
            | "racing"
            | "sports"
            | "rhythm"
            | "visual_novel"
            | "deckbuilder"
            | "builder_sim"
            | "bullet_hell"
            | "fps"
            | "tactics"
    )
}

/// Tone tags that indicate lighthearted/playful games, used to dampen false
/// ties against grim/serious games.
pub(super) fn is_lighthearted_mood(folded: &str) -> bool {
    matches!(
        folded,
        "comedy" | "funny" | "cartoon" | "cute" | "cozy" | "colorful" | "relaxing"
    )
}

/// Tone tags that indicate dark/grim games.
pub(super) fn is_dark_mood(folded: &str) -> bool {
    matches!(
        folded,
        "dark fantasy"
            | "dark"
            | "horror"
            | "survival horror"
            | "psychological horror"
            | "gore"
            | "blood"
            | "lovecraftian"
    )
}

/// Distinct subgenres narrow enough to qualify a related game on a single
/// mutual Top-4 Steam tag hit.
pub(super) fn is_ultra_specific_family(family: &str) -> bool {
    matches!(
        family,
        "bullet_hell"
            | "soulslike"
            | "metroidvania"
            | "deckbuilder"
            | "builder_sim"
            | "rhythm"
            | "visual_novel"
            | "stealth"
            | "fighting"
            | "racing"
    )
}

/// Map folded gameplay tags/genres into canonical gameplay families so
/// closely related descriptors (such as "Action Roguelike", "Roguelite" and
/// "Bullet Heaven", or "Bullet Hell" and "Top-Down Shooter") match cleanly
/// across different stores and tag vocabularies.
pub(super) fn gameplay_family(folded: &str) -> Option<&'static str> {
    match folded {
        "roguelike" | "roguelite" | "action roguelike" | "traditional roguelike" => {
            Some("roguelike")
        }
        "bullet hell" | "bullet heaven" | "survivors like" | "survivorslike" | "horde survival"
        | "auto shooter" | "shoot em up" | "shmup" | "twin stick shooter" | "top down shooter"
        | "arena shooter" => Some("bullet_hell"),
        "souls like" | "soulslike" => Some("soulslike"),
        "metroidvania" | "search action" => Some("metroidvania"),
        "rpg" | "role playing" | "role playing rpg" | "action rpg" | "arpg" | "jrpg" | "crpg"
        | "mmorpg" | "party based rpg" | "turn based rpg" | "dungeon crawler" => Some("rpg"),
        "action adventure" => Some("action_adventure"),
        "tactics"
        | "tactical"
        | "tactical rpg"
        | "turn based tactics"
        | "turn based strategy"
        | "turn based strategy tbs"
        | "turn based combat"
        | "strategy rpg"
        | "hex grid" => Some("tactics"),
        "deckbuilder"
        | "deckbuilding"
        | "deck building"
        | "card battler"
        | "card game"
        | "roguelike deckbuilder"
        | "trading card game" => Some("deckbuilder"),
        "fps"
        | "first person shooter"
        | "boomer shooter"
        | "looter shooter"
        | "tactical shooter"
        | "hero shooter"
        | "extraction shooter" => Some("fps"),
        "third person shooter" | "cover shooter" => Some("third_person_shooter"),
        "platformer"
        | "2d platformer"
        | "3d platformer"
        | "precision platformer"
        | "puzzle platformer"
        | "collectathon" => Some("platformer"),
        "fighting" | "2d fighter" | "3d fighter" | "arena fighter" | "beat em up"
        | "spectacle fighter" | "hack and slash" => Some("fighting"),
        "stealth" | "immersive sim" => Some("stealth"),
        "open world" | "open world survival craft" | "sandbox" => Some("open_world"),
        "racing" | "driving" | "kart racing" | "offroad" | "combat racing" | "sim racing" => {
            Some("racing")
        }
        "puzzle" | "logic" | "sokoban" | "point click" | "point and click" | "escape room"
        | "hidden object" | "match 3" => Some("puzzle"),
        "strategy" | "rts" | "real time strategy" | "grand strategy" | "4x" | "tower defense"
        | "auto battler" => Some("strategy"),
        "city builder" | "colony sim" | "base building" | "management" | "tycoon"
        | "automation" | "farming sim" | "life sim" | "dating sim" | "simulation" => {
            Some("builder_sim")
        }
        "visual novel" | "interactive fiction" | "choose your own adventure" => {
            Some("visual_novel")
        }
        "rhythm" | "music" => Some("rhythm"),
        "sports" | "football" | "soccer" | "basketball" | "skateboarding" | "golf" | "fishing" => {
            Some("sports")
        }
        _ => None,
    }
}
