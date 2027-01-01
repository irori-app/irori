//! Convert validated `irori_extensions::UiSlotNode` trees onto `ExtSlotWidget`.

use gpui_kit::SharedString;
use irori_extensions::UiSlotNode as N;
use irori_ui_kit::components::ext_slot::{ExtSlotWidget as W, is_safe_https_href, slot_pill_tone};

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
        N::Sparkline { values, label } => W::Sparkline {
            values: values.clone(),
            label: label.as_deref().map(s),
        },
        N::BarChart { bars, height_rem } => W::BarChart {
            bars: bars
                .iter()
                .map(|b| (s(&b.label), b.value, slot_pill_tone(b.tone.as_deref())))
                .collect(),
            height_rem: height_rem.unwrap_or(6.0),
        },
        N::StatGrid { columns, items } => W::StatGrid {
            columns: *columns,
            items: items
                .iter()
                .map(|m| (s(&m.label), s(&m.value), slot_pill_tone(m.tone.as_deref())))
                .collect(),
        },
        N::ChipList { items } => W::ChipList {
            items: items
                .iter()
                .map(|c| (s(&c.label), slot_pill_tone(c.tone.as_deref())))
                .collect(),
        },
        N::Image {
            url, aspect, alt, ..
        } => {
            if !is_safe_https_href(url) {
                return None;
            }
            W::Image {
                url: url.clone(),
                aspect: *aspect,
                alt: alt.as_deref().map(s),
            }
        }
        N::Tabs {
            active,
            tabs,
            content,
        } => W::Tabs {
            active: active.clone(),
            tabs: tabs.iter().map(|t| (t.id.clone(), s(&t.label))).collect(),
            content: Box::new(ui_slot_node_to_widget(content)?),
        },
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
