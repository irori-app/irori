//! The notification is one native horizontal card. The drawer is a vertical
//! list of actions whose corner radius never changes its hit boxes.
use super::*;
use crate::scenes::SpacingSpec;

impl<'a, F: Fn(Kind, f32) -> f32> Solver<'a, '_, F> {
    fn visible(&self, parent: Chosen<'a>, kind: Kind) -> Option<Chosen<'a>> {
        if parent.node.kind == kind {
            return Some(parent);
        }
        parent
            .node
            .children
            .iter()
            .filter_map(|child| self.choose(child))
            .find_map(|child| self.visible(child, kind))
    }

    pub(super) fn fixed_overlay(
        &self,
        root: Chosen<'a>,
        spec: SpacingSpec,
        viewport: Viewport,
    ) -> Option<Plan<'a>> {
        let owner = self.visible(root, spec.block)?;
        let spacing = spec.resolve(root.style.gap, owner.style.inset);
        let notice = spec.block == Kind::Notice;
        let width = if notice {
            (SpacingSpec::NOTICE_PX / (viewport.rem_px * viewport.zoom))
                .clamp(12., self.facts.usable_rem)
        } else {
            self.facts.usable_rem.min(28.)
        };
        let art = if notice {
            self.visible(root, Kind::Artwork)
        } else {
            None
        };
        let content_h = if notice {
            SpacingSpec::ICON_REM
        } else {
            3. * 2.875 + 1.
        };
        let pad_y = if notice { 0.75 } else { 0. };
        let height = content_h + pad_y * 2.;
        let mut nodes = Vec::with_capacity(3);
        let mut style = Style {
            gap: Some(spacing.gap),
            height: Some(height),
            ..Default::default()
        };
        // Native cards own padding. Place children at their final horizontal
        // positions rather than putting padding around each individual leaf.
        if !notice {
            style.gap = None;
        }
        nodes.push(Placed {
            cell: None,
            id: &root.node.id,
            kind: Kind::Row,
            source: root.source,
            style,
            rect: Rect {
                x: 0.,
                y: 0.,
                width,
                height,
            },
            stacked: false,
            depth: 0,
            parent: None,
        });
        let mut add = |child: Chosen<'a>, x, width| {
            nodes.push(Placed {
                cell: None,
                id: &child.node.id,
                kind: child.node.kind,
                source: child.source,
                style: child.style,
                rect: Rect {
                    x,
                    y: pad_y,
                    width,
                    height: content_h,
                },
                stacked: false,
                depth: 1,
                parent: Some(&root.node.id),
            });
        };
        let mut x = spacing.padding;
        if let Some(icon) = art {
            add(icon, x, SpacingSpec::ICON_REM);
            x += SpacingSpec::ICON_REM + spacing.gap;
        }
        add(owner, x, width - x - spacing.padding);
        Some(Plan {
            display: self.plan.display,
            nodes,
            height,
            spacing: Some(spacing),
        })
    }
}
