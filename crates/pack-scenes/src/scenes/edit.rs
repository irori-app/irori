//! An edit is evaluated against a private copy and checked in its entirety.
//! Preview, pointer, keyboard and controller can share a transaction. Dropping
//! the result cancels it; only the caller commits a successful edit to history.
use super::*;
use anyhow::{Context as _, bail};
use motion::{Event, Motion, Rule};
use std::collections::BTreeSet;

// Use the resolved children so a linked caption also occupies a slot.
// Only authoring uses these defaults. Loading a package never relocates its art.
fn caption_slot(stack: &Node) -> Option<u8> {
    if stack.kind != Kind::Stack || !stack.children.iter().any(|n| n.kind == Kind::Banner) {
        return None;
    }
    [75, 50].into_iter().find(|&y| {
        stack
            .children
            .iter()
            .filter(|n| n.kind == Kind::Layer)
            .all(|n| n.style.y_percent.unwrap_or(0).abs_diff(y) >= 15)
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Before(String),
    After(String),
    Into(String),
    /// Reflow existing siblings without rebuilding their IDs or motion.
    Direction(Kind),
    Wrap(Kind),
    Insert(Kind),
    AddRegion(Region),
    Ungroup,
    Remove,
    Duplicate,
    Link {
        name: String,
        license: String,
        credits: String,
    },
    Describe {
        name: String,
        license: String,
        credits: String,
    },
    Unlink,
    Fill {
        slot: String,
        role: Option<Kind>,
    },
    Reuse(String),
    Caption(String),
    ReplacePublicText(Box<crate::public_text::Finding>, String),
    Appearance {
        style: Style,
        portable: bool,
        shared: bool,
    },
    /// An authored named rule or the built-in wide layout. Does not change
    /// the base or rewrite the condition of an existing rule.
    Variant {
        name: String,
        style: Style,
        shared: bool,
    },
    ShowWhen(Conditions),
    Transition(Rule),
    /// One transaction for the complete selection, checked after replacement.
    Synchronize(Vec<Rule>),
    Clear(Event),
    ResetMotion,
    Options(Options),
    Cards(Option<std::sync::Arc<templates::Templates>>),
}

impl Node {
    fn used_ids(&self) -> BTreeSet<String> {
        let mut taken = BTreeSet::new();
        self.visit(&mut |n, _| {
            taken.insert(n.id.clone());
        });
        taken
    }
    fn add_region(&mut self, id: &str, region: Region) -> Result<String> {
        let mut taken = self.used_ids();
        let key = fresh(&mut taken, "region")?;
        let mut new = Node::new(&key, Kind::Widget);
        new.style.region = Some(region);
        let target = self.find(id).context("no selection")?;
        if region == Region::Details && target.kind == Kind::Cards {
            let item = self.find_mut(id).context("missing collection")?;
            let mut split = Node::new(fresh(&mut taken, "split")?, Kind::Row);
            split.style.stack_below_rem = Some(48);
            new.style.width_percent = Some(32);
            new.style.min_width = Some(14.);
            split.children.push(std::mem::replace(item, split.clone()));
            split.children.push(new);
            *item = split;
        } else if target.kind.container() {
            self.find_mut(id)
                .context("no container")?
                .children
                .push(new);
        } else {
            let (items, i) = self.locate(id)?;
            items.insert(i, new);
        }
        Ok(key)
    }
    fn redirect(&mut self, id: &str, template: Template, kind: Kind) -> Result<()> {
        let editable =
            template.allows_reorder() || (template == Template::Library && self.board_enabled());
        let node = self.find_mut(id).context("missing group")?;
        ensure!(
            editable
                && matches!(node.kind, Kind::Row | Kind::Column)
                && matches!(kind, Kind::Row | Kind::Column),
            "select a row or column"
        );

        node.kind = kind;
        if kind == Kind::Column {
            node.style.stack_below_rem = None;
            for variant in &mut node.variants {
                variant.style.stack_below_rem = None;
            }
        } else {
            node.style
                .stack_below_rem
                .get_or_insert(if template == Template::Dashboard {
                    Dashboard::MIN_SPLIT
                } else {
                    75
                });
        }
        Ok(())
    }

    /// In Home, the hero stays above the shelves. Only branches containing
    /// shelves contribute to the native list order.
    pub fn reorders_in(&self, template: Template) -> bool {
        match template {
            Template::Home => {
                matches!(
                    self.kind,
                    Kind::Installed | Kind::ContinuePlaying | Kind::Extensions | Kind::Collections
                ) || self.children.iter().any(|n| n.reorders_in(template))
            }
            _ => template.allows_reorder(),
        }
    }

    /// A stack paints every decoration behind its one foreground child.
    /// Use expanded roles here, including when the author selected an instance.
    pub fn shares_order(
        &self,
        template: Template,
        options: Options,
        id: &str,
        other: &str,
    ) -> bool {
        if options.cover_right.is_some()
            && let Some(pin) = self.cover_branch()
            && (pin.id == id || pin.id == other)
        {
            return false;
        }
        let Some(item) = self.find(id) else {
            return false;
        };
        let Some(peer) = self.find(other) else {
            return false;
        };
        if !(template == Template::Library && self.board_enabled()
            || item.reorders_in(template) && peer.reorders_in(template))
        {
            return false;
        }
        self.parent_of(id).is_none_or(|p| {
            p.kind != Kind::Stack
                || !p.children.iter().any(|n| n.id == other)
                || item.kind.decoration() && peer.kind.decoration()
        })
    }

    pub fn parent_of(&self, id: &str) -> Option<&Node> {
        if self.children.iter().any(|c| c.id == id) {
            Some(self)
        } else {
            self.children.iter().find_map(|c| c.parent_of(id))
        }
    }

    pub fn visit(&self, f: &mut impl FnMut(&Node, usize)) {
        fn walk(node: &Node, depth: usize, f: &mut impl FnMut(&Node, usize)) {
            f(node, depth);
            for c in &node.children {
                walk(c, depth + 1, f);
            }
        }
        walk(self, 0, f);
    }

    pub fn appearance(&self, portable: bool) -> Style {
        self.variant_style(portable.then_some("portable"))
    }

    /// A missing override inherits each property independently.
    pub fn variant_style(&self, name: Option<&str>) -> Style {
        let Some(name) = name else { return self.style };
        self.variants
            .iter()
            .find(|v| v.name == name)
            .map(|v| v.style)
            .unwrap_or_default()
    }

    fn set_style(
        &mut self,
        name: Option<&str>,
        style: Style,
        inherited: Option<Conditions>,
    ) -> Result<()> {
        let Some(name) = name else {
            self.style = style;
            return Ok(());
        };
        let standard = match name {
            "portable" => Some(Conditions {
                below_rem: Some(75),
                ..Default::default()
            }),
            "wide" => Some(Conditions {
                from_rem: Some(75),
                ..Default::default()
            }),
            _ => None,
        };
        if let Some(index) = self.variants.iter().position(|v| v.name == name) {
            // Reset sparse instance overrides and reproducible presets. Keep an
            // author's custom predicate editable even after its last field is reset.
            if style == Style::default()
                && (inherited.is_some() || Some(self.variants[index].when) == standard)
            {
                self.variants.remove(index);
            } else {
                self.variants[index].style = style;
            }
        } else if style != Style::default() {
            let when = inherited.or(standard).context("unknown variant")?;
            self.variants.push(Variant {
                name: name.to_owned(),
                when,
                style,
            });
        }
        Ok(())
    }

    fn locate(&mut self, id: &str) -> Result<(&mut Vec<Node>, usize)> {
        let parent = self.parent_of(id).context("select a child")?.id.clone();
        let children = &mut self.find_mut(&parent).context("missing group")?.children;
        let index = children
            .iter()
            .position(|n| n.id == id)
            .context("missing block")?;
        Ok((children, index))
    }
}

// Placement belongs to the parent grid. Do not bake it into a reusable definition.
fn take_cell(node: &mut Node, mut outer: Option<&mut Node>) {
    fn split(style: &mut Style) -> Style {
        Style {
            grid_column: style.grid_column.take(),
            grid_row: style.grid_row.take(),
            span: style.span.take(),
            row_span: style.row_span.take(),
            ..Style::default()
        }
    }
    let cell = split(&mut node.style);
    if let Some(dest) = &mut outer {
        dest.style = cell;
    }
    for variant in &mut node.variants {
        let style = split(&mut variant.style);
        if style != Style::default()
            && let Some(dest) = &mut outer
        {
            dest.variants.push(Variant {
                style,
                ..variant.clone()
            });
        }
    }
    node.variants.retain(|v| v.style != Style::default());
}

fn reuse(current: &mut Node, template: Template, definition: &Node, key: String) -> Result<()> {
    let id = current.id.clone();
    ensure!(
        (template.blocks().contains(&definition.kind) && template.blocks().contains(&current.kind))
            || (matches!(template, Template::Game | Template::Library)
                && current.kind == Kind::Widget
                && definition.kind == Kind::Widget),
        "reuse a native slot"
    );
    let mut instance = Node::new(&id, Kind::Instance);
    instance.component = Some(key);
    instance.when = current.when;
    instance.variants = std::mem::take(&mut current.variants);
    if definition.kind != current.kind {
        instance.fills.insert(definition.id.clone(), current.kind);
    }
    // The placement belongs to this cell. Keep it when changing its content.
    instance.style.grid_row = current.style.grid_row;
    instance.style.grid_column = current.style.grid_column;
    instance.style.span = current.style.span;
    instance.style.row_span = current.style.row_span;
    *current = instance;

    Ok(())
}

fn fresh(taken: &mut BTreeSet<String>, stem: &str) -> Result<String> {
    for i in 0..=MAX_NODES {
        let id = if i == 0 {
            stem.to_owned()
        } else {
            format!("{stem}-{i}")
        };
        if taken.insert(id.clone()) {
            return Ok(id);
        }
    }
    bail!("no more blocks")
}

fn rename(
    node: &mut Node,
    taken: &mut BTreeSet<String>,
    ids: &mut BTreeMap<String, String>,
) -> Result<()> {
    let id = fresh(taken, node.kind.id())?;
    ids.insert(std::mem::replace(&mut node.id, id.clone()), id);
    for child in &mut node.children {
        rename(child, taken, ids)?;
    }
    Ok(())
}

impl Scene {
    pub fn edited(&self, surface: &str, id: &str, edit: Edit) -> Result<(Self, String)> {
        let (next, selected, _) = self.apply_edit(surface, id, edit)?;
        Ok((next, selected))
    }

    /// Validate a tentative gesture with the same rules as a committed edit.
    /// Reuse its checked expansion for drawing, without touching history.
    pub fn preview_edit(&self, surface: &str, id: &str, edit: Edit) -> Result<Prepared> {
        let (_, _, preview) = self.apply_edit(surface, id, edit)?;
        Ok(preview)
    }

    fn apply_edit(&self, surface: &str, id: &str, edit: Edit) -> Result<(Self, String, Prepared)> {
        let original = self.prepare(surface)?;
        let mut next = self.clone();
        let selected = match edit {
            Edit::Synchronize(rules) => {
                ensure!((2..=64).contains(&rules.len()), "select 2 to 64 tracks");
                let motion = next.motion.get_or_insert_with(|| Motion {
                    version: 1,
                    rules: vec![],
                });
                motion.rules.retain(|r| {
                    !rules
                        .iter()
                        .any(|new| new.target == r.target && new.event == r.event)
                });
                motion.rules.extend(rules);
                id.to_owned()
            }
            Edit::Transition(rule) => {
                let motion = next.motion.get_or_insert_with(|| Motion {
                    version: 1,
                    rules: vec![],
                });
                motion
                    .rules
                    .retain(|r| (r.event, &r.target) != (rule.event, &rule.target));
                motion.rules.push(rule);
                id.to_owned()
            }
            Edit::Appearance {
                style,
                portable,
                shared,
            } => {
                next.set_style(id, portable.then_some("portable"), style, shared)?;
                id.to_owned()
            }
            Edit::Variant {
                name,
                style,
                shared,
            } => {
                next.set_style(id, Some(&name), style, shared)?;
                id.to_owned()
            }
            Edit::Cards(cards) => {
                ensure!(
                    matches!(surface, "desktop.library" | "desktop.game"),
                    "desktop templates only"
                );
                next.cards = cards;
                id.to_owned()
            }
            Edit::Options(o) => {
                next.options = o;
                id.to_owned()
            }
            Edit::ResetMotion => {
                next.motion = None;
                id.to_owned()
            }
            Edit::Clear(event) => {
                if let Some(m) = &mut next.motion {
                    m.rules.retain(|r| r.target != id || r.event != event);
                    if m.rules.is_empty() {
                        next.motion = None;
                    }
                }
                id.to_owned()
            }
            Edit::AddRegion(region) => {
                ensure!(surface == "desktop.library", "select the desktop library");
                next.composition
                    .as_mut()
                    .context("no scene")?
                    .root
                    .add_region(id, region)?
            }
            Edit::Ungroup => {
                ensure!(
                    matches!(surface, "desktop.library" | "desktop.game"),
                    "desktop groups only"
                );
                let root = &mut next.composition.as_mut().context("no scene")?.root;
                let selected = root.parent_of(id).context("keep the root")?.id.clone();
                let (items, i) = root.locate(id)?;
                let group = items.remove(i);
                ensure!(
                    group.kind.container() && !group.children.is_empty(),
                    "select a populated group"
                );
                ensure!(
                    !next
                        .motion
                        .as_ref()
                        .is_some_and(|m| m.rules.iter().any(|r| r.target == id)),
                    "remove group motion first"
                );
                items.splice(i..i, group.children);
                selected
            }
            other => next.edit_tree(
                original.template,
                original.root.as_ref().context("missing tree")?,
                id,
                other,
            )?,
        };
        let prepared = next.prepare(surface)?;
        Ok((next, selected, prepared))
    }

    fn set_style(
        &mut self,
        id: &str,
        name: Option<&str>,
        style: Style,
        shared: bool,
    ) -> Result<()> {
        let doc = self.composition.as_mut().context("choose a layout")?;
        let node = doc.root.find_mut(id).context("missing block")?;
        // A definition may itself point to another component. Only an
        // existing ancestor rule can be removed and inherited again safely.
        let parent_rule = |start: &Node| -> Option<Conditions> {
            let mut key = start.component.as_ref()?;
            let name = name?;
            for _ in 0..MAX_DEPTH {
                let root = &doc.components.get(key)?.root;
                if let Some(rule) = root.variants.iter().find(|v| v.name == name) {
                    return Some(rule.when);
                }
                key = root.component.as_ref()?;
            }
            None
        };
        if shared {
            let k = node.component.as_ref().context("link a component first")?;
            let inherited = doc.components.get(k).and_then(|d| parent_rule(&d.root));
            let definition = doc.components.get_mut(k).context("unknown component")?;
            if definition.root.variant_style(name) == style {
                return Ok(());
            }
            definition.root.set_style(name, style, inherited)?;
            definition.version = definition
                .version
                .checked_add(1)
                .context("maximum version reached")?;
        } else {
            let inherited = parent_rule(node);
            node.set_style(name, style, inherited)?;
        }
        Ok(())
    }

    fn edit_tree(
        &mut self,
        template: Template,
        expanded: &Node,
        id: &str,
        edit: Edit,
    ) -> Result<String> {
        let doc = self.composition.as_mut().context("choose a layout")?;
        let mut selected = id.to_owned();
        let root = &mut doc.root;
        let node = root.find(id).context("select a block")?;
        let mut taken = root.used_ids();
        match edit {
            Edit::Before(ref target) | Edit::After(ref target) | Edit::Into(ref target) => {
                ensure!(
                    node.find(target).is_none(),
                    "choose a destination outside this group"
                );
                ensure!(
                    matches!(edit, Edit::Into(_))
                        || expanded.shares_order(template, self.options, id, target),
                    "these blocks have a fixed relative order"
                );
                let (siblings, index) = root.locate(id)?;
                let mut moved = siblings.remove(index);
                moved.style.order = None;
                if matches!(edit, Edit::Into(_)) {
                    let dest = root.find_mut(target).context("missing destination")?;
                    ensure!(dest.kind.container(), "select a group");
                    if dest.kind != Kind::Grid {
                        take_cell(&mut moved, None);
                    }
                    dest.children.push(moved);
                } else {
                    let (dest, pos) = root.locate(target)?;
                    dest.insert(pos + usize::from(matches!(edit, Edit::After(_))), moved);
                }
            }
            Edit::Direction(kind) => root.redirect(id, template, kind)?,
            Edit::Wrap(kind) => {
                ensure!(kind.container(), "choose a container");
                selected = fresh(&mut taken, kind.id())?;
                let child = root.find_mut(id).context("missing item")?;
                let mut previous = std::mem::replace(child, Node::new(&selected, kind));
                take_cell(&mut previous, Some(child));
                child.children.push(previous);
            }
            Edit::Insert(kind) => {
                selected = fresh(&mut taken, kind.id())?;
                let mut new = super::examples::block(kind);
                new.id = selected.clone();
                if kind == Kind::Widget && template == Template::Library {
                    new.style.region = Some(Region::Feature);
                }
                if kind == Kind::Layer {
                    new.caption = Some(selected.clone());
                }
                let dest = if node.kind.container() {
                    id.to_owned()
                } else {
                    root.parent_of(id).context("select a group")?.id.clone()
                };
                if kind == Kind::Layer {
                    new.style.width_percent = Some(30);
                    new.style.y_percent = expanded.find(&dest).and_then(caption_slot);
                }
                root.find_mut(&dest)
                    .context("missing group")?
                    .children
                    .push(new);
            }
            Edit::Remove => {
                selected = root.parent_of(id).context("keep the root")?.id.clone();
                if let Some(m) = &mut self.motion {
                    let subtree = expanded.find(id).context("missing instance")?;
                    m.rules.retain(|r| subtree.find(&r.target).is_none());
                    if m.rules.is_empty() {
                        self.motion = None;
                    }
                }
                let (siblings, index) = root.locate(id)?;
                siblings.remove(index);
            }
            Edit::Duplicate => {
                let mut copy = node.clone();
                if expanded.find(id).is_some_and(|n| n.kind == Kind::Layer)
                    && let Some(y) = expanded.parent_of(id).and_then(caption_slot)
                {
                    copy.style.y_percent = Some(y);
                }
                let mut names = BTreeMap::new();
                rename(&mut copy, &mut taken, &mut names)?;
                selected = copy.id.clone();
                if let Some(m) = &mut self.motion {
                    let copies: Vec<_> = m
                        .rules
                        .iter()
                        .filter_map(|r| {
                            let mut rule = r.clone();
                            rule.target = names.get(&r.target)?.clone();
                            Some(rule)
                        })
                        .collect();
                    m.rules.extend(copies);
                }
                let (siblings, index) = root.locate(id)?;
                siblings.insert(index + 1, copy);
            }
            Edit::Link {
                name,
                license,
                credits,
            } => {
                ensure!(node.component.is_none(), "already linked");
                let mut keys = doc.components.keys().cloned().collect();
                let key = fresh(&mut keys, "card")?;
                let instance = root.find_mut(id).context("missing block")?;
                let mut definition = std::mem::replace(instance, Node::new(id, Kind::Instance));
                take_cell(&mut definition, Some(instance));
                instance.component = Some(key.clone());
                if let Some(m) = &mut self.motion {
                    for r in &mut m.rules {
                        if r.target != id && definition.find(&r.target).is_some() {
                            r.target = format!("{id}.{}", r.target);
                        }
                    }
                }
                doc.components.insert(
                    key,
                    Component {
                        name,
                        license,
                        credits,
                        version: 1,
                        root: definition,
                    },
                );
            }
            Edit::Fill { slot, role } => {
                let item = root.find_mut(id).context("unknown instance")?;
                ensure!(item.component.is_some(), "link a component first");
                if let Some(kind) = role {
                    item.fills.insert(slot, kind);
                } else {
                    item.fills.remove(&slot);
                }
            }
            Edit::Reuse(key) => {
                let definition = &doc.components.get(&key).context("unknown component")?.root;
                reuse(
                    root.find_mut(id).context("missing recipient")?,
                    template,
                    definition,
                    key,
                )?;
            }
            Edit::Describe {
                name,
                license,
                credits,
            } => {
                let key = node.component.as_ref().context("link a component first")?;
                let c = doc.components.get_mut(key).context("unknown component")?;
                if c.name != name || c.license != license || c.credits != credits {
                    c.name = name;
                    c.license = license;
                    c.credits = credits;
                    c.version = c
                        .version
                        .checked_add(1)
                        .context("maximum version reached")?;
                }
            }
            Edit::Unlink => {
                ensure!(node.component.is_some(), "select an instance");
                let mut copy = expanded.find(id).context("missing instance")?.clone();
                let mut names = BTreeMap::new();
                for child in &mut copy.children {
                    rename(child, &mut taken, &mut names)?;
                }
                if let Some(m) = &mut self.motion {
                    for r in &mut m.rules {
                        if let Some(name) = names.get(&r.target) {
                            r.target.clone_from(name);
                        }
                    }
                }
                *root.find_mut(id).context("missing block")? = copy;
            }
            Edit::ReplacePublicText(issue, value) => issue.replace(doc, value)?,
            Edit::Caption(text) => {
                root.find_mut(id).context("missing block")?.caption =
                    (!text.is_empty()).then_some(text);
            }
            Edit::ShowWhen(when) => root.find_mut(id).context("missing block")?.when = when,
            _ => bail!("select a layout operation"),
        }
        Ok(selected)
    }
}
