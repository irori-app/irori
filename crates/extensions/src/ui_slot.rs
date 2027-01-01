//! Versioned declarative UI slot schema and validator (`docs/EXTENSIONS.md` Section 3.3).
//!
//! Functional extensions never construct GPUI elements directly. They return a
//! small JSON tree validated here for slot capability, nesting depth, node count,
//! and safe `https://` link targets before `crates/ui-kit` renders it natively.

use std::borrow::Cow;

use anyhow::{Result, bail, ensure};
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
/// Maximum data points in a `sparkline` node.
pub const MAX_SPARKLINE_POINTS: usize = 64;
/// Maximum bars in a `bar_chart` node.
pub const MAX_BAR_CHART_BARS: usize = 32;
/// Maximum metrics in a `stat_grid` node.
pub const MAX_STAT_GRID_ITEMS: usize = 16;
/// Maximum chips in a `chip_list` node.
pub const MAX_CHIP_LIST_ITEMS: usize = 32;
/// Maximum tabs in a `tabs` node.
pub const MAX_SLOT_TABS: usize = 12;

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

/// One bar in a declarative `bar_chart` node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSlotBar {
    pub label: String,
    pub value: f32,
    #[serde(default)]
    pub tone: Option<String>,
}

/// One cell in a declarative `stat_grid` node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSlotMetric {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub tone: Option<String>,
}

/// One pill/chip in a declarative `chip_list` node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSlotChip {
    pub label: String,
    #[serde(default)]
    pub tone: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

/// One selectable tab header in a declarative `tabs` node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSlotTab {
    pub id: String,
    pub label: String,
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
    Sparkline {
        values: Vec<u16>,
        #[serde(default)]
        label: Option<String>,
    },
    BarChart {
        bars: Vec<UiSlotBar>,
        #[serde(default)]
        height_rem: Option<f32>,
    },
    StatGrid {
        columns: u8,
        items: Vec<UiSlotMetric>,
    },
    ChipList {
        items: Vec<UiSlotChip>,
    },
    Image {
        url: String,
        #[serde(default)]
        aspect: Option<f32>,
        #[serde(default)]
        fit: Option<String>,
        #[serde(default)]
        alt: Option<String>,
    },
    Tabs {
        active: String,
        tabs: Vec<UiSlotTab>,
        content: Box<UiSlotNode>,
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

mod desktop;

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
    validate_slot_tree_with_hosts(&slot, root, &[])
}

/// Validate a declarative slot tree including `Image` URL allowlist checks
/// against the extension's granted `permissions.hosts`.
pub fn validate_slot_tree_with_hosts(
    slot: &UiSlotKind,
    root: &UiSlotNode,
    allowed_hosts: &[String],
) -> Result<()> {
    let mut node_count = 0usize;
    let mut badge_count = 0usize;
    validate_node(
        slot,
        root,
        1,
        &mut node_count,
        &mut badge_count,
        allowed_hosts,
    )?;
    if matches!(slot, UiSlotKind::SidebarPage) {
        desktop::validate_controls(root)?;
    }
    Ok(())
}

/// Validate a `ui.action` outcome against slot tree rules and bounded text caps.
pub fn validate_action_outcome(slot: UiSlotKind, outcome: &UiActionOutcome) -> Result<()> {
    validate_action_outcome_with_hosts(&slot, outcome, &[])
}

/// Validate a `ui.action` outcome including `Image` host allowlist checks.
pub fn validate_action_outcome_with_hosts(
    slot: &UiSlotKind,
    outcome: &UiActionOutcome,
    allowed_hosts: &[String],
) -> Result<()> {
    if let Some(node) = &outcome.node {
        validate_slot_tree_with_hosts(slot, node, allowed_hosts)?;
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

fn image_url_allowed(url_str: &str, allowed_hosts: &[String]) -> Result<()> {
    validate_https_href(url_str)?;
    let parsed = Url::parse(url_str).map_err(|e| anyhow::anyhow!("invalid image URL: {e}"))?;
    let origin = format!(
        "https://{}{}",
        parsed.host_str().unwrap_or_default().to_ascii_lowercase(),
        parsed.port().map_or(String::new(), |p| format!(":{p}"))
    );
    let permitted = allowed_hosts.iter().any(|allowed| {
        let trimmed = allowed.trim_end_matches('/').to_ascii_lowercase();
        trimmed == origin
            || url_str
                .to_ascii_lowercase()
                .starts_with(&format!("{trimmed}/"))
    });
    ensure!(
        permitted,
        "image URL `{url_str}` is not permitted by extension permissions.hosts"
    );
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
    slot: &UiSlotKind,
    node: &UiSlotNode,
    depth: usize,
    node_count: &mut usize,
    badge_count: &mut usize,
    allowed_hosts: &[String],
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
        UiSlotKind::GamePageSection | UiSlotKind::SidebarPage | UiSlotKind::Named { .. } => {
            validate_section_node(slot, node, depth, node_count, badge_count, allowed_hosts)
        }
    }
}

fn validate_tabs(active: &str, tabs: &[UiSlotTab]) -> Result<()> {
    ensure!(
        (1..=MAX_SLOT_TABS).contains(&tabs.len()),
        "tabs must contain 1..={MAX_SLOT_TABS} items"
    );
    validate_action_id(active)?;
    let mut has_active = false;
    let mut ids = std::collections::BTreeSet::new();
    for tab in tabs {
        validate_action_id(&tab.id)?;
        ensure!(ids.insert(&tab.id), "duplicate tab ID");
        ensure!(
            tab.id.chars().count() + 4 <= MAX_TEXT_CHARS,
            "tab action ID is too long"
        );
        validate_text("tabs.label", &tab.label)?;
        if tab.id == active {
            has_active = true;
        }
    }
    ensure!(has_active, "tabs.active `{active}` must match one of tabs");
    Ok(())
}

fn validate_section_node(
    slot: &UiSlotKind,
    node: &UiSlotNode,
    depth: usize,
    node_count: &mut usize,
    badge_count: &mut usize,
    allowed_hosts: &[String],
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
        | UiSlotNode::Guide { .. }
        | UiSlotNode::Command { .. }
        | UiSlotNode::Toggle { .. }
        | UiSlotNode::Input { .. } => desktop::validate_control(slot, node, node_count)?,
        UiSlotNode::Button { label, action_id } => {
            validate_text("button.label", label)?;
            validate_action_id(action_id)?;
        }
        UiSlotNode::Link { label, href } => {
            validate_text("link.label", label)?;
            validate_https_href(href)?;
        }
        UiSlotNode::Card { children, .. }
        | UiSlotNode::Row { children }
        | UiSlotNode::Column { children }
        | UiSlotNode::List { children }
        | UiSlotNode::Grid { children, .. } => {
            if let UiSlotNode::Card {
                title: Some(title), ..
            } = node
            {
                validate_text("card.title", title)?;
            }
            if matches!(node, UiSlotNode::Grid { .. } | UiSlotNode::List { .. })
                && !matches!(slot, UiSlotKind::SidebarPage)
            {
                bail!("list and grid require sidebar_page")
            }
            if let UiSlotNode::Grid { columns, .. } = node
                && !(1..=4).contains(columns)
            {
                bail!("grid requires 1 to 4 columns")
            }
            for child in children {
                validate_node(
                    slot,
                    child,
                    depth + 1,
                    node_count,
                    badge_count,
                    allowed_hosts,
                )?;
            }
        }
        UiSlotNode::Sparkline { values, label } => {
            ensure!(
                !values.is_empty() && values.len() <= MAX_SPARKLINE_POINTS,
                "sparkline.values must contain 1..={MAX_SPARKLINE_POINTS} points"
            );
            if let Some(l) = label {
                validate_text("sparkline.label", l)?;
            }
        }
        UiSlotNode::BarChart { bars, height_rem } => {
            ensure!(
                !bars.is_empty() && bars.len() <= MAX_BAR_CHART_BARS,
                "bar_chart.bars must contain 1..={MAX_BAR_CHART_BARS} bars"
            );
            if let Some(h) = height_rem {
                ensure!(
                    h.is_finite() && (1.0..=32.0).contains(h),
                    "bar_chart.height_rem must be within 1.0..=32.0"
                );
            }
            for bar in bars {
                validate_text("bar_chart.label", &bar.label)?;
                ensure!(
                    bar.value.is_finite() && bar.value >= 0.0,
                    "bar_chart.value must be finite and non-negative"
                );
                if let Some(t) = &bar.tone {
                    validate_text("bar_chart.tone", t)?;
                }
            }
        }
        UiSlotNode::StatGrid { columns, items } => {
            ensure!(
                (1..=4).contains(columns),
                "stat_grid.columns must be within 1..=4"
            );
            ensure!(
                !items.is_empty() && items.len() <= MAX_STAT_GRID_ITEMS,
                "stat_grid.items must contain 1..={MAX_STAT_GRID_ITEMS} metrics"
            );
            for item in items {
                validate_text("stat_grid.label", &item.label)?;
                validate_text("stat_grid.value", &item.value)?;
                if let Some(t) = &item.tone {
                    validate_text("stat_grid.tone", t)?;
                }
            }
        }
        UiSlotNode::ChipList { items } => {
            ensure!(
                items.len() <= MAX_CHIP_LIST_ITEMS,
                "chip_list.items exceeds {MAX_CHIP_LIST_ITEMS} items"
            );
            for chip in items {
                validate_text("chip_list.label", &chip.label)?;
                if let Some(t) = &chip.tone {
                    validate_text("chip_list.tone", t)?;
                }
                if let Some(i) = &chip.icon {
                    validate_text("chip_list.icon", i)?;
                }
            }
        }
        UiSlotNode::Image {
            url,
            aspect,
            fit,
            alt,
        } => {
            image_url_allowed(url, allowed_hosts)?;
            if let Some(a) = aspect {
                ensure!(
                    a.is_finite() && (0.25..=4.0).contains(a),
                    "image.aspect must be within 0.25..=4.0"
                );
            }
            if let Some(f) = fit {
                ensure!(
                    matches!(f.as_str(), "cover" | "contain" | "scale_down"),
                    "image.fit must be `cover`, `contain`, or `scale_down`"
                );
            }
            if let Some(a) = alt {
                validate_text("image.alt", a)?;
            }
        }
        UiSlotNode::Tabs {
            active,
            tabs,
            content,
        } => {
            validate_tabs(active, tabs)?;
            validate_node(
                slot,
                content,
                depth + 1,
                node_count,
                badge_count,
                allowed_hosts,
            )?;
        }
        UiSlotNode::Icon { .. } | UiSlotNode::Shelf { .. } => {
            bail!("node type not permitted in {} slot", slot.as_str());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "ui_slot_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ui_slot_desktop_tests.rs"]
mod desktop_tests;
