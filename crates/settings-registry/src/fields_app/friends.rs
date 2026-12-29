//! The compact Friends window lives under Appearance > Interface.
use super::{FieldSpec, Toggle, ui};
use crate::types::{Condition, when};

const GROUP: &str = "settings.group.friends";
const ENABLED: &[Condition] = &[when(
    "iroriUi.friendsBubble",
    true,
    "settings.requires.friends_bubble",
)];

pub(in super::super) const FRIENDS: &[FieldSpec] = &[
    ui(
        "iroriUi.friendsBubble",
        "settings.field.ui_friends_bubble.label",
        GROUP,
        Toggle,
    )
    .tooltip("settings.field.ui_friends_bubble.tip")
    .keywords(&[
        "friends",
        "desktop",
        "chat",
        "Steam",
        "Xbox",
        "Battle.net",
        "Aurelia",
    ]),
    ui(
        "iroriUi.friendsBubbleMinimized",
        "settings.field.ui_friends_bubble_minimized.label",
        GROUP,
        Toggle,
    )
    .requires(ENABLED)
    .tooltip("settings.field.ui_friends_bubble_minimized.tip")
    .keywords(&["friends", "bubble", "minimize", "background"]),
    ui(
        "iroriUi.friendsBubbleAvatar",
        "settings.field.ui_friends_bubble_avatar.label",
        GROUP,
        Toggle,
    )
    .requires(ENABLED)
    .tooltip("settings.field.ui_friends_bubble_avatar.tip")
    .keywords(&["friends", "bubble", "privacy", "notification"]),
    ui(
        "iroriUi.friendsBubbleArt",
        "settings.field.ui_friends_bubble_art.label",
        GROUP,
        Toggle,
    )
    .requires(ENABLED)
    .keywords(&["friends", "bubble", "covers", "artwork"]),
];
