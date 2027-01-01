//! Interactive controls for sidebar pages. Host and tree budgets are checked in the parent.
use super::*;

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
                UiSlotNode::Tabs { content, .. } => {
                    out.push(node);
                    visit(content, out);
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        visit(self, &mut out);
        out
    }
}

pub(super) fn validate_control(
    slot: &UiSlotKind,
    node: &UiSlotNode,
    count: &mut usize,
) -> Result<()> {
    if !matches!(slot, UiSlotKind::SidebarPage) {
        bail!("desktop controls require sidebar_page");
    }
    let short = |s: &str| {
        !s.trim().is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control)
    };
    let extra = match node {
        UiSlotNode::Command { label, action_id }
        | UiSlotNode::Toggle {
            label, action_id, ..
        }
        | UiSlotNode::Input { label, action_id }
            if short(label) =>
        {
            validate_action_id(action_id)?;
            0
        }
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

pub(super) fn validate_controls(root: &UiSlotNode) -> Result<()> {
    let mut seen = std::collections::BTreeSet::<Cow<str>>::new();
    let mut special = std::collections::BTreeSet::<Cow<str>>::new();
    for node in root.controls() {
        match node {
            UiSlotNode::Guide { action_id, .. }
            | UiSlotNode::Command { action_id, .. }
            | UiSlotNode::Toggle { action_id, .. }
            | UiSlotNode::Input { action_id, .. } => {
                if !seen.insert(Cow::Borrowed(action_id)) {
                    bail!("interactive controls must have unique action IDs");
                }
                special.insert(Cow::Borrowed(action_id));
            }
            UiSlotNode::Tabs { tabs, .. } => {
                for tab in tabs {
                    let id: Cow<'_, str> = Cow::Owned(format!("tab:{}", tab.id));
                    if !seen.insert(id.clone()) {
                        bail!("tab actions must have unique IDs");
                    }
                    special.insert(id);
                }
            }
            UiSlotNode::Button { action_id, .. } => {
                if special.contains(action_id.as_str()) {
                    bail!("button shadows an interactive control");
                }
                seen.insert(Cow::Borrowed(action_id));
            }
            _ => {}
        }
    }
    Ok(())
}
