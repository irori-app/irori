//! Resolve the desktop library around one virtualized collection. The three
//! native metadata roles belong to its chrome, not to the scrollable rows.
use super::{
    geometry::{self, Choices, Plan, Viewport},
    *,
};
use irori_settings_schema::settings::CoverShape;

impl Node {
    pub fn board_enabled(&self) -> bool {
        self.kind == Kind::Widget && self.style.region.is_some()
            || self.kind == Kind::Cards
                && std::iter::once(self.style)
                    .chain(self.variants.iter().map(|v| v.style))
                    .any(Style::board_fields)
            || self.children.iter().any(Self::board_enabled)
    }
}
impl Picture {
    pub fn resolve(self, native: CoverShape) -> CoverShape {
        match self {
            Self::Native => native,
            Self::Banner => CoverShape::Banner,
            Self::Portrait => CoverShape::Portrait,
            Self::Square => CoverShape::Square,
        }
    }
}
impl Region {
    pub fn shelf(self) -> bool {
        matches!(self, Self::Recent | Self::Favourites | Self::Installed)
    }
    pub fn height(self) -> f32 {
        match self {
            Self::Space => 1.,
            Self::Details => 14.,
            Self::Feature => 8.,
            _ => 9.,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Sources {
    pub recent: bool,
    pub favourites: bool,
    pub installed: bool,
    pub selection: bool,
}
impl Sources {
    pub const SAMPLE: Self = Self {
        recent: true,
        favourites: true,
        installed: true,
        selection: true,
    };
    pub(super) fn visible(self, region: Region) -> bool {
        match region {
            Region::Space => true,
            Region::Recent => self.recent,
            Region::Favourites => self.favourites,
            Region::Installed => self.installed,
            _ => self.selection,
        }
    }
}
impl Prepared {
    pub fn wanted_shelves(&self) -> [bool; 3] {
        let mut wanted = [false; 3];
        if let Some(root) = &self.root {
            root.visit(&mut |n, _| {
                if n.kind != Kind::Widget {
                    return;
                }
                for s in std::iter::once(n.style).chain(n.variants.iter().map(|v| v.style)) {
                    match s.region {
                        Some(Region::Recent) => wanted[0] = true,
                        Some(Region::Favourites) => wanted[1] = true,
                        Some(Region::Installed) => wanted[2] = true,
                        _ => {}
                    }
                }
            });
        }
        wanted
    }

    pub fn board_enabled(&self) -> bool {
        self.template == Template::Library && self.root.as_ref().is_some_and(Node::board_enabled)
    }
    /// Keep the natural height in the editor when the author needs more room
    /// than is available. The live library uses the compact view in that case.
    pub fn board_minimum(
        &self,
        viewport: Viewport,
        facts: Facts,
        choices: &Choices,
        sources: Sources,
    ) -> Option<Plan<'_>> {
        if !self.board_enabled() {
            return None;
        }
        geometry::resolve_inner(self, viewport, facts, choices, |_, _| 2., Some(sources))
    }
    /// The caller supplies usable space *inside* the shell and toolbar.
    /// Reflow from the unmodified scene on each new size. Nothing is written
    /// to the user's preferences, including during compact fallback.
    pub fn board<'a>(
        &'a self,
        viewport: Viewport,
        height: f32,
        facts: Facts,
        choices: &Choices,
        sources: Sources,
    ) -> Option<Plan<'a>> {
        if !height.is_finite() || height < 6. {
            return None;
        }
        let mut plan = self.board_minimum(viewport, facts, choices, sources)?;
        let cards = plan.nodes.iter().find(|p| p.kind == Kind::Cards)?;
        let r = cards.rect;
        let extra = height - plan.height;
        if extra < -0.01 || r.width - 2. * cards.style.inset.unwrap_or_default() < 16. {
            return None;
        }
        // Extend the row containing the collection to the next occupied line.
        // Spanning panels beside that row get the same extra room.
        let cut = r.y + 0.01;
        let mut limit = plan.height;
        for p in &plan.nodes {
            if !p.kind.container()
                && p.rect.y > cut
                && p.rect.x < r.x + r.width
                && p.rect.x + p.rect.width > r.x
            {
                limit = limit.min(p.rect.y - 0.5);
            }
        }
        for p in &mut plan.nodes {
            let rect = &mut p.rect;
            if rect.y > cut {
                rect.y += extra;
            } else if rect.y + rect.height > cut
                && (p.kind.container()
                    || p.kind == Kind::Cards
                    || p.style.region == Some(Region::Details))
            {
                rect.height += extra;
            }
            if p.kind == Kind::Cards {
                rect.height = rect
                    .height
                    .max(limit + extra - rect.y - p.style.inset.unwrap_or_default());
            }
        }
        plan.height = height;
        Some(plan)
    }
}

#[cfg(test)]
mod tests;
