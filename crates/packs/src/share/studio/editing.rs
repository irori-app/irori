//! Pure headless Studio editing helpers: timeline scrubbing math, responsive
//! column geometry, resize guide snapping, and external dependency snapshots.
use std::collections::BTreeSet;

use irori_pack_scenes::scenes::{motion::Rule, templates::Field};
use irori_settings_schema::settings::widgets::{Filter, Source};

use super::Design;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrubPart {
    Body,
    End,
    Key(usize),
}

pub fn scrub_hit(r: &Rule, at: u16, radius: u16) -> Option<ScrubPart> {
    let offset = at.checked_sub(r.delay_ms)?;
    if offset > r.duration_ms.saturating_add(radius) {
        return None;
    }
    let key = r
        .keyframes
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let pos = (u32::from(k.at) * u32::from(r.duration_ms) + 50) / 100;
            (offset.abs_diff(pos as u16), i)
        })
        .min();
    let end = offset.abs_diff(r.duration_ms);
    if let Some((d, i)) = key
        && d <= radius
        && d < end
    {
        Some(ScrubPart::Key(i))
    } else if end <= radius {
        Some(ScrubPart::End)
    } else if !r.shared_cover {
        Some(ScrubPart::Body)
    } else {
        None
    }
}

pub fn scrub_shift(r: &Rule, part: ScrubPart, delta: i32) -> Option<Rule> {
    let mut next = r.clone();
    let limit = r.event.limit_ms();
    match part {
        ScrubPart::Body if !r.shared_cover => {
            next.delay_ms = (i32::from(r.delay_ms) + delta)
                .clamp(0, i32::from(limit.saturating_sub(r.duration_ms)))
                as u16;
        }
        ScrubPart::End => {
            let max = limit.checked_sub(r.delay_ms)?.max(1);
            next.duration_ms = (i32::from(r.duration_ms) + delta).clamp(1, i32::from(max)) as u16;
        }
        ScrubPart::Key(i) if r.duration_ms > 0 => {
            let lo = i
                .checked_sub(1)
                .and_then(|j| r.keyframes.get(j))
                .map_or(1, |k| k.at + 1);
            let hi = r.keyframes.get(i + 1).map_or(99, |k| k.at - 1);
            let k = next.keyframes.get_mut(i)?;
            let by = (delta as f32 * 100. / f32::from(r.duration_ms)).round() as i32;
            k.at = (i32::from(k.at) + by).clamp(i32::from(lo), i32::from(hi)) as u8;
        }
        _ => return None,
    }
    Some(next)
}

pub fn snapped_percent(initial: u8, offset: f32, basis: f32) -> u8 {
    let percent = (f32::from(initial) + offset * 100. / basis.max(1.))
        .round()
        .clamp(5., 100.) as u8;
    [25u8, 33, 50, 67, 75, 100]
        .into_iter()
        .find(|guide| guide.abs_diff(percent) <= 2)
        .unwrap_or(percent)
}

pub const STUDIO_GUTTER: f32 = 0.75;

#[derive(Clone, Copy, Debug)]
pub struct StudioFrame {
    pub tree: f32,
    pub inspector: f32,
    pub height: f32,
    pub canvas: f32,
    pub timeline: f32,
}

impl StudioFrame {
    pub fn new(
        width: f32,
        height: f32,
        max_width: f32,
        wide: bool,
        layers: bool,
        tracks: bool,
    ) -> Self {
        let body = (width - 4.).min(max_width) - 3.5;
        let tree = if wide && layers {
            (body * 0.18).clamp(10., 14.)
        } else {
            0.
        };
        let inspector = if wide {
            (body * 0.27).clamp(17., 20.)
        } else {
            0.
        };
        let column = |v| if v > 0. { v + STUDIO_GUTTER } else { 0. };
        let canvas = (body - column(tree) - column(inspector)).max(12.);
        let height = (height.min(67.) - 17.5).max(9.);
        let timeline = if wide && tracks {
            (height * 0.28).clamp(5., 10.)
        } else {
            0.
        };
        Self {
            tree,
            inspector,
            canvas,
            height,
            timeline,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyKind {
    Collection,
    Badge,
    Section,
    Local,
    Recipe,
    Included,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencyTarget {
    Image(String),
    Part(usize, usize),
}

#[derive(Clone, Debug)]
pub struct DependencyEntry {
    pub kind: DependencyKind,
    pub location: String,
    pub location_key: Option<&'static str>,
    pub value: String,
    pub target: Option<DependencyTarget>,
}

/// Snapshot of a draft's external extension/collection/asset references.
pub fn dependency_entries(
    design: &Design,
    is_image_surface: impl Fn(&str) -> bool,
) -> Vec<DependencyEntry> {
    let mut entries = Vec::new();
    let mut recipes = BTreeSet::new();
    for (id, scene) in design.scenes.iter() {
        let Some(book) = &scene.cards else { continue };
        for (key, recipe) in &book.definitions {
            recipes.insert(key.as_str());
            if recipe.root.contains(Field::Badge) {
                entries.push(DependencyEntry {
                    kind: DependencyKind::Badge,
                    location: format!("{id} / {key}"),
                    location_key: None,
                    value: recipe.provider.clone().unwrap_or_default(),
                    target: Some(DependencyTarget::Image(key.clone())),
                });
            }
        }
        for (position, provider) in &book.sections {
            entries.push(DependencyEntry {
                kind: DependencyKind::Section,
                location: format!("{id} / {position}"),
                location_key: None,
                value: provider.clone(),
                target: None,
            });
        }
    }
    if let Some(panel) = design
        .scenes
        .get("desktop.library")
        .and_then(|doc| doc.widgets.as_deref())
    {
        for (i, tile) in panel.tiles.iter().enumerate() {
            for (j, part) in tile.parts.iter().enumerate() {
                let place = format!(
                    "#{}.{} · {}",
                    i + 1,
                    j + 1,
                    if part.title.is_empty() {
                        tile.id.as_str()
                    } else {
                        &part.title
                    }
                );
                let target = Some(DependencyTarget::Part(i, j));
                if part.source == Source::Extension {
                    entries.push(DependencyEntry {
                        kind: DependencyKind::Collection,
                        location: place.clone(),
                        location_key: None,
                        value: part.value.clone(),
                        target: target.clone(),
                    });
                }
                if part.filter == Filter::Category
                    || part.source == Source::Media
                    || (matches!(part.source, Source::Picture | Source::Pin)
                        && !part.value.is_empty()
                        && !matches!(part.value.as_str(), "Tide" | "Summit" | "Dawn"))
                {
                    entries.push(DependencyEntry {
                        kind: DependencyKind::Local,
                        location: place.clone(),
                        location_key: None,
                        value: String::new(),
                        target: target.clone(),
                    });
                }
                if part.binding.as_ref().is_some_and(|b| !b.png.is_empty()) {
                    entries.push(DependencyEntry {
                        kind: DependencyKind::Included,
                        location: place,
                        location_key: None,
                        value: "PNG".into(),
                        target,
                    });
                }
            }
        }
        for id in panel.desk.images.slots.keys() {
            if !is_image_surface(id) {
                let key = if recipes.contains(id.as_str()) {
                    "addons.studio.recipes"
                } else {
                    "addons.studio.unlinked"
                };
                entries.push(DependencyEntry {
                    kind: DependencyKind::Recipe,
                    location: String::new(),
                    location_key: Some(key),
                    value: id.clone(),
                    target: Some(DependencyTarget::Image(id.clone())),
                });
            }
        }
        if let Some(kit) = &panel.desk.kit {
            for (node, id) in &kit.components {
                let (location, location_key) = if recipes.contains(id.as_str()) {
                    (node.clone(), None)
                } else {
                    (node.clone(), Some("addons.studio.unlinked"))
                };
                entries.push(DependencyEntry {
                    kind: DependencyKind::Recipe,
                    location,
                    location_key,
                    value: id.clone(),
                    target: recipes
                        .contains(id.as_str())
                        .then(|| DependencyTarget::Image(id.clone())),
                });
            }
        }
    }
    for f in &design.files {
        entries.push(DependencyEntry {
            kind: DependencyKind::Included,
            location: f.kind().path().into(),
            location_key: None,
            value: format!("{} · {} · {} B", f.credit(), f.license(), f.size()),
            target: None,
        });
    }
    entries
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PagePreset {
    Cinema,
    Compact,
    Showcase,
}

impl PagePreset {
    pub fn build(self) -> anyhow::Result<crate::regions::Page> {
        use crate::regions::{Align, Block, Header, example_regions};
        let (mut page, _) = example_regions(self == Self::Compact)?;
        if self == Self::Showcase {
            page.header = Header::Compact;
            page.banner = true;
            page.align = Align::End;
            page.inspector_percent = 40;
            page.stack_below_rem = 82;
            page.regions.sort_by_key(|r| match r.block {
                Block::Information => 0,
                Block::Achievements => 1,
                Block::Media => 2,
                Block::Extensions => 3,
            });
            page.validate()?;
        }
        Ok(page)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PageField {
    Header,
    Banner,
    Align,
    Column,
    Stack,
}

fn next3<T: Copy + PartialEq>(values: [T; 3], current: T, forward: bool) -> T {
    let i = values.iter().position(|v| *v == current).unwrap_or(0);
    values
        .get((i + if forward { 1 } else { 2 }) % 3)
        .copied()
        .unwrap_or(current)
}

impl PageField {
    pub fn apply(self, d: &mut super::super::Draft, forward: bool) {
        use crate::regions::{Align, Header};
        let amount = if forward { 1 } else { -1 };
        let Some(p) = &mut d.desktop.game_page else {
            return;
        };
        match self {
            Self::Header => {
                p.header = if p.header == Header::Cinema {
                    Header::Compact
                } else {
                    Header::Cinema
                };
            }
            Self::Banner => p.banner = !p.banner,
            Self::Align => {
                p.align = next3([Align::Start, Align::Center, Align::End], p.align, forward);
            }
            Self::Column => {
                p.inspector_percent = p
                    .inspector_percent
                    .saturating_add_signed(amount)
                    .clamp(25, 40);
            }
            Self::Stack => {
                p.stack_below_rem = p
                    .stack_below_rem
                    .saturating_add_signed(amount)
                    .clamp(62, 95);
            }
        }
    }
}

/// Copy a saved leaf component definition between surfaces in a project.
pub fn copy_component(
    d: &mut Design,
    source: &str,
    key: &str,
    dest: &str,
    current: &str,
) -> anyhow::Result<()> {
    use anyhow::{Context as _, ensure};
    use irori_pack_scenes::scenes::{Edit, Kind};
    let mut def = d
        .scenes
        .get(source)
        .and_then(|scene| scene.composition.as_ref())
        .and_then(|doc| doc.components.get(key))
        .context("missing component")?
        .clone();
    let scene = d.scenes_mut().get_mut(dest).context("missing screen")?;
    let doc = scene.composition.as_mut().context("missing layout")?;
    let target = doc.root.find(current).context("missing block")?;
    ensure!(
        def.root.children.is_empty()
            && !def.root.kind.container()
            && !matches!(def.root.kind, Kind::Layer | Kind::Instance),
        "native slots only"
    );
    def.root.kind = target.kind;
    let name = doc
        .components
        .iter()
        .find(|(_, c)| **c == def)
        .map(|(k, _)| k.clone())
        .or_else(|| {
            (1..=16)
                .map(|n| format!("part-{n}"))
                .find(|k| !doc.components.contains_key(k))
        })
        .context("component limit")?;
    doc.components.entry(name.clone()).or_insert(def);
    *scene = scene.edited(dest, current, Edit::Reuse(name))?.0;
    crate::scenes::check_project(&d.scenes)
}

/// Adjust resolved `Plan` geometry for Studio canvas dock and spotlight layouts.
pub fn arrange_plan(
    plan: &mut irori_pack_scenes::scenes::geometry::Plan<'_>,
    width: f32,
    height: f32,
) {
    use irori_pack_scenes::scenes::{Dock, Kind, Spotlight};
    if let Some(dock @ (Dock::Top | Dock::Bottom)) = plan
        .nodes
        .iter()
        .find(|n| n.kind == Kind::Links)
        .and_then(|n| n.style.dock)
    {
        plan.nodes.retain(|n| n.kind != Kind::Shortcuts);
        for p in &mut plan.nodes {
            p.rect.width = width;
            p.rect.height = if p.kind == Kind::Links { 3.5 } else { height };
            p.rect.y = if p.kind == Kind::Links && dock == Dock::Bottom {
                (height - 3.5).max(0.)
            } else {
                0.
            };
        }
        plan.height = height;
        return;
    }
    if plan
        .nodes
        .iter()
        .any(|n| n.kind == Kind::Links && n.style.dock == Some(Dock::End))
        && let Some(root) = plan.nodes.first_mut()
    {
        root.rect.x = (width - root.rect.width).max(0.);
    }
    let Some(i) = plan.nodes.iter().position(|n| n.kind == Kind::Cards) else {
        return;
    };
    if let Some(cards) = plan.nodes.get_mut(i)
        && let Some(position) = cards.style.spotlight
    {
        let mode = position.fit(width, height);
        cards.style.spotlight = Some(mode);
        if mode == Spotlight::Top {
            let add = 6.75;
            cards.rect.height += add;
            plan.height += add;
            for n in plan.nodes.iter_mut().skip(i + 1) {
                n.rect.y += add;
            }
        }
    }
    let Some(dock) = plan.nodes.get(i).and_then(|n| n.style.dock) else {
        return;
    };
    let Some(j) = plan.nodes.iter().position(|n| n.kind == Kind::Filters) else {
        return;
    };
    if (i < j) == (dock == Dock::End)
        || plan.nodes.get(i).map(|n| n.parent) != plan.nodes.get(j).map(|n| n.parent)
    {
        return;
    }
    let a = i.min(j);
    let b = i.max(j);
    if b != a + 1 {
        return;
    }
    let (Some(start), Some(end)) = (
        plan.nodes.get(a).map(|n| n.rect.y),
        plan.nodes.get(b).map(|n| n.rect.y + n.rect.height),
    ) else {
        return;
    };
    plan.nodes.swap(a, b);
    if let Some(na) = plan.nodes.get_mut(a) {
        na.rect.y = start;
    }
    if let Some(nb) = plan.nodes.get_mut(b) {
        nb.rect.y = end - nb.rect.height;
    }
}

pub fn unfiltered_layout(
    doc: &irori_pack_scenes::scenes::Prepared,
    width: f32,
) -> Option<&irori_pack_scenes::scenes::templates::stage::Layout> {
    doc.cards.as_ref().and_then(|b| {
        b.layouts.iter().find(|l| {
            let s = &l.when;
            s.platform.is_none()
                && s.collection.is_none()
                && s.category.is_none()
                && s.min_width.is_none_or(|n| width >= f32::from(n))
        })
    })
}

pub fn project_board<'a>(
    doc: &'a irori_pack_scenes::scenes::Prepared,
    mut viewport: irori_pack_scenes::scenes::geometry::Viewport,
    height: u16,
    facts: irori_pack_scenes::scenes::Facts,
    choices: &irori_pack_scenes::scenes::geometry::Choices,
    design: &Design,
) -> Option<(irori_pack_scenes::scenes::geometry::Plan<'a>, bool)> {
    use irori_pack_scenes::scenes::{Dock, Kind, Rail, board};
    let mut horizontal = false;
    let mut rail = if facts.usable_rem < 68. {
        4.25
    } else {
        Rail::NAVIGATION.default
    };
    if let Some(links) = design
        .scenes
        .get("desktop.navigation")
        .and_then(|s| s.composition.as_ref())
        .and_then(|c| c.root.first_of_kind(Kind::Links))
        && let Some((style, _)) = links.responsive(facts, None)
    {
        horizontal = matches!(style.dock, Some(Dock::Top | Dock::Bottom));
        if !horizontal && facts.usable_rem >= 68. {
            rail = Rail::NAVIGATION.width(style, facts.usable_rem);
        }
    }
    let unit = viewport.rem_px * viewport.zoom;
    if !horizontal {
        viewport.shell_px = rail * unit;
    }
    let space = (f32::from(height) / unit - 6. - if horizontal { 3.25 } else { 0. }).max(6.);
    if let Some(mut plan) = doc.board(viewport, space, facts, choices, board::Sources::SAMPLE) {
        let layout = doc.cards.as_ref().and_then(|b| {
            b.layouts.iter().find(|l| {
                let s = &l.when;
                s.platform.is_none()
                    && s.collection.is_none()
                    && s.category.is_none()
                    && s.min_width
                        .is_none_or(|n| viewport.usable_rem() >= f32::from(n))
            })
        });
        if let Some(layout) = layout {
            plan.arrange(layout, viewport.usable_rem());
        }
        return Some((plan, false));
    }
    let plan = doc.board_minimum(viewport, facts, choices, board::Sources::SAMPLE)?;
    Some((plan, true))
}

pub fn sample_height(width: u16, preset: Option<u16>) -> u16 {
    let (x, y) = match preset.unwrap_or(width) {
        2520 => (21, 9),
        2560 => (32, 9),
        0..=1280 => (16, 10),
        _ => (16, 9),
    };
    ((u32::from(width) * y + x / 2) / x) as u16
}

pub fn sample_viewport(
    width: u16,
    zoom: u16,
    rem: f32,
) -> irori_pack_scenes::scenes::geometry::Viewport {
    let mut viewport =
        irori_pack_scenes::scenes::geometry::Viewport::content(f32::from(width), rem);
    viewport.zoom = f32::from(zoom) / 100.;
    viewport
}

pub fn axis_pin(value: f32, parent: f32, extent: f32, pivot: Option<u8>) -> (u8, u8, f32) {
    let choose = |v: f32| ((100. * v).round().clamp(0., 100.)) as u8;
    let p = pivot.unwrap_or_else(|| choose(value / (parent - extent).max(0.001)));
    let anchor = choose((value + extent * f32::from(p) / 100.) / parent.max(0.001));
    let delta = value - (parent * f32::from(anchor) - extent * f32::from(p)) / 100.;
    (anchor, p, delta)
}

fn nearest_guide(value: f32, space: f32, scale: f32, guides: bool) -> Option<f32> {
    let n = if guides { 4. } else { 2. };
    if space <= 0. {
        return None;
    }
    let guide = (value * n / space).round() * space / n;
    ((value - guide).abs() * scale <= 4.).then_some(guide)
}

#[derive(Clone, Debug)]
pub struct MoveGeometry {
    pub guides: bool,
    pub siblings: Vec<irori_pack_scenes::scenes::geometry::Rect>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub item_w: f32,
    pub item_h: f32,
    pub scale: f32,
    pub shift: (Option<u8>, Option<u8>),
}

impl MoveGeometry {
    pub fn align_sibling(&self, value: f32, space: f32, vertical: bool) -> Option<f32> {
        self.siblings
            .iter()
            .flat_map(|s| {
                let (a, len, size) = if vertical {
                    (s.y, s.height, self.item_h)
                } else {
                    (s.x, s.width, self.item_w)
                };
                [a, a + (len - size) * 0.5, a + len - size, a - size, a + len]
            })
            .chain(self.siblings.iter().flat_map(|a| {
                self.siblings.iter().filter_map(move |b| {
                    let (end, start, size) = if vertical {
                        (a.y + a.height, b.y, self.item_h)
                    } else {
                        (a.x + a.width, b.x, self.item_w)
                    };
                    (start >= end + size).then_some((end + start - size) * 0.5)
                })
            }))
            .filter(|v| (0.0..=space).contains(v) && (value - v).abs() * self.scale <= 4.)
            .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
    }

    pub fn resolve(
        &self,
        mut dx: f32,
        mut dy: f32,
        shift_axis: bool,
        alt_free: bool,
    ) -> (f32, f32) {
        if shift_axis {
            if dx.abs() > dy.abs() {
                dy = 0.;
            } else {
                dx = 0.;
            }
        }
        let snap = |initial: f32, delta: f32, space: f32, vertical: bool| {
            if delta == 0. {
                return initial;
            }
            let v = (initial + delta).clamp(0., space.max(0.));
            if alt_free {
                return v;
            }
            let guide = nearest_guide(v, space, self.scale, self.guides);
            if self.guides {
                self.align_sibling(v, space, vertical)
                    .or(guide)
                    .unwrap_or(v)
            } else {
                guide.unwrap_or(v)
            }
        };
        (
            snap(self.x, dx, self.width - self.item_w, false),
            snap(self.y, dy, self.height - self.item_h, true),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ResizeAxis {
    Height {
        initial: f32,
        scale: f32,
    },
    Percent {
        initial: u8,
        basis: f32,
    },
    Rail {
        rail: irori_pack_scenes::scenes::Rail,
        initial: f32,
        px_per_rem: f32,
        available: f32,
    },
}

impl ResizeAxis {
    pub fn value(self, offset: f32) -> f32 {
        use irori_pack_scenes::scenes::Style;
        match self {
            Self::Height { initial, scale } => {
                ((initial + offset / scale.max(0.01)) * 4.)
                    .round()
                    .clamp(4., 480.)
                    / 4.
            }
            Self::Percent { initial, basis } => f32::from(snapped_percent(initial, offset, basis)),
            Self::Rail {
                rail,
                initial,
                px_per_rem,
                available,
            } => {
                let width = ((initial + offset / px_per_rem.max(0.01)) * 2.).round() / 2.;
                rail.width(rail.edit(Style::default(), Some(width)), available)
            }
        }
    }
}
