use super::*;
impl Node {
    /// Hosts that own virtualized controls use the same precedence as the solver
    /// without allocating a full plan for every visible item.
    pub fn responsive(&self, f: Facts, variant: Option<&str>) -> Option<(Style, Source<'_>)> {
        let node = self;
        if !node.when.matches(f)
            || matches!(node.kind, Kind::Media if !f.media)
            || matches!(node.kind, Kind::Achievements if !f.achievements)
            || matches!(node.kind, Kind::Extensions if !f.provider)
        {
            return None;
        }
        let mut style = node.style;
        let mut source = Source::Base;
        if let Some(auto) = node.variants.iter().rev().find(|v| v.when.matches(f)) {
            style = style.overlay(auto.style);
            source = Source::Automatic(&auto.name);
        }
        if let Some(selected) = node.variants.iter().find(|v| variant == Some(&v.name)) {
            // Only explicitly selected properties override responsive ones.
            let merged = style.overlay(selected.style);
            style = if merged.check(node.kind).is_ok() {
                merged
            } else {
                node.style.overlay(selected.style)
            };
            source = Source::Selected(&selected.name);
        }
        if node.kind == Kind::Widget
            && let Some(ix) = style.widget.unwrap_or_default().slot()
            && (!f.provider || f.provider_count.is_some_and(|n| ix >= n))
        {
            return None;
        }
        (style.hidden != Some(true)).then_some((style, source))
    }
}

pub(super) fn line_widths(items: &[Chosen<'_>], width: f32, gap: f32) -> Option<Vec<f32>> {
    let space = width - items.len().saturating_sub(1) as f32 * gap;
    let mut remaining = space;
    let flex = items
        .iter()
        .filter(|c| c.style.width_percent.is_none())
        .count();
    for item in items.iter().filter(|c| c.style.width_percent.is_some()) {
        remaining -= child_width(item.style, space);
    }
    if remaining < -0.001 {
        return None;
    }
    let share = remaining / flex.max(1) as f32;
    let mut widths = Vec::with_capacity(items.len());
    for item in items {
        let w = if item.style.width_percent.is_some() {
            child_width(item.style, space)
        } else {
            share.min(item.style.max_width.unwrap_or(share))
        };
        if w < item.style.min_width.unwrap_or(0.).max(4.) {
            return None;
        }
        widths.push(w);
    }
    Some(widths)
}
