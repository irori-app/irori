//! UI slot identifiers on the extension worker boundary.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Declarative UI host surfaces exposed to functional extensions.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UiSlotKind {
    GameCardBadge,
    GamePageSection,
    SidebarPage,
    BigpictureShelf,
    Named { slot_id: String },
}

impl UiSlotKind {
    pub fn is_valid_named_id(id: &str) -> bool {
        (1..=48).contains(&id.len())
            && id.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
            })
    }

    pub fn named(slot_id: impl Into<String>) -> Result<Self> {
        let slot_id = slot_id.into();
        ensure!(
            Self::is_valid_named_id(&slot_id),
            "named ui_slot id `{slot_id}` must match [a-z0-9_.-]{{1,48}}"
        );
        Ok(Self::Named { slot_id })
    }

    pub fn as_str(&self) -> Cow<'_, str> {
        match self {
            Self::GameCardBadge => Cow::Borrowed("game_card_badge"),
            Self::GamePageSection => Cow::Borrowed("game_page_section"),
            Self::SidebarPage => Cow::Borrowed("sidebar_page"),
            Self::BigpictureShelf => Cow::Borrowed("bigpicture_shelf"),
            Self::Named { slot_id } => Cow::Owned(format!("slot:{slot_id}")),
        }
    }

    pub fn is_interactive(&self) -> bool {
        matches!(
            self,
            Self::GamePageSection | Self::SidebarPage | Self::Named { .. }
        )
    }
}

impl Serialize for UiSlotKind {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_str())
    }
}

impl<'de> Deserialize<'de> for UiSlotKind {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "game_card_badge" => Ok(Self::GameCardBadge),
            "game_page_section" => Ok(Self::GamePageSection),
            "sidebar_page" => Ok(Self::SidebarPage),
            "bigpicture_shelf" => Ok(Self::BigpictureShelf),
            other => {
                if let Some(slot_id) = other.strip_prefix("slot:")
                    && Self::is_valid_named_id(slot_id)
                {
                    return Ok(Self::Named {
                        slot_id: slot_id.to_owned(),
                    });
                }
                Err(serde::de::Error::custom(format!(
                    "unknown ui_slot `{other}`"
                )))
            }
        }
    }
}
