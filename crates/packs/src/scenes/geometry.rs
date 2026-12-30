//! Measure in logical rem at the destination, then scale the finished frame.
//! Neither the inspector's own bounds nor its zoom influence breakpoints.
use super::{Anchor, Facts, Kind, Node, Style};
mod matrix;
mod overlay;
mod responsive;
pub use matrix::Cell;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width_px: f32,
    pub shell_px: f32,
    pub rem_px: f32,
    pub zoom: f32,
}

impl Viewport {
    pub fn content(width_px: f32, rem_px: f32) -> Self {
        Self {
            width_px,
            rem_px,
            shell_px: 0.,
            zoom: 1.,
        }
    }

    pub fn usable_rem(self) -> f32 {
        let px = self.width_px - self.shell_px.max(0.);
        let rem = self.rem_px * self.zoom;
        if rem > 0. && rem.is_finite() && px.is_finite() {
            (px / rem).max(0.)
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source<'a> {
    Base,
    Automatic(&'a str),
    Selected(&'a str),
    Local,
}

#[derive(Debug, Default)]
pub struct Choices {
    pub selected: Option<String>,
    pub display: Option<super::Options>,
    pub overrides: BTreeMap<String, Style>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct Placed<'a> {
    pub cell: Option<Cell>,
    pub id: &'a str,
    pub kind: Kind,
    pub rect: Rect,
    pub source: Source<'a>,
    pub style: Style,
    pub stacked: bool,
    pub depth: u8,
    pub parent: Option<&'a str>,
}

#[derive(Default, Debug)]
pub struct Plan<'a> {
    /// Resolved only for fixed chrome. Never persist the projected values.
    pub spacing: Option<super::Spacing>,
    pub display: super::Options,
    pub nodes: Vec<Placed<'a>>,
    pub height: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl<'a> Plan<'a> {
    pub fn vertical_inset(&self, placed: &Placed<'_>, inset: f32) -> f32 {
        if placed.depth == 0 && self.spacing.is_some_and(|s| s.owner == Kind::Notice) {
            0.75
        } else {
            inset
        }
    }
    pub fn inset(&self, kind: Kind, style: Style) -> f32 {
        if self.spacing.is_some() && matches!(kind, Kind::Artwork | Kind::Notice | Kind::Rows) {
            return 0.;
        }
        self.spacing
            .filter(|_| super::Spacing::sample_rows(kind) > 0)
            .map_or_else(|| style.inset.unwrap_or_default(), |m| m.padding)
    }

    pub fn get(&self, id: &str) -> Option<&Placed<'a>> {
        self.nodes.iter().find(|p| p.id == id)
    }

    /// Conservative rectangle check for the editor, independent of font metrics.
    /// Decorative imagery is allowed behind the title. Text may be unreadable.
    pub fn caption_conflict(&self, root: &super::Node) -> Option<(&'a str, &'a str)> {
        let caption = |p: &Placed<'_>| {
            p.kind == Kind::Layer
                && p.style.art.unwrap_or_default() == super::Art::None
                && (p.style.badge.unwrap_or_default() != super::Badge::Caption
                    || root.find(p.id).is_some_and(|node| node.caption.is_some()))
        };
        for layer in self.nodes.iter().filter(|p| caption(p)) {
            let a = layer.rect;
            for other in &self.nodes {
                if other.id == layer.id || (other.kind != Kind::Title && !caption(other)) {
                    continue;
                }
                let b = other.rect;
                if a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height
                {
                    return Some((layer.id, other.id));
                }
            }
        }
        None
    }

    pub fn focus_order(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.nodes
            .iter()
            .filter(|n| n.kind.interactive())
            .map(|n| n.id)
    }

    pub fn neighbor(&self, id: &str, direction: Direction) -> Option<&'a str> {
        let origin = self.get(id)?.rect;
        self.nodes
            .iter()
            .filter(|p| p.kind.interactive() && p.id != id)
            .filter_map(|p| {
                let dx = p.rect.x - origin.x + (p.rect.width - origin.width) / 2.;
                let dy = p.rect.y - origin.y + (p.rect.height - origin.height) / 2.;
                let (forward, cross) = match direction {
                    Direction::Left => (-dx, dy),
                    Direction::Right => (dx, dy),
                    Direction::Up => (dy, dx),
                    Direction::Down => (-dy, dx),
                };
                (forward > 0.).then_some((forward + 3. * cross.abs(), p.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    pub fn recover(&self, previous: &Plan<'_>, id: &str) -> Option<&'a str> {
        if let Some(found) = self.focus_order().find(|key| *key == id) {
            return Some(found);
        }
        let Some(old) = previous.get(id) else {
            return self.focus_order().next();
        };
        self.nodes
            .iter()
            .filter(|p| p.kind.interactive())
            .min_by_key(|p| {
                let distance = (p.rect.x - old.rect.x).abs() + (p.rect.y - old.rect.y).abs();
                (distance * 1000.) as u32
            })
            .map(|p| p.id)
    }
}

#[derive(Clone, Copy)]
struct Chosen<'a> {
    node: &'a Node,
    style: Style,
    source: Source<'a>,
}

struct Solver<'a, 'b, F> {
    rail: Option<super::Rail>,
    choices: &'b Choices,
    facts: Facts,
    plan: Plan<'a>,
    measure: F,
}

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

impl<'a, F: Fn(Kind, f32) -> f32> Solver<'a, '_, F> {
    fn choose(&self, node: &'a Node) -> Option<Chosen<'a>> {
        if node.kind == Kind::Information && self.plan.display.details == Some(false) {
            return None;
        }
        let (mut style, mut source) =
            node.responsive(self.facts, self.choices.selected.as_deref())?;
        if let Some(local) = self.choices.overrides.get(&node.id) {
            // Local controls can adjust visual properties but cannot erase a
            // native action or introduce a new hit target.
            let mut local = *local;
            local.hidden = None;
            local.pivot_x = None;
            local.pivot_y = None;
            local.offset_x = None;
            local.offset_y = None;
            local.shift_x = None;
            local.shift_y = None;
            local.span = None;
            local.grid_row = None;
            local.grid_column = None;
            local.row_span = None;

            local.cell_min = None;
            local.pin_banner = None;
            local.widget = None;
            local.art = None;
            local.dock = None;
            local.spotlight = None;
            local.rounding = None;
            local.stroke = None;
            local.tone = None;
            local.x_percent = None;
            local.y_percent = None;
            let candidate = style.overlay(local);
            if candidate.check(node.kind).is_ok() {
                style = candidate;
                source = Source::Local;
            }
        }
        if node.kind.container()
            && !node
                .children
                .iter()
                .any(|child| self.choose(child).is_some())
        {
            return None;
        }
        (style.hidden != Some(true)).then_some(Chosen {
            node,
            style,
            source,
        })
    }

    fn place(
        &mut self,
        item: Chosen<'a>,
        rect: Rect,
        depth: u8,
        parent: Option<&'a str>,
    ) -> Option<f32> {
        let Chosen {
            node,
            style,
            source,
        } = item;
        let rail = self
            .plan
            .spacing
            .filter(|_| super::Spacing::sample_rows(node.kind) > 0);
        let inset = self.plan.inset(node.kind, style);
        let inner = rect.width - 2. * inset;
        if inner <= 0. || (node.kind.interactive() && inner < 2.) {
            return None;
        }
        let pos = self.plan.nodes.len();
        self.plan.nodes.push(Placed {
            cell: None,
            id: &node.id,
            kind: node.kind,
            rect,
            source,
            style,
            stacked: false,
            depth,
            parent,
        });
        let desired = style
            .height
            .or_else(|| style.aspect.map(|aspect| inner / aspect));
        let area = Rect {
            x: rect.x + inset,
            y: rect.y + inset,
            width: inner,
            height: 0.,
        };
        let mut height = if node.kind.container() {
            let mut children: Vec<_> = node
                .children
                .iter()
                .filter_map(|c| self.choose(c))
                .collect();
            // A stable order also governs keyboard reading order.
            children.sort_by_key(|item| item.style.order.unwrap_or(0));
            if children.is_empty() {
                self.plan.nodes.truncate(pos);
                return Some(0.);
            }
            if node.kind == Kind::Stack {
                self.stack(&children, item, area, depth, desired)?
            } else {
                let (h, stacked) = self.flow(&children, item, area, depth)?;
                self.plan.nodes.get_mut(pos)?.stacked = stacked;
                h
            }
        } else {
            let measured = (self.measure)(node.kind, inner);
            if !measured.is_finite() || measured < 0. {
                return None;
            }
            if let Some(metrics) = rail {
                metrics.sample_height(node.kind, measured.max(2.))
            } else if node.kind.interactive() {
                measured.max(2.)
            } else if node.kind.decoration() || node.kind == Kind::Cover {
                desired.unwrap_or(measured)
            } else {
                measured
            }
        };
        if height == 0. && node.kind.container() {
            self.plan.nodes.truncate(pos);
            return Some(0.);
        }
        height = height.max(desired.unwrap_or(0.)) + 2. * inset;
        self.plan.nodes.get_mut(pos)?.rect.height = height;
        Some(height)
    }

    fn stack(
        &mut self,
        children: &[Chosen<'a>],
        parent: Chosen<'a>,
        area: Rect,
        depth: u8,
        desired: Option<f32>,
    ) -> Option<f32> {
        let start = self.plan.nodes.len();
        let mut tallest = 0_f32;
        for decoration in [true, false] {
            for child in children
                .iter()
                .filter(|c| c.node.kind.decoration() == decoration)
            {
                let width = child_width(child.style, area.width);
                let x = area.x + offset(child.style, area.width - width, false);
                tallest = tallest.max(self.place(
                    *child,
                    Rect { x, width, ..area },
                    depth + 1,
                    Some(&parent.node.id),
                )?);
            }
        }
        // Position decorations inside the final content box. Both explicit
        // height and an aspect ratio can make it taller than its children.
        let height = tallest.max(desired.unwrap_or(0.));
        let bounds = Rect { height, ..area };
        // The only permitted peer reference goes from a layer to the banner.
        // Resolve it first regardless of paint order. Missing art uses the parent.
        // A single foreground subtree remains in flow. Its measured footprint
        // moves with its controls, even when a title needs another line.
        self.pin_foreground(start, depth, bounds);
        let mut banner = None;
        for is_banner in [true, false] {
            for child in self.plan.nodes.iter_mut().skip(start).filter(|c| {
                c.depth == depth + 1 && c.kind.decoration() && (c.kind == Kind::Banner) == is_banner
            }) {
                let reference = if child.style.pin_banner == Some(true) {
                    banner.unwrap_or(bounds)
                } else {
                    bounds
                };
                child.rect = responsive::pin(child.style, child.rect, bounds, reference);
                if is_banner {
                    banner = Some(child.rect);
                }
            }
        }
        Some(height)
    }

    fn flow(
        &mut self,
        children: &[Chosen<'a>],
        parent: Chosen<'a>,
        area: Rect,
        depth: u8,
    ) -> Option<(f32, bool)> {
        let gap = parent.style.gap.unwrap_or(0.75);
        let count = match parent.node.kind {
            Kind::Row => children.len(),
            Kind::Grid => usize::from(parent.style.columns.unwrap_or(2)),
            _ => 1,
        }
        .max(1);
        if parent.node.kind == Kind::Grid && children.iter().any(|c| c.style.has_cell()) {
            return self.matrix(children, parent, area, depth, count);
        }
        if parent.node.kind == Kind::Grid
            && (parent.style.cell_min.is_some() || children.iter().any(|c| c.style.span.is_some()))
        {
            return self.grid(children, parent, area, depth, count);
        }
        let mut columns = count;
        if count > 1
            && (parent
                .style
                .stack_below_rem
                .is_some_and(|v| self.facts.usable_rem < f32::from(v))
                || children
                    .chunks(count)
                    .any(|line| line_widths(line, area.width, gap).is_none()))
        {
            columns = 1;
        }
        // The shortcut group shares the links' native rail in either order.
        let rail_width = self.rail.and_then(|rail| {
            let owner = children.iter().find(|c| c.node.kind == rail.block)?;
            Some(
                rail.width(owner.style, self.facts.usable_rem)
                    .min(area.width),
            )
        });
        let mut total = 0.;
        for line in children.chunks(columns) {
            let mut x = area.x;
            let y = area.y + total + if total > 0. { gap } else { 0. };
            let widths = if columns == 1 {
                let item = line.first()?;
                let width = match (item.node.kind, rail_width) {
                    (Kind::Links | Kind::Shortcuts | Kind::Groups, Some(width)) => width,
                    _ => child_width(item.style, area.width),
                };
                if rail_width.is_none() {
                    x += offset(item.style, area.width - width, false);
                }
                vec![width]
            } else {
                line_widths(line, area.width, gap)?
            };
            let mut row = 0_f32;
            for (child, width) in line.iter().zip(widths) {
                row = row.max(self.place(
                    *child,
                    Rect {
                        x,
                        y,
                        width,
                        height: 0.,
                    },
                    depth + 1,
                    Some(&parent.node.id),
                )?);
                x += width + gap;
            }
            if row > 0. {
                total = y - area.y + row;
            }
        }
        Some((total, columns < count))
    }
}

fn child_width(s: Style, space: f32) -> f32 {
    let wanted = space * f32::from(s.width_percent.unwrap_or(100)) / 100.;
    wanted
        .max(s.min_width.unwrap_or(0.))
        .min(s.max_width.unwrap_or(space))
        .min(space)
}

impl Style {
    /// Explicit coordinates override alignment independently on each axis.
    pub fn position_percent(self, vertical: bool) -> u8 {
        let value = if vertical {
            self.y_percent
        } else {
            self.x_percent
        };
        value.unwrap_or(match self.align {
            Some(Anchor::Center) => 50,
            Some(Anchor::End) => 100,
            _ => 0,
        })
    }
}

fn offset(s: Style, spare: f32, vertical: bool) -> f32 {
    spare.max(0.) * (f32::from(s.position_percent(vertical)) / 100.)
}

fn line_widths(items: &[Chosen<'_>], width: f32, gap: f32) -> Option<Vec<f32>> {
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

pub fn resolve<'a>(
    prepared: &'a super::Prepared,
    viewport: Viewport,
    mut facts: Facts,
    choices: &Choices,
    measure: impl Fn(Kind, f32) -> f32,
) -> Option<Plan<'a>> {
    facts.usable_rem = viewport.usable_rem();
    if facts.usable_rem < 12. {
        return None;
    }
    let mut solver = Solver {
        rail: prepared.template.rail(),
        choices,
        facts,
        plan: Plan {
            display: if prepared.template == super::Template::Library {
                choices.display.unwrap_or(prepared.options)
            } else {
                prepared.options
            },
            ..Default::default()
        },
        measure,
    };
    let mut root = solver.choose(prepared.root.as_ref()?)?;
    if prepared.template == super::Template::Dashboard && root.node.kind == Kind::Row {
        root.style.stack_below_rem = Some(
            root.style
                .stack_below_rem
                .unwrap_or_default()
                .max(super::Dashboard::MIN_SPLIT),
        );
    }
    if let Some(spec) = prepared.template.fixed_spacing()
        && solver.rail.is_none()
    {
        return solver.fixed_overlay(root, spec, viewport);
    }
    if let Some(rail) = solver.rail {
        let owner = solver.choose(root.node.first_of_kind(rail.block)?)?;
        let spacing = rail.spacing(root.style.gap, owner.style.inset);
        root.style.gap = Some(spacing.gap);
        solver.plan.spacing = Some(spacing);
    }
    let width = if prepared.template == crate::surfaces::Template::Game {
        child_width(root.style, facts.usable_rem)
    } else {
        facts.usable_rem
    };
    solver.plan.height = solver.place(
        root,
        Rect {
            x: offset(root.style, facts.usable_rem - width, false),
            width,
            ..Default::default()
        },
        0,
        None,
    )?;
    for &kind in prepared.template.essential() {
        if !solver
            .plan
            .nodes
            .iter()
            .any(|n| n.kind == kind && n.rect.height > 0.)
        {
            return None;
        }
    }
    Some(solver.plan)
}

/// Shared initial block measurements. Native controls keep intrinsic height
/// when long translations, text scale or focus rings need additional space.
pub fn intrinsic(kind: Kind, width: f32) -> f32 {
    match kind {
        Kind::Cover => (width * 1.5).min(24.),
        Kind::Banner | Kind::Artwork => 16.,
        Kind::Logo => 4.,
        // The game action bar adds a quarter rem above its 2.75 rem controls.
        Kind::Title | Kind::Actions => 3.,
        Kind::Layer | Kind::Badges => 1.5,
        Kind::Hero | Kind::Media | Kind::Cards => 8.,
        Kind::Information => 10.,
        Kind::Notice => 2.75,
        _ => 2.,
    }
}

pub struct GameFlow<'a> {
    pub plan: Plan<'a>,
    pub scene: &'a super::Prepared,
    pub facts: Facts,
    pub motion: bool,
    pub intensity: u8,
}

impl<'a> GameFlow<'a> {
    pub fn resolve(
        scene: &'a super::Prepared,
        viewport: Viewport,
        mut facts: Facts,
        choice: &irori_core::settings::SceneChoice,
    ) -> Option<Self> {
        if !choice.layout || scene.template != crate::surfaces::Template::Game {
            return None;
        }
        facts.usable_rem = viewport.usable_rem();
        let choices = scene.choices(choice)?;
        let plan = resolve(scene, viewport, facts, &choices, intrinsic)?;
        Some(Self {
            plan,
            scene,
            facts,
            motion: choice.motion,
            intensity: scene.options.resolve(choice).intensity.unwrap_or(100),
        })
    }

    pub fn playback(
        &self,
        item: &Placed<'_>,
        safety: super::motion::Safety,
    ) -> Option<super::motion::Playback> {
        if !self.motion
            || (item.kind == Kind::Cover
                && self
                    .scene
                    .motion
                    .as_ref()
                    .and_then(super::motion::Motion::shared_duration)
                    .is_some())
        {
            return None;
        }
        self.plan
            .playback(item, self.scene, self.facts, None, self.intensity, safety)
    }
}

impl Plan<'_> {
    /// A group event propagates to leaves. Explicit rules win over the
    /// nearest group, then the whole page. Do not animate wrappers twice.
    pub fn playback(
        &self,
        item: &Placed<'_>,
        scene: &super::Prepared,
        facts: Facts,
        requested: Option<super::motion::Event>,
        intensity: u8,
        safety: super::motion::Safety,
    ) -> Option<super::motion::Playback> {
        use super::motion::Event;
        if item.kind.container() || safety.immediate() || intensity == 0 {
            return None;
        }
        let motion = scene.motion.as_ref()?;
        use crate::surfaces::Template;
        // Native overlays flatten decorative groups during placement. Use
        // the authored hierarchy for inheritance in these two tiny layouts.
        let parent_of = |id: &str| {
            if matches!(
                scene.template,
                Template::Achievement | Template::QuickAccess
            ) {
                scene.root.as_ref()?.parent_of(id).map(|n| n.id.as_str())
            } else {
                self.get(id)?.parent
            }
        };
        let lookup = |event: Event| {
            let mut current = item.id;
            loop {
                if let Some(rule) = motion.rule(current, event) {
                    return Some(rule);
                }
                let Some(parent) = parent_of(current) else {
                    return motion.rule("surface", event);
                };
                current = parent;
            }
        };
        // At mount the page appears and its initial game is selected. A
        // recipient-specific event owns that leaf across the entire hierarchy,
        // even when Off or gated. Later events have exactly one input.
        let rule = match requested {
            Some(event) => lookup(event),
            None if scene.template == Template::Game => {
                let initial = match item.kind {
                    Kind::Banner => lookup(Event::Switch),
                    Kind::Cover => lookup(Event::Select),
                    _ => None,
                };
                initial.or_else(|| lookup(Event::Page))
            }
            None => lookup(*scene.template.events().first()?),
        }?;
        let index = if rule.stagger_ms == 0 {
            0
        } else {
            self.nodes
                .iter()
                .filter(|n| !n.kind.container())
                .position(|p| p.id == item.id)
                .unwrap_or(0) as u8
        };
        rule.start(facts, index, safety)?.at_intensity(intensity)
    }
}
