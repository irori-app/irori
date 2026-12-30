//! Validate before cloning children. Walk references with a decreasing budget,
//! including unused definitions, so expansion cannot grow exponentially.
use super::*;
use crate::surfaces::{template, valid_id};
use anyhow::{Context as _, bail};
use std::collections::BTreeSet;

fn text(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 80
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_alphanumeric() || " +.,_&()'-".contains(c))
}

impl Style {
    pub(super) fn check(self, kind: Kind) -> Result<()> {
        ensure!(
            self.badge.is_none() || kind == Kind::Layer,
            "badges require a decorative layer"
        );
        let bounded =
            |value: Option<f32>, min: f32, max: f32| value.is_none_or(|n| (min..=max).contains(&n));
        ensure!(
            bounded(self.gap, 0., 4.) && bounded(self.inset, 0., 4.),
            "use spacing from 0 to 4 rem"
        );
        ensure!(
            kind.container() || self.gap.is_none(),
            "gap requires a container"
        );
        ensure!(
            self.columns
                .is_none_or(|n| kind == Kind::Grid && (1..=6).contains(&n)),
            "use 1 to 6 columns on a grid"
        );
        ensure!(
            self.stack_below_rem
                .is_none_or(|n| matches!(kind, Kind::Row | Kind::Grid) && (20..=240).contains(&n)),
            "stack rows or grids at 20 to 240 rem"
        );
        ensure!(
            self.width_percent.is_none_or(|n| (5..=100).contains(&n)),
            "width must be 5 to 100 percent"
        );
        ensure!(
            bounded(self.min_width, 1., 160.)
                && bounded(self.max_width, 1., 160.)
                && self.min_width.unwrap_or(0.) <= self.max_width.unwrap_or(160.),
            "check minimum and maximum width"
        );
        ensure!(
            bounded(self.height, 1., 120.)
                && bounded(self.aspect, 0.25, 5.)
                && !(self.height.is_some() && self.aspect.is_some()),
            "set one height (1 to 120 rem) or aspect (0.25 to 5)"
        );
        ensure!(
            self.cell_min.is_none() || (kind == Kind::Grid && bounded(self.cell_min, 4., 80.)),
            "automatic cells need a grid and a minimum of 4 to 80 rem"
        );
        ensure!(
            [self.span, self.row_span, self.grid_column]
                .into_iter()
                .flatten()
                .all(|v| (1..=6).contains(&v))
                && self.grid_row.is_none_or(|v| (1..=64).contains(&v)),
            "use row 1 to 64 and column and spans 1 to 6"
        );
        ensure!(
            bounded(self.offset_x, -32., 32.)
                && bounded(self.offset_y, -32., 32.)
                && [self.shift_x, self.shift_y]
                    .into_iter()
                    .flatten()
                    .all(|v| (-100..=100).contains(&v))
                && [self.pivot_x, self.pivot_y]
                    .into_iter()
                    .flatten()
                    .all(|v| v <= 100),
            "invalid pivot or offset"
        );
        for pos in [self.x_percent, self.y_percent].into_iter().flatten() {
            ensure!(pos <= 100, "coordinates must be 0 to 100 percent");
        }
        Ok(())
    }
}

struct Walk<'a> {
    template: Template,
    components: &'a BTreeMap<String, Component>,
    stack: Vec<&'a str>,
    ids: BTreeSet<String>,
    blocks: BTreeSet<Kind>,
    steps: usize,
}

impl<'a> Walk<'a> {
    fn new(template: Template, doc: &'a Composition) -> Self {
        Self {
            template,
            components: &doc.components,
            stack: Vec::new(),
            ids: BTreeSet::new(),
            blocks: BTreeSet::new(),
            steps: 0,
        }
    }

    fn visit(&mut self, node: &'a Node, prefix: &str, depth: usize) -> Result<Node> {
        self.visit_slots(node, prefix, depth, None)
    }

    fn visit_slots(
        &mut self,
        node: &'a Node,
        prefix: &str,
        depth: usize,
        fills: Option<&BTreeMap<String, Kind>>,
    ) -> Result<Node> {
        self.steps += 1;
        ensure!(
            depth <= MAX_DEPTH && self.stack.len() < MAX_DEPTH,
            "use at most six levels of nesting or links"
        );
        ensure!(
            self.steps <= MAX_NODES * (MAX_DEPTH + 1) && self.ids.len() < MAX_NODES,
            "use at most 64 expanded nodes"
        );
        ensure!(
            valid_id(&node.id) && node.id != "surface",
            "invalid block ID"
        );
        ensure!(
            node.variants.len() <= 8 && node.children.len() <= MAX_NODES,
            "too many variants or children"
        );
        let id = format!("{prefix}{}", node.id);
        ensure!(id.len() <= 80, "shorten the expanded block ID");
        if let Some(key) = node.component.as_deref() {
            ensure!(
                node.kind == Kind::Instance && node.children.is_empty() && node.caption.is_none(),
                "use a childless instance to link a component"
            );
            ensure!(!self.stack.contains(&key), "component cycle at {key}");
            let component = self
                .components
                .get(key)
                .with_context(|| format!("missing component {key}"))?;
            ensure!(node.fills.len() <= 16, "at most 16 named slots");
            for (slot, role) in &node.fills {
                let target = component
                    .root
                    .find(slot)
                    .with_context(|| format!("missing slot {slot} in {key}"))?;
                ensure!(
                    self.template.blocks().contains(&target.kind)
                        && self.template.blocks().contains(role),
                    "slot {slot} must replace a native role on this screen"
                );
            }
            self.stack.push(key);
            let mut expanded =
                self.visit_slots(&component.root, &format!("{id}."), depth, Some(&node.fills))?;
            self.stack.pop();
            self.ids.remove(&expanded.id);
            ensure!(self.ids.insert(id.clone()), "duplicate instance ID {id}");
            expanded.id = id;
            expanded.style = expanded.style.overlay(node.style);
            if node.when != Conditions::default() {
                expanded.when = node.when;
            }
            for (index, variant) in node.variants.iter().enumerate() {
                // Validate before collapsing names into the shared definition.
                ensure!(
                    !node.variants[..index]
                        .iter()
                        .any(|v| v.name == variant.name),
                    "duplicate instance variant {}",
                    variant.name
                );
                if let Some(base) = expanded
                    .variants
                    .iter_mut()
                    .find(|v| v.name == variant.name)
                {
                    // A sparse instance edit should not freeze or erase unrelated
                    // fields from the matching responsive rule. Retain replacement
                    // semantics for a distinct condition or incompatible legacy pair.
                    let merged = base.style.overlay(variant.style);
                    if variant.when == base.when
                        && expanded.style.overlay(merged).check(expanded.kind).is_ok()
                    {
                        base.style = merged;
                    } else {
                        *base = variant.clone();
                    }
                } else {
                    expanded.variants.push(variant.clone());
                }
            }
            return Ok(expanded);
        }
        ensure!(
            node.fills.is_empty() && node.kind != Kind::Instance,
            "fills need a linked instance"
        );
        let kind = fills
            .and_then(|map| map.get(&node.id))
            .copied()
            .unwrap_or(node.kind);
        ensure!(
            kind.container() || node.children.is_empty(),
            "only containers can have children"
        );
        ensure!(self.ids.insert(id.clone()), "duplicate block ID {id}");
        if kind == Kind::Layer {
            ensure!(
                self.template.allows_layer(),
                "decorative layers are not permitted here"
            );
            ensure!(
                node.caption.as_deref().is_none_or(text),
                "use a short, portable caption"
            );
        } else {
            ensure!(
                node.caption.is_none(),
                "only decorative layers accept a caption"
            );
            if !kind.container() {
                ensure!(
                    self.template.blocks().contains(&kind)
                        || (kind == Kind::Widget
                            && matches!(self.template, Template::Game | Template::Library)),
                    "unsupported {kind:?} block on {:?}",
                    self.template
                );
                ensure!(
                    kind == Kind::Widget || self.blocks.insert(kind),
                    "duplicate native {kind:?} block"
                );
            }
        }
        let mut children = Vec::new();
        for (i, child) in node.children.iter().enumerate() {
            children.push(
                self.visit_slots(child, prefix, depth + 1, fills)
                    .with_context(|| format!("{id}.children[{i}]"))?,
            );
        }
        Ok(Node {
            id,
            kind,
            children,
            component: None,
            fills: BTreeMap::new(),
            caption: node.caption.clone(),
            style: node.style,
            variants: node.variants.clone(),
            when: node.when,
        })
    }
}

/// Validate the effective tree again after instance overrides. An essential
/// action cannot disappear through a parent or a narrow-screen variant.
fn validate(node: &Node, template: Template, parent: Option<Kind>) -> Result<bool> {
    let kind = node.kind;
    node.check_desktop(template)?;
    let mut essential = template.essential().contains(&kind);
    let mut layers = 0;
    let mut foreground = 0;
    ensure!(
        kind != Kind::Layer || parent == Some(Kind::Stack),
        "place decorative layers inside a stack"
    );
    for child in &node.children {
        essential |= validate(child, template, Some(kind)).with_context(|| child.id.clone())?;
        if child.kind.decoration() {
            layers += 1;
        } else {
            foreground += 1;
        }
    }
    if kind == Kind::Stack {
        ensure!(
            layers <= MAX_LAYERS && foreground <= 1,
            "a stack allows three decorations and one foreground group"
        );
    }
    node.when.check()?;
    ensure!(node.variants.len() <= 8, "limit expanded variants to eight");
    let mut names = BTreeSet::new();
    for v in &node.variants {
        ensure!(
            valid_id(&v.name) && names.insert(&v.name),
            "invalid or duplicate variant"
        );
        v.when.check()?;
    }
    for style in
        std::iter::once(node.style).chain(node.variants.iter().map(|v| node.style.overlay(v.style)))
    {
        style.check(kind)?;
        let free = style.pivot_x.is_some()
            || style.pivot_y.is_some()
            || style.offset_x.is_some()
            || style.offset_y.is_some()
            || style.shift_x.is_some()
            || style.shift_y.is_some()
            || style.pin_banner.is_some();
        ensure!(
            !free
                || (template == Template::Game
                    && parent == Some(Kind::Stack)
                    && (style.pin_banner.is_none() || kind == Kind::Layer)),
            "pin a game item inside a stack, or a layer to its banner"
        );
        ensure!(
            !style.has_cell() || (template == Template::Game && parent == Some(Kind::Grid)),
            "grid areas must be direct children of a game grid"
        );
        ensure!(
            kind.decoration()
                || template == Template::Game
                || (style.x_percent.is_none() && style.y_percent.is_none()),
            "controls require a native game stage"
        );
        ensure!(
            (style.span.is_none() || parent == Some(Kind::Grid))
                && (template == Template::Game
                    || (style.span.is_none() && style.cell_min.is_none())),
            "cell spans and automatic grids need a game grid"
        );
        ensure!(
            style.badge.is_none() || template == Template::Game,
            "badges require the game page"
        );
        ensure!(
            parent == Some(Kind::Stack) || (style.x_percent.is_none() && style.y_percent.is_none()),
            "free position requires a stack"
        );
        ensure!(
            !essential || (style.hidden != Some(true) && is_default(&node.when)),
            "keep native controls and their ancestors visible"
        );
    }
    Ok(essential)
}

impl Composition {
    pub fn expand(&self, template: Template) -> Result<(Node, BTreeSet<String>)> {
        ensure!(self.version == 1, "composition.version must be 1");
        ensure!(self.components.len() <= 16, "use at most 16 components");
        for (key, c) in &self.components {
            ensure!(
                valid_id(key)
                    && text(&c.name)
                    && text(&c.credits)
                    && text(&c.license)
                    && c.version > 0,
                "components.{key}: provide a valid name, license, credits and positive version"
            );
            let mut walk = Walk::new(template, self);
            let root = walk
                .visit(&c.root, "", 1)
                .with_context(|| format!("components.{key}"))?;
            validate(&root, template, Some(Kind::Stack))?;
        }
        let mut walk = Walk::new(template, self);
        let root = walk.visit(&self.root, "", 1)?;
        ensure!(root.kind.container(), "use a container at the root");
        validate(&root, template, None)?;
        for kind in template.essential() {
            if !walk.blocks.contains(kind) {
                bail!("restore the required {kind:?} block");
            }
        }
        Ok((root, walk.ids))
    }
}

impl Scene {
    pub fn prepare(&self, id: &str) -> Result<Prepared> {
        let template = template(id).context("unknown or protected destination")?;
        let mut targets = BTreeSet::new();
        let mut root = None;
        if let Some(composition) = &self.composition {
            composition.check_surface(id)?;
            let (node, ids) = composition.expand(template).context("composition")?;
            targets = ids;
            root = Some(node);
        }
        if let Some(motion) = &self.motion {
            motion.check_desktop(id)?;
            motion.check(template, &targets).context("motion")?;
            motion.check_targets(root.as_ref()).context("motion")?;
        }
        self.options.check_for(id, template, root.as_ref())?;
        if let Some(b) = &self.cards {
            templates::validate(b, id).context("cards")?;
            templates::targets(b, root.as_ref()).context("cards.layouts")?;
        }
        if let Some(p) = &self.widgets {
            ensure!(
                id == "desktop.library" && p.valid(),
                "invalid desktop library widgets"
            );
        }
        let v2 = self
            .composition_v2
            .as_ref()
            .map(|c| c.compile(template).map(std::sync::Arc::new))
            .transpose()?;
        Ok(Prepared {
            widgets: self.widgets.clone(),
            cards: self.cards.clone(),
            options: self.options,
            template,
            root,
            v2,
            motion: self.motion.clone(),
        })
    }
}

impl Options {
    pub fn check_for(self, id: &str, template: Template, root: Option<&Node>) -> Result<()> {
        self.check(template)?;
        ensure!(
            self.carousel_depth.is_none() || root.is_some(),
            "provide a Home layout for the carousel"
        );
        ensure!(
            id == "desktop.library"
                || (self.caption.is_none()
                    && self.row_size.is_none()
                    && self.filter_label.is_none()),
            "captions, labels and list sizes need the desktop library"
        );
        ensure!(
            self.details.is_none()
                || root
                    .as_ref()
                    .is_some_and(|n| n.first_of_kind(Kind::Information).is_some()),
            "display details need an information block"
        );
        ensure!(
            self.filter_label.is_none()
                || root
                    .as_ref()
                    .is_some_and(|n| n.first_of_kind(Kind::Filters).is_some()),
            "filter label needs a filter block"
        );
        Ok(())
    }
}
