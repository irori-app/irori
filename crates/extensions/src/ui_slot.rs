//! Versioned declarative UI slot schema and validator (`docs/EXTENSIONS.md` Section 3.3).
//!
//! Functional extensions never construct GPUI elements directly. They return a
//! small JSON tree validated here for slot capability, nesting depth, node count,
//! and safe `https://` link targets before `crates/ui-kit` renders it natively.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use url::Url;

/// Maximum nesting depth permitted for any extension declarative UI tree.
pub const MAX_SLOT_DEPTH: usize = 6;
/// Maximum total nodes permitted for any extension declarative UI tree.
pub const MAX_SLOT_NODES: usize = 64;
/// Maximum entries in a Big Picture extension shelf.
pub const MAX_SHELF_ENTRIES: usize = 32;
/// Maximum text length for any single declarative string field.
pub const MAX_TEXT_CHARS: usize = 512;

/// Declarative UI host surfaces exposed in Step B.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiSlotKind {
    GameCardBadge,
    GamePageSection,
    BigpictureShelf,
}

impl UiSlotKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameCardBadge => "game_card_badge",
            Self::GamePageSection => "game_page_section",
            Self::BigpictureShelf => "bigpicture_shelf",
        }
    }
}

/// One ordered game entry returned by a `bigpicture_shelf` slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSlotShelfEntry {
    pub runner: String,
    pub app_name: String,
    #[serde(default)]
    pub subtitle: Option<String>,
}

/// Declarative widget node returned by an extension UI slot hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiSlotNode {
    Badge {
        label: String,
        #[serde(default)]
        tone: Option<String>,
    },
    Icon {
        name: String,
    },
    Heading {
        text: String,
    },
    Text {
        text: String,
        #[serde(default)]
        muted: bool,
    },
    Metric {
        label: String,
        value: String,
    },
    Progress {
        label: Option<String>,
        /// Normalized progress value in `[0.0, 1.0]`.
        value: f32,
    },
    Button {
        label: String,
        action_id: String,
    },
    Link {
        label: String,
        href: String,
    },
    Card {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        children: Vec<UiSlotNode>,
    },
    Row {
        #[serde(default)]
        children: Vec<UiSlotNode>,
    },
    Column {
        #[serde(default)]
        children: Vec<UiSlotNode>,
    },
    Shelf {
        title: String,
        #[serde(default)]
        entries: Vec<UiSlotShelfEntry>,
    },
}

/// Validate a declarative slot tree against `slot` surface rules, depth/node caps,
/// and link safety.
pub fn validate_slot_tree(slot: UiSlotKind, root: &UiSlotNode) -> Result<()> {
    let mut node_count = 0usize;
    let mut badge_count = 0usize;
    validate_node(slot, root, 1, &mut node_count, &mut badge_count)
}

fn validate_text(field: &str, value: &str) -> Result<()> {
    if value.chars().count() > MAX_TEXT_CHARS {
        bail!("declarative UI field `{field}` exceeds {MAX_TEXT_CHARS} characters");
    }
    Ok(())
}

fn validate_https_href(href: &str) -> Result<()> {
    let parsed = Url::parse(href).map_err(|e| anyhow::anyhow!("invalid link URL: {e}"))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        bail!("extension links must use https:// with an explicit host");
    }
    Ok(())
}

fn validate_node(
    slot: UiSlotKind,
    node: &UiSlotNode,
    depth: usize,
    node_count: &mut usize,
    badge_count: &mut usize,
) -> Result<()> {
    if depth > MAX_SLOT_DEPTH {
        bail!("declarative UI tree exceeds maximum depth of {MAX_SLOT_DEPTH}");
    }
    *node_count += 1;
    if *node_count > MAX_SLOT_NODES {
        bail!("declarative UI tree exceeds maximum node count of {MAX_SLOT_NODES}");
    }

    match slot {
        UiSlotKind::GameCardBadge => match node {
            UiSlotNode::Badge { label, tone } => {
                *badge_count += 1;
                if *badge_count > 1 {
                    bail!("game_card_badge allows at most 1 badge per extension");
                }
                validate_text("badge.label", label)?;
                if let Some(t) = tone {
                    validate_text("badge.tone", t)?;
                }
                Ok(())
            }
            UiSlotNode::Icon { name } => validate_text("icon.name", name),
            UiSlotNode::Text { text, .. } => validate_text("text.text", text),
            _ => bail!("node type not permitted in game_card_badge slot"),
        },
        UiSlotKind::BigpictureShelf => match node {
            UiSlotNode::Shelf { title, entries } => {
                validate_text("shelf.title", title)?;
                if entries.len() > MAX_SHELF_ENTRIES {
                    bail!("bigpicture_shelf exceeds {MAX_SHELF_ENTRIES} entries");
                }
                for entry in entries {
                    if entry.runner.trim().is_empty() || entry.app_name.trim().is_empty() {
                        bail!("bigpicture_shelf entry requires non-empty runner and app_name");
                    }
                    validate_text("shelf.runner", &entry.runner)?;
                    validate_text("shelf.app_name", &entry.app_name)?;
                    if let Some(sub) = &entry.subtitle {
                        validate_text("shelf.subtitle", sub)?;
                    }
                }
                Ok(())
            }
            _ => bail!("bigpicture_shelf slot requires a root `shelf` node"),
        },
        UiSlotKind::GamePageSection => {
            validate_game_page_node(node, depth, node_count, badge_count)
        }
    }
}

fn validate_game_page_node(
    node: &UiSlotNode,
    depth: usize,
    node_count: &mut usize,
    badge_count: &mut usize,
) -> Result<()> {
    match node {
        UiSlotNode::Badge { label, tone } => {
            validate_text("badge.label", label)?;
            if let Some(t) = tone {
                validate_text("badge.tone", t)?;
            }
        }
        UiSlotNode::Heading { text } => validate_text("heading.text", text)?,
        UiSlotNode::Text { text, .. } => validate_text("text.text", text)?,
        UiSlotNode::Metric { label, value } => {
            validate_text("metric.label", label)?;
            validate_text("metric.value", value)?;
        }
        UiSlotNode::Progress { label, value } => {
            if let Some(l) = label {
                validate_text("progress.label", l)?;
            }
            if !value.is_finite() || !(0.0..=1.0).contains(value) {
                bail!("progress.value must be finite within 0.0..=1.0");
            }
        }
        UiSlotNode::Button { label, action_id } => {
            validate_text("button.label", label)?;
            validate_text("button.action_id", action_id)?;
            if action_id.trim().is_empty() {
                bail!("button.action_id cannot be empty");
            }
        }
        UiSlotNode::Link { label, href } => {
            validate_text("link.label", label)?;
            validate_https_href(href)?;
        }
        UiSlotNode::Card { title, children } => {
            if let Some(t) = title {
                validate_text("card.title", t)?;
            }
            for child in children {
                validate_node(
                    UiSlotKind::GamePageSection,
                    child,
                    depth + 1,
                    node_count,
                    badge_count,
                )?;
            }
        }
        UiSlotNode::Row { children } | UiSlotNode::Column { children } => {
            for child in children {
                validate_node(
                    UiSlotKind::GamePageSection,
                    child,
                    depth + 1,
                    node_count,
                    badge_count,
                )?;
            }
        }
        UiSlotNode::Icon { .. } | UiSlotNode::Shelf { .. } => {
            bail!("node type not permitted in game_page_section slot");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_allowed_slot_trees_and_rejects_disallowed_nodes() {
        let badge = UiSlotNode::Badge {
            label: "14h".into(),
            tone: Some("accent".into()),
        };
        validate_slot_tree(UiSlotKind::GameCardBadge, &badge).unwrap();

        let bad_badge = UiSlotNode::Button {
            label: "Click".into(),
            action_id: "x".into(),
        };
        assert!(validate_slot_tree(UiSlotKind::GameCardBadge, &bad_badge).is_err());

        let section = UiSlotNode::Card {
            title: Some("HowLongToBeat".into()),
            children: vec![
                UiSlotNode::Metric {
                    label: "Main Story".into(),
                    value: "14h".into(),
                },
                UiSlotNode::Progress {
                    label: Some("Completion".into()),
                    value: 0.75,
                },
                UiSlotNode::Link {
                    label: "Details".into(),
                    href: "https://example.org/game/1".into(),
                },
            ],
        };
        validate_slot_tree(UiSlotKind::GamePageSection, &section).unwrap();

        let bad_link = UiSlotNode::Link {
            label: "XSS".into(),
            href: "javascript:alert(1)".into(),
        };
        assert!(validate_slot_tree(UiSlotKind::GamePageSection, &bad_link).is_err());

        let shelf = UiSlotNode::Shelf {
            title: "Short Games".into(),
            entries: vec![UiSlotShelfEntry {
                runner: "steam".into(),
                app_name: "620".into(),
                subtitle: Some("3h".into()),
            }],
        };
        validate_slot_tree(UiSlotKind::BigpictureShelf, &shelf).unwrap();
    }

    #[test]
    fn enforces_depth_and_node_caps() {
        let mut node = UiSlotNode::Text {
            text: "leaf".into(),
            muted: false,
        };
        for _ in 0..MAX_SLOT_DEPTH {
            node = UiSlotNode::Column {
                children: vec![node],
            };
        }
        assert!(validate_slot_tree(UiSlotKind::GamePageSection, &node).is_err());

        let many = UiSlotNode::Column {
            children: (0..MAX_SLOT_NODES)
                .map(|i| UiSlotNode::Text {
                    text: format!("item {i}"),
                    muted: false,
                })
                .collect(),
        };
        assert!(validate_slot_tree(UiSlotKind::GamePageSection, &many).is_err());
    }
}
