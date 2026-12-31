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

/// Declarative UI host surfaces exposed to functional extensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiSlotKind {
    GameCardBadge,
    GamePageSection,
    SidebarPage,
    BigpictureShelf,
}

impl UiSlotKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameCardBadge => "game_card_badge",
            Self::GamePageSection => "game_page_section",
            Self::SidebarPage => "sidebar_page",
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
    Transfer,
    Chart {
        label: String,
        values: Vec<u16>,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Summary {
        source: String,
        collection: String,
    },
    Shortcut {
        source: String,
        command: String,
    },
    Cover {
        collection: String,
        index: u8,
        #[serde(default)]
        hero: bool,
    },
    Guide {
        label: String,
        steps: Vec<String>,
        action_id: String,
    },
    List {
        children: Vec<UiSlotNode>,
    },
    Grid {
        columns: u8,
        children: Vec<UiSlotNode>,
    },
    Command {
        label: String,
        action_id: String,
    },
    Toggle {
        label: String,
        checked: bool,
        action_id: String,
    },
    Input {
        label: String,
        action_id: String,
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

/// Context payload passed to `ui.slot` hooks for `game_page_section`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePageSlotPayload {
    pub slot: UiSlotKind,
    pub runner: String,
    pub app_name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_app_id: Option<String>,
    pub os: String,
}

impl UiSlotNode {
    /// Only call on validated, depth-limited trees. Never evaluates JavaScript.
    pub fn controls(&self) -> Vec<&Self> {
        fn visit<'a>(node: &'a UiSlotNode, out: &mut Vec<&'a UiSlotNode>) {
            match node {
                UiSlotNode::Guide { .. }
                | UiSlotNode::Command { .. }
                | UiSlotNode::Toggle { .. }
                | UiSlotNode::Input { .. }
                | UiSlotNode::Button { .. } => out.push(node),
                UiSlotNode::Grid { children, .. }
                | UiSlotNode::List { children }
                | UiSlotNode::Row { children }
                | UiSlotNode::Column { children }
                | UiSlotNode::Card { children, .. } => {
                    for child in children {
                        visit(child, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        visit(self, &mut out);
        out
    }
}

/// Context payload passed to `ui.action` hooks when a user clicks a declarative button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiActionPayload {
    pub slot: UiSlotKind,
    pub action_id: String,
    pub game: GamePageSlotPayload,
}

/// Validated result returned by a `ui.action` hook.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UiActionOutcome {
    /// Optional replacement declarative tree for the owning extension's slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<UiSlotNode>,
    /// Optional bounded text to copy to the user's clipboard on explicit click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_text: Option<String>,
    /// Optional short status notice to display after the action completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Validate a declarative slot tree against `slot` surface rules, depth/node caps,
/// and link safety.
pub fn validate_slot_tree(slot: UiSlotKind, root: &UiSlotNode) -> Result<()> {
    let mut node_count = 0usize;
    let mut badge_count = 0usize;
    validate_node(slot, root, 1, &mut node_count, &mut badge_count)?;
    if slot == UiSlotKind::SidebarPage {
        let mut seen = std::collections::BTreeSet::new();
        let mut special = std::collections::BTreeSet::new();
        for node in root.controls() {
            match node {
                UiSlotNode::Guide { action_id, .. }
                | UiSlotNode::Command { action_id, .. }
                | UiSlotNode::Toggle { action_id, .. }
                | UiSlotNode::Input { action_id, .. } => {
                    if !seen.insert(action_id) {
                        bail!("interactive controls must have unique action IDs");
                    }
                    special.insert(action_id);
                }
                UiSlotNode::Button { action_id, .. } => {
                    if special.contains(action_id) {
                        bail!("button shadows an interactive control");
                    }
                    seen.insert(action_id);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Validate a `ui.action` outcome against slot tree rules and bounded text caps.
pub fn validate_action_outcome(slot: UiSlotKind, outcome: &UiActionOutcome) -> Result<()> {
    if let Some(node) = &outcome.node {
        validate_slot_tree(slot, node)?;
    }
    if let Some(copy_text) = &outcome.copy_text {
        validate_text("action.copy_text", copy_text)?;
        if copy_text.contains('\0') {
            bail!("action.copy_text must not contain NUL bytes");
        }
    }
    if let Some(notice) = &outcome.notice {
        validate_text("action.notice", notice)?;
        if notice.contains('\0') {
            bail!("action.notice must not contain NUL bytes");
        }
    }
    Ok(())
}

pub(crate) fn validate_action_id(id: &str) -> Result<()> {
    validate_text("button.action_id", id)?;
    if id.trim().is_empty() || id.chars().any(char::is_control) {
        bail!("button.action_id must be nonempty and contain no control characters");
    }
    Ok(())
}

fn validate_text(field: &str, value: &str) -> Result<()> {
    if value.chars().count() > MAX_TEXT_CHARS {
        bail!("declarative UI field `{field}` exceeds {MAX_TEXT_CHARS} characters");
    }
    Ok(())
}

/// Validate that an extension link uses `https://` with an explicit host, no
/// embedded credentials, and no control or whitespace characters.
pub fn validate_https_href(href: &str) -> Result<()> {
    if !href.starts_with("https://") {
        bail!("extension links must start with https://");
    }
    if href.chars().any(|c| c.is_control() || c.is_whitespace()) {
        bail!("extension link URL must not contain whitespace or control characters");
    }
    let parsed = Url::parse(href).map_err(|e| anyhow::anyhow!("invalid link URL: {e}"))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        bail!("extension links must use https:// with an explicit host");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("extension links must not embed credentials");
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
        UiSlotKind::GamePageSection | UiSlotKind::SidebarPage => {
            validate_section_node(slot, node, depth, node_count, badge_count)
        }
    }
}

fn desktop_control(slot: UiSlotKind, node: &UiSlotNode, count: &mut usize) -> Result<()> {
    if slot != UiSlotKind::SidebarPage {
        bail!("desktop controls require sidebar_page");
    }
    let short = |s: &str| {
        !s.trim().is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control)
    };
    let extra = match node {
        UiSlotNode::Transfer => 0,
        UiSlotNode::Chart { label, values } if short(label) && (1..=28).contains(&values.len()) => {
            0
        }
        UiSlotNode::Table { headers, rows }
            if (1..=4).contains(&headers.len())
                && rows.len() <= 16
                && headers.iter().all(|s| short(s))
                && rows
                    .iter()
                    .all(|row| row.len() == headers.len() && row.iter().all(|s| short(s))) =>
        {
            rows.len()
        }
        UiSlotNode::Summary { source, collection } if short(source) && short(collection) => 0,
        UiSlotNode::Cover {
            collection, index, ..
        } if *index < 8 && short(collection) => 0,
        UiSlotNode::Shortcut { source, command } if short(source) => {
            validate_action_id(command)?;
            0
        }
        UiSlotNode::Guide {
            label,
            steps,
            action_id,
        } if short(label) && (1..=6).contains(&steps.len()) => {
            validate_action_id(action_id)?;
            for step in steps {
                validate_text("guide.step", step)?;
            }
            steps.len()
        }
        _ => bail!("invalid desktop control: check labels, rows, values and limits"),
    };
    *count += extra;
    if *count > MAX_SLOT_NODES {
        bail!("desktop controls exceed the node budget");
    }
    Ok(())
}

fn validate_section_node(
    slot: UiSlotKind,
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
        UiSlotNode::Transfer
        | UiSlotNode::Chart { .. }
        | UiSlotNode::Table { .. }
        | UiSlotNode::Summary { .. }
        | UiSlotNode::Cover { .. }
        | UiSlotNode::Shortcut { .. }
        | UiSlotNode::Guide { .. } => desktop_control(slot, node, node_count)?,
        UiSlotNode::Command { label, action_id }
        | UiSlotNode::Toggle {
            label, action_id, ..
        }
        | UiSlotNode::Input { label, action_id } => {
            if slot != UiSlotKind::SidebarPage
                || label.trim().is_empty()
                || label.chars().count() > 80
                || label.chars().any(char::is_control)
            {
                bail!("sidebar controls require a short visible label");
            }
            validate_action_id(action_id)?;
        }
        UiSlotNode::Button { label, action_id } => {
            validate_text("button.label", label)?;
            validate_action_id(action_id)?;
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
                validate_node(slot, child, depth + 1, node_count, badge_count)?;
            }
        }
        UiSlotNode::Row { children }
        | UiSlotNode::Column { children }
        | UiSlotNode::List { children }
        | UiSlotNode::Grid { children, .. } => {
            if matches!(node, UiSlotNode::Grid { .. } | UiSlotNode::List { .. })
                && slot != UiSlotKind::SidebarPage
            {
                bail!("list and grid require sidebar_page")
            }
            if let UiSlotNode::Grid { columns, .. } = node
                && !(1..=4).contains(columns)
            {
                bail!("grid requires 1 to 4 columns")
            }
            for child in children {
                validate_node(slot, child, depth + 1, node_count, badge_count)?;
            }
        }
        UiSlotNode::Icon { .. } | UiSlotNode::Shelf { .. } => {
            bail!("node type not permitted in {} slot", slot.as_str());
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

    #[test]
    fn validates_https_links_and_action_outcomes() {
        assert!(validate_https_href("https://github.com/gab496218-ui/launchfix").is_ok());
        assert!(validate_https_href("http://github.com/gab496218-ui/launchfix").is_err());
        assert!(validate_https_href("javascript:alert(1)").is_err());
        assert!(validate_https_href("https://user:pass@github.com/repo").is_err());
        assert!(validate_https_href("https://github.com/foo bar").is_err());

        let valid = UiActionOutcome {
            node: Some(UiSlotNode::Card {
                title: Some("Launchfix".into()),
                children: vec![UiSlotNode::Text {
                    text: "Updated".into(),
                    muted: true,
                }],
            }),
            copy_text: Some("PROTON_ENABLE_NVAPI=1 %command%".into()),
            notice: Some("Copied launch options".into()),
        };
        assert!(validate_action_outcome(UiSlotKind::GamePageSection, &valid).is_ok());

        let oversized = UiActionOutcome {
            copy_text: Some("x".repeat(MAX_TEXT_CHARS + 1)),
            ..Default::default()
        };
        assert!(validate_action_outcome(UiSlotKind::GamePageSection, &oversized).is_err());

        let with_nul = UiActionOutcome {
            copy_text: Some("abc\0def".into()),
            ..Default::default()
        };
        assert!(validate_action_outcome(UiSlotKind::GamePageSection, &with_nul).is_err());
    }

    #[test]
    fn irori_d_ts_matches_ui_slot_schema() {
        let dts = crate::dx::irori_d_ts();
        for expected in [
            "type: \"badge\"; label: string; tone?: UiSlotTone",
            "type: \"icon\"; name: string",
            "type: \"heading\"; text: string",
            "type: \"text\"; text: string; muted?: boolean",
            "type: \"metric\"; label: string; value: string",
            "type: \"progress\"; label?: string; value: number",
            "type: \"button\"; label: string; action_id: string",
            "type: \"link\"; label: string; href: string",
            "type: \"card\"; title?: string; children?: UiSlotNode[]",
            "type: \"row\"; children?: UiSlotNode[]",
            "type: \"column\"; children?: UiSlotNode[]",
            "type: \"shelf\"; title: string; entries?: UiSlotShelfEntry[]",
            "export interface GamePageSlotPayload",
            "export interface UiActionPayload",
            "export interface SidebarActionPayload",
            "input: UiActionPayload | SidebarActionPayload",
            "export interface UiActionOutcome",
        ] {
            assert!(
                dts.contains(expected),
                "irori.d.ts missing expected schema declaration: {expected}"
            );
        }
        assert!(
            !dts.contains("key_value"),
            "irori.d.ts must not contain stale key_value variant"
        );
    }

    #[test]
    fn validates_sidebar_page_slot_trees_and_enforces_limits() {
        assert_eq!(UiSlotKind::SidebarPage.as_str(), "sidebar_page");
        let serialized = serde_json::to_string(&UiSlotKind::SidebarPage).unwrap();
        assert_eq!(serialized, "\"sidebar_page\"");
        let parsed: UiSlotKind = serde_json::from_str(&serialized).unwrap();
        assert_eq!(parsed, UiSlotKind::SidebarPage);

        let page = UiSlotNode::Column {
            children: vec![
                UiSlotNode::Heading {
                    text: "Backlog Tracker".into(),
                },
                UiSlotNode::Card {
                    title: Some("Summary".into()),
                    children: vec![
                        UiSlotNode::Row {
                            children: vec![
                                UiSlotNode::Badge {
                                    label: "Active".into(),
                                    tone: Some("success".into()),
                                },
                                UiSlotNode::Button {
                                    label: "Refresh".into(),
                                    action_id: "refresh".into(),
                                },
                            ],
                        },
                        UiSlotNode::Link {
                            label: "Docs".into(),
                            href: "https://example.org/sidebar".into(),
                        },
                    ],
                },
            ],
        };
        validate_slot_tree(UiSlotKind::SidebarPage, &page).unwrap();

        let bad_icon = UiSlotNode::Icon {
            name: "star".into(),
        };
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_icon).is_err());

        let bad_shelf = UiSlotNode::Shelf {
            title: "Shelf".into(),
            entries: vec![],
        };
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_shelf).is_err());

        let bad_link = UiSlotNode::Link {
            label: "Bad".into(),
            href: "javascript:void(0)".into(),
        };
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &bad_link).is_err());

        let mut deep = UiSlotNode::Text {
            text: "leaf".into(),
            muted: false,
        };
        for _ in 0..MAX_SLOT_DEPTH {
            deep = UiSlotNode::Column {
                children: vec![deep],
            };
        }
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &deep).is_err());

        let too_many = UiSlotNode::Column {
            children: (0..MAX_SLOT_NODES)
                .map(|i| UiSlotNode::Text {
                    text: format!("row {i}"),
                    muted: false,
                })
                .collect(),
        };
        assert!(validate_slot_tree(UiSlotKind::SidebarPage, &too_many).is_err());
    }
}

#[cfg(test)]
mod interactive_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn sidebar_controls_are_bounded_and_slot_specific() {
        let control =
            |kind: &str| json!({"type":kind,"label":"Example","action_id":kind,"checked":true});
        let grid = json!({"type":"grid","columns":2,"children":[control("toggle"), control("input"), control("command")]});
        let tree = |v| serde_json::from_value::<UiSlotNode>(v).unwrap();
        let list = tree(json!({"type":"list","children":[grid]}));
        assert_eq!(list.controls().len(), 3);
        validate_slot_tree(UiSlotKind::SidebarPage, &list).unwrap();
        for kind in [
            UiSlotKind::GameCardBadge,
            UiSlotKind::GamePageSection,
            UiSlotKind::BigpictureShelf,
        ] {
            assert!(validate_slot_tree(kind, &list).is_err());
        }
        for invalid in [
            json!({"type":"command","label":"\n","action_id":"x"}),
            json!({"type":"grid","columns":0,"children":[]}),
            json!({"type":"grid","columns":5,"children":[]}),
            json!({"type":"list","children":[control("input"),control("input")]}),
            json!({"type":"list","children":[control("toggle"),{"type":"button","action_id":"toggle","label":"Other"}]}),
        ] {
            assert!(validate_slot_tree(UiSlotKind::SidebarPage, &tree(invalid)).is_err());
        }
    }
}

#[cfg(test)]
#[path = "ui_slot_desktop_tests.rs"]
mod desktop_tests;
