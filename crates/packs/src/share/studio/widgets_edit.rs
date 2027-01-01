//! Pure headless mutations for desktop library widget panels, stage panes,
//! image-slot catalogs, and tile ordering.
use std::collections::{BTreeMap, BTreeSet};

use irori_pack_scenes::scenes::templates::{Slot, Templates};
use irori_settings_schema::settings::widgets::*;

#[derive(Clone, Copy, Debug)]
pub enum StageChange {
    Presentation(Presentation),
    Rail(Rail),
    Entrance(Entrance),
    Mask(Mask),
    Shadow,
    Gradient,
    Follow,
    Add(Pane),
    Size(u8),
    Clear,
    Link,
    Unlink,
    Click(Action),
    Observe,
}

#[derive(Clone, Debug)]
pub enum DeskSet {
    MyGames,
    Design(StageChange),
    Shelf(Shelf),
    Layout(Layout),
    Image(String, Option<GameImage>),
    TileImage(Option<GameImage>),
    Size(IconScale),
    Clear,
    Title,
    Fallback,
    Place(u8),
    Grid,
    Fill,
    Lock,
    Vertical,
    Search(Search),
    Save,
    Recall(usize),
    Drop(usize),
    Frame(String, Frame),
}

pub fn move_tile(items: &mut Vec<Tile>, from: usize, to: usize) {
    if from != to && from < items.len() && to < items.len() {
        let item = items.remove(from);
        items.insert(to, item);
    }
}

pub fn stage_layout(p: &Panel, n: u8) -> BTreeMap<Pane, [u8; 4]> {
    let occupied = |pane: Pane| pane.zone().is_some_and(|z| p.in_zone(z));
    let mut map = BTreeMap::new();
    let mut x = 0;
    let mut y = 0;
    let mut w = 100;
    let mut h = 100;
    for k in [Pane::Banner, Pane::Top, Pane::Bottom]
        .into_iter()
        .filter(|k| occupied(*k))
    {
        let side = if occupied(Pane::Banner) && occupied(Pane::Top) && occupied(Pane::Bottom) {
            20
        } else {
            n
        };
        h -= side;
        map.insert(k, [0, if k == Pane::Bottom { y + h } else { y }, 100, side]);
        if k != Pane::Bottom {
            y += side;
        }
    }
    for k in [Pane::Left, Pane::Right]
        .into_iter()
        .filter(|k| occupied(*k))
    {
        w -= n;
        map.insert(k, [if k == Pane::Right { x + w } else { x }, y, n, h]);
        if k == Pane::Left {
            x += n;
        }
    }
    map.insert(Pane::Collection, [x, y, w, h]);
    map
}

pub fn stage_link(p: &mut Panel, index: usize) -> Option<usize> {
    let mut copy = p.tiles.get(index)?.clone();
    if p.tiles.len() >= LIMIT || !copy.mount().is_empty() {
        return None;
    }
    let stage = p.desk.stage.get_or_insert_with(Default::default);
    let mut names = (1..=4 * LIMIT).map(|n| format!("part-{n}")).filter(|id| {
        !p.tiles.iter().any(|tile| tile.id == *id)
            && !stage.links.contains_key(id)
            && !stage.links.values().any(|v| v == id)
    });
    let name = if copy.id.is_empty() {
        names.next()?
    } else {
        copy.id.clone()
    };
    copy.id = names.next()?;
    copy.layout.cell = None;
    copy.layout.locked = false;
    let source = stage
        .links
        .get(&name)
        .cloned()
        .unwrap_or_else(|| name.clone());
    stage.links.insert(copy.id.clone(), source);
    if let Some(orig) = p.tiles.get_mut(index) {
        orig.id = name;
    }
    p.tiles.insert(index + 1, copy);
    Some(index + 1)
}

/// Apply a stage mutation to `panel`, returning `Err(i18n_key)` when a limit is hit.
fn apply_stage(
    panel: &mut Panel,
    selection: &mut usize,
    layer: &mut usize,
    change: StageChange,
) -> Result<(), &'static str> {
    let i = *selection;
    let mut p = panel.clone();
    let stage = p.desk.stage.get_or_insert_with(Default::default);
    match change {
        StageChange::Presentation(v) => stage.presentation = v,
        StageChange::Rail(v) => stage.rail = v,
        StageChange::Entrance(v) => stage.entrance = v,
        StageChange::Mask(v) => stage.mask = v,
        StageChange::Shadow => stage.shadow = !stage.shadow,
        StageChange::Gradient => stage.gradient = !stage.gradient,
        StageChange::Follow => stage.follow_orbit = !stage.follow_orbit,
        StageChange::Clear => stage.panes.clear(),
        StageChange::Size(_) | StageChange::Add(_) => {
            if let StageChange::Add(k) = change
                && let Some(z) = k.zone()
                && !p.in_zone(z)
            {
                if p.tiles.len() == LIMIT {
                    return Err("addons.shelf.limit");
                }
                let mut tile = Tile::new(match k {
                    Pane::Left => Source::Selection,
                    Pane::Right => Source::Activity,
                    Pane::Top => Source::Shelf,
                    Pane::Bottom => Source::Playtime,
                    _ => Source::Resume,
                });
                tile.layout.zone = z;
                p.tiles.push(tile);
            }
            let cells = stage_layout(
                &p,
                if let StageChange::Size(n) = change {
                    n
                } else {
                    25
                },
            );
            p.desk.stage.get_or_insert_with(Default::default).panes = cells;
        }
        StageChange::Link => {
            let Some(at) = stage_link(&mut p, i) else {
                return Ok(());
            };
            *selection = at;
            *layer = 0;
        }
        StageChange::Unlink => {
            if let Some(tile) = p.tiles.get(i)
                && let Some(id) = stage.links.remove(&tile.id)
                && let Some(src_parts) =
                    p.tiles.iter().find(|t| t.id == id).map(|t| t.parts.clone())
                && let Some(target) = p.tiles.get_mut(i)
            {
                target.parts = src_parts;
                *layer = 0;
            }
        }
        StageChange::Click(_) | StageChange::Observe => {
            let Some(part) = p.tiles.get_mut(i).and_then(|t| t.parts.get_mut(*layer)) else {
                return Ok(());
            };
            let b = part.binding.get_or_insert_with(Default::default);
            if let StageChange::Click(action) = change {
                b.click = action;
            } else {
                b.follow = !b.follow;
            }
            if **b == Binding::default() {
                part.binding = None;
            }
        }
    }
    if p.desk.stage.as_deref() == Some(&Stage::default()) {
        p.desk.stage = None;
    }
    if p.valid() {
        *panel = p;
        Ok(())
    } else {
        Err("addons.shelf.limit")
    }
}

/// Apply a desktop widget option mutation, returning `Err(i18n_key)` when a limit is hit.
pub fn apply_desk(
    panel: &mut Panel,
    selection: &mut usize,
    layer: &mut usize,
    append: &mut bool,
    op: DeskSet,
) -> Result<(), &'static str> {
    if let DeskSet::Design(change) = op {
        return apply_stage(panel, selection, layer, change);
    }
    let tile = panel.tiles.get_mut(*selection);
    match op {
        DeskSet::MyGames | DeskSet::Design(_) => {}
        DeskSet::Shelf(s) => panel.desk.shelf = s,
        DeskSet::Image(k, source) => {
            let images = &mut panel.desk.images;
            if k.is_empty() {
                images.source = source.unwrap_or_default();
            } else if let Some(v) = source {
                if images.slots.len() < 32 || images.slots.contains_key(&k) {
                    images.slots.insert(k, v);
                } else {
                    return Err("addons.widgets.limit");
                }
            } else {
                images.slots.remove(&k);
            }
        }
        DeskSet::Clear => panel.desk.images.transparent = !panel.desk.images.transparent,
        DeskSet::Fallback => panel.desk.images.cover_fallback = !panel.desk.images.cover_fallback,
        DeskSet::Title => panel.desk.images.title = !panel.desk.images.title,
        DeskSet::Size(size) => panel.desk.images.size = size,
        DeskSet::Grid => panel.desk.grid = !panel.desk.grid,
        DeskSet::Vertical => panel.desk.vertical = !panel.desk.vertical,
        DeskSet::Fill => {
            panel.desk.grid = true;
            for t in &mut panel.tiles {
                if !t.layout.locked {
                    t.layout.cell = None;
                }
            }
        }
        DeskSet::Search(search) => panel.desk.search = search,
        DeskSet::Save if panel.snapshots.len() < 3 => panel.snapshots.push(panel.snapshot()),
        DeskSet::Recall(i) => {
            if let Some(snap) = panel.snapshots.get(i).cloned() {
                panel.restore(snap);
                *selection = 0;
                *layer = 0;
                *append = false;
            }
        }
        DeskSet::Drop(i) if i < panel.snapshots.len() => {
            panel.snapshots.remove(i);
        }
        DeskSet::Frame(key, frame) => {
            if frame == Frame::Off {
                panel.desk.frames.remove(&key);
            } else if panel.desk.frames.len() < 32 || panel.desk.frames.contains_key(&key) {
                panel.desk.frames.insert(key, frame);
            } else {
                return Err("addons.widgets.limit");
            }
        }
        _ => {
            if let Some(t) = tile {
                match op {
                    DeskSet::TileImage(v) => t.layout.image = v,
                    DeskSet::Lock => t.layout.locked = !t.layout.locked,
                    DeskSet::Place(c) => {
                        t.layout.cell = Some(c);
                        panel.desk.grid = true;
                    }
                    DeskSet::Layout(layout) => {
                        if layout.height != t.layout.height {
                            panel.desk.grid = true;
                        }
                        t.layout = layout;
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

#[derive(Default, Clone, Debug)]
struct CardEntry {
    names: BTreeSet<String>,
    slots: BTreeSet<&'static str>,
}

#[derive(Default, Clone, Debug)]
pub struct CatalogData {
    recipes: BTreeMap<String, CardEntry>,
}

impl CatalogData {
    pub fn len(&self) -> usize {
        self.recipes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.recipes.contains_key(key)
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.recipes.keys()
    }
    pub fn first_name(&self, key: &str) -> Option<&str> {
        self.recipes.get(key)?.names.first().map(String::as_str)
    }
    pub fn slots(&self, key: &str) -> Option<impl Iterator<Item = &'static str> + '_> {
        Some(self.recipes.get(key)?.slots.iter().copied())
    }
    pub fn has_any_slots(&self) -> bool {
        self.recipes.values().any(|v| !v.slots.is_empty())
    }
    pub fn add(&mut self, book: &Templates) {
        for (id, definition) in &book.definitions {
            let card = self.recipes.entry(id.clone()).or_default();
            if !definition.name.is_empty() && definition.name != *id {
                card.names.insert(definition.name.clone());
            }
            for (slot, binding) in &book.bindings {
                if &binding.use_id == id {
                    card.slots.insert(match slot {
                        Slot::Grid => "grid",
                        Slot::List => "list",
                        Slot::Shelf => "shelf",
                        Slot::Feature => "feature",
                        Slot::Details => "details",
                        Slot::Game => "game",
                    });
                }
            }
        }
    }

    pub fn inherited(&self, id: &str) -> &'static str {
        self.recipes
            .get(id)
            .and_then(|card| card.slots.first().copied())
            .unwrap_or("")
    }

    pub fn image_spec(&self, images: &Images, key: &str) -> crate::desktop::ImageSpec {
        if self.recipes.contains_key(key) {
            crate::desktop::ImageSpec::for_slot(images, self.inherited(key), Some(key), None)
        } else {
            crate::desktop::ImageSpec::for_slot(images, key, None, None)
        }
    }
}

pub fn encode_panel(panel: &Panel) -> anyhow::Result<String> {
    let mut copy = panel.clone();
    copy.snapshots.clear();
    copy.base = None;
    anyhow::ensure!(copy.valid(), "invalid dashboard");
    for t in &copy.tiles {
        crate::public_text::field("folder", &t.layout.folder)?;
        for p in &t.parts {
            crate::public_text::field("title", &p.title)?;
            crate::public_text::field("value", &p.value)?;
        }
    }
    for label in copy.desk.pages.iter().chain(copy.desk.frames.keys()) {
        crate::public_text::field("label", label)?;
    }
    Ok(serde_json::to_string(&copy)?)
}

pub fn decode_panel(text: &str) -> Option<Snapshot> {
    if text.len() > 128 * 1024 {
        return None;
    }
    let p: Panel = serde_json::from_str(text).ok()?;
    Some(p.snapshot())
}

pub fn projected_panel(panel: &Panel, selection: usize) -> Panel {
    let mut out = panel.clone();
    out.expand_links();
    if let Some(active) = panel.tiles.get(selection) {
        let selected = &active.layout;
        out.tiles.retain(|t| {
            t.layout.zone == selected.zone
                && t.layout.page == selected.page
                && (t.layout.folder.is_empty() || t.layout.folder == selected.folder)
        });
        for t in &mut out.tiles {
            t.layout.folder.clear();
        }
    }
    out
}

#[derive(Clone, Debug)]
pub enum PanelMutation {
    Add(Source),
    Rows(u8),
    Remove,
    RemovePart,
    Clone,
    Move(usize),
    Span(u8),
    Finish(Finish),
    Filter(Filter),
    Value(String),
    Hide,
}

/// Apply structural tile/part mutations on `panel`, returning `Err(i18n_key)` on limit.
pub fn apply_panel_mutation(
    panel: &mut Panel,
    selection: &mut usize,
    layer: &mut usize,
    append: &mut bool,
    op: PanelMutation,
) -> Result<(), &'static str> {
    let i = *selection;
    let len = panel.tiles.len();
    match op {
        PanelMutation::Add(source)
            if *append && panel.tiles.get(i).is_some_and(|t| t.parts.len() < PARTS) =>
        {
            if let Some(tile) = panel.tiles.get_mut(i) {
                *layer = tile.parts.len();
                tile.parts.push(Part::new(source));
            }
            *append = false;
        }
        PanelMutation::Add(source) if len < LIMIT && !*append => {
            panel.tiles.push(Tile::new(source));
            *selection = len;
            *layer = 0;
        }
        PanelMutation::Rows(rows) => panel.rows = rows,
        PanelMutation::Remove if i < len => {
            let removed = panel.tiles.remove(i);
            if let Some(stage) = panel.desk.stage.as_mut() {
                stage
                    .links
                    .retain(|to, from| to != &removed.id && from != &removed.id);
            }
            *layer = 0;
            *append = false;
        }
        PanelMutation::RemovePart
            if panel
                .tiles
                .get(i)
                .is_some_and(|t| t.parts.len() > 1 && *layer < t.parts.len()) =>
        {
            if let Some(tile) = panel.tiles.get_mut(i) {
                tile.parts.remove(*layer);
            }
            *layer = 0;
        }
        PanelMutation::Clone if i < len && len < LIMIT => {
            if let Some(mut copy) = panel.tiles.get(i).cloned() {
                copy.id.clear();
                copy.layout.locked = false;
                copy.layout.cell = None;
                panel.tiles.insert(i + 1, copy);
                *selection += 1;
                *append = false;
            }
        }
        PanelMutation::Move(j) if j < len => {
            move_tile(&mut panel.tiles, i, j);
            *selection = j;
        }
        PanelMutation::Span(n) => {
            if let Some(tile) = panel.tiles.get_mut(i) {
                tile.span = n;
            }
        }
        PanelMutation::Finish(f) => {
            if let Some(tile) = panel.tiles.get_mut(i) {
                tile.finish = f;
            }
        }
        PanelMutation::Filter(f) => {
            if let Some(p) = panel.tiles.get_mut(i).and_then(|t| t.parts.get_mut(*layer)) {
                p.filter = f;
                p.value.clear();
            }
        }
        PanelMutation::Value(v) => {
            if let Some(p) = panel.tiles.get_mut(i).and_then(|t| t.parts.get_mut(*layer)) {
                p.value = v;
            }
        }
        PanelMutation::Hide => {
            if let Some(p) = panel.tiles.get_mut(i).and_then(|t| t.parts.get_mut(*layer)) {
                p.hide_empty = !p.hide_empty;
            }
        }
        _ => return Err("addons.widgets.limit"),
    }
    Ok(())
}
