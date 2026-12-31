//! Convert validated `irori_extensions::UiSlotNode` trees onto `ExtSlotWidget`.

use gpui_kit::SharedString;
use irori_extensions::UiSlotNode as N;
use irori_ui_kit::components::ext_slot::ExtSlotWidget as W;

/// Convert a validated `game_page_section` [`N`] into an [`W`], returning
/// `None` for disallowed variants (`Icon`, `Shelf`) or non-`https://` links.
pub fn ui_slot_node_to_widget(node: &N) -> Option<W> {
    let s = |v: &str| SharedString::from(v.to_owned());
    let map = |c: &[N]| c.iter().filter_map(ui_slot_node_to_widget).collect();
    Some(match node {
        N::Badge { label, tone } => W::badge(s(label), tone.as_deref()),
        N::Heading { text } => W::heading(s(text)),
        N::Text { text, muted } => W::text(s(text), *muted),
        N::Metric { label, value } => W::metric(s(label), s(value)),
        N::Progress { label, value } => W::progress(label.as_deref().map(s), *value),
        N::Grid { columns, children } => W::column(
            children
                .chunks(usize::from(*columns).clamp(1, 4))
                .map(|row| W::row(map(row)))
                .collect(),
        ),
        N::List { children } => W::column(map(children)),
        N::Toggle {
            label,
            checked,
            action_id,
        } => W::button(
            format!("{} {label}", if *checked { "☑" } else { "☐" }),
            action_id.clone(),
        ),
        N::Input { label, action_id } => W::button(format!("{label}…"), action_id.clone()),
        N::Command { label, action_id } | N::Button { label, action_id } => {
            W::button(s(label), action_id.clone())
        }
        N::Link { label, href } => W::link(s(label), href.clone())?,
        N::Card { title, children } => W::card(title.as_deref().map(s), map(children)),
        N::Row { children } => W::row(map(children)),
        N::Column { children } => W::column(map(children)),
        N::Transfer
        | N::Chart { .. }
        | N::Summary { .. }
        | N::Shortcut { .. }
        | N::Cover { .. }
        | N::Table { .. }
        | N::Guide { .. }
        | N::Icon { .. }
        | N::Shelf { .. } => return None,
    })
}

#[cfg(test)]
#[path = "ext_slot_bridge_tests.rs"]
mod tests;
