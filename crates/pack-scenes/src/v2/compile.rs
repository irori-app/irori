use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, ensure};

use super::*;
use crate::surfaces::{Template, valid_id};

impl CompositionV2 {
    pub fn compile(&self, _template: Template) -> Result<PreparedV2> {
        ensure!(
            self.version == COMPOSITION_VERSION_V2,
            "composition v2 requires `version: 2`, got {}",
            self.version
        );
        ensure!(
            self.state.len() <= MAX_STATE_KEYS,
            "scene.state exceeds {MAX_STATE_KEYS} keys"
        );
        for (key, decl) in &self.state {
            decl.validate(key)?;
        }
        if let Some(drawer) = &self.drawer {
            drawer.check()?;
        }

        let mut seen_ids = BTreeSet::new();
        let root = compile_node(&self.root, 1, &self.state, &mut seen_ids)?;
        validate_focus_neighbors(&root, &seen_ids)?;

        Ok(PreparedV2 {
            root,
            state: self.state.clone(),
            drawer: self.drawer.clone(),
            node_count: seen_ids.len(),
        })
    }
}

fn compile_node<'a>(
    node: &'a NodeV2,
    depth: usize,
    state_decls: &BTreeMap<String, StateDecl>,
    seen_ids: &mut BTreeSet<&'a str>,
) -> Result<CompiledNodeV2> {
    // V2 is a tree with no expansion: every visit admits one unique ID.
    let id = node.id.as_str();
    ensure!(
        seen_ids.len() < MAX_WALK_STEPS_V2,
        "scene v2 traversal exceeded {MAX_WALK_STEPS_V2} steps"
    );
    ensure!(
        depth <= MAX_DEPTH_V2,
        "scene v2 depth exceeds {MAX_DEPTH_V2} at `{id}`"
    );
    ensure!(
        seen_ids.len() < MAX_NODES_V2,
        "scene v2 exceeds {MAX_NODES_V2} nodes"
    );
    ensure!(valid_id(id), "invalid node id `{id}`");
    ensure!(seen_ids.insert(id), "duplicate scene v2 node id `{id}`");

    validate_node_fields(node, state_decls)?;

    let parse_when = |when: &Option<String>| when.as_deref().map(Expr::parse).transpose();
    let when_expr = parse_when(&node.when).with_context(|| format!("node `{id}`.when"))?;
    ensure!(
        node.variants.len() <= MAX_VARIANTS_PER_NODE,
        "node `{id}` exceeds {MAX_VARIANTS_PER_NODE} variants"
    );
    let mut variants = Vec::with_capacity(node.variants.len());
    for (idx, rule) in node.variants.iter().enumerate() {
        validate_variant_rule(rule, id, idx)?;
        variants.push(CompiledVariant {
            rule: rule.clone(),
            when_expr: parse_when(&rule.when)
                .with_context(|| format!("node `{id}`.variants[{idx}].when"))?,
        });
    }

    let raw_children = if node.layers.is_empty() {
        &node.children
    } else {
        ensure!(
            node.kind == KindV2::Stack,
            "node `{id}` only supports `layers` on kind `stack`"
        );
        ensure!(
            node.children.is_empty(),
            "stack `{id}` must use either `layers` or `children`, not both"
        );
        &node.layers
    };
    ensure!(
        node.kind != KindV2::Stack || raw_children.len() <= MAX_LAYERS_V2,
        "stack `{id}` exceeds {MAX_LAYERS_V2} layers"
    );
    ensure!(
        node.kind.is_container() || raw_children.is_empty(),
        "leaf node `{id}` ({:?}) cannot have children",
        node.kind
    );

    let mut children = Vec::with_capacity(raw_children.len());
    for child in raw_children {
        children.push(compile_node(child, depth + 1, state_decls, seen_ids)?);
    }

    let source_field = if node.kind == KindV2::Progress {
        node.source
            .as_deref()
            .map(FieldRef::parse)
            .transpose()
            .with_context(|| format!("node `{id}`.source"))?
    } else {
        None
    };

    Ok(CompiledNodeV2 {
        node: node.clone(),
        when_expr,
        source_field,
        variants,
        children,
    })
}

fn validate_node_fields(node: &NodeV2, state_decls: &BTreeMap<String, StateDecl>) -> Result<()> {
    let id = &node.id;
    let context = || format!("node `{id}`");
    if let Some(inset) = node.inset {
        inset.check().with_context(context)?;
    }
    ensure!(
        node.columns.len() <= MAX_GRID_TRACKS && node.rows.len() <= MAX_GRID_TRACKS,
        "grid `{id}` exceeds {MAX_GRID_TRACKS} tracks"
    );
    for t in node.columns.iter().chain(node.rows.iter()) {
        t.check().with_context(|| format!("grid `{id}`"))?;
    }
    for (name, val) in [
        ("gap_rem", node.gap_rem),
        ("padding_rem", node.padding_rem),
        ("width_rem", node.width_rem),
        ("height_rem", node.height_rem),
        ("max_width_rem", node.max_width_rem),
        ("max_height_rem", node.max_height_rem),
        ("backdrop_blur_rem", node.backdrop_blur_rem),
        ("blur_rem", node.blur_rem),
    ] {
        if let Some(v) = val {
            ensure!(
                v.is_finite() && (0.0..=256.0).contains(&v),
                "node `{id}`.{name} must be within 0..=256 rem"
            );
        }
    }
    if let Some(g) = node.grow {
        ensure!(
            g.is_finite() && (0.0..=16.0).contains(&g),
            "node `{id}`.grow must be within 0..=16"
        );
    }
    if let Some(q) = &node.query {
        q.check().with_context(context)?;
    }
    if let Some(o) = node.orbit {
        o.check().with_context(context)?;
    }
    if node.kind == KindV2::ExtensionSlot {
        let spec = node
            .extension_slot
            .as_ref()
            .with_context(|| format!("extension_slot node `{id}` requires `extension_slot`"))?;
        spec.check().with_context(context)?;
    }
    if let Some(action) = &node.on_press {
        match action {
            StateAction::SetState { key, value } => {
                let decl = state_decls.get(key).with_context(|| {
                    format!("node `{id}` references undeclared scene.state key `{key}`")
                })?;
                ensure!(
                    decl.accepts(value),
                    "node `{id}` sets invalid value for scene.state key `{key}`"
                );
            }
            StateAction::ToggleState { key } => {
                ensure!(
                    state_decls.contains_key(key),
                    "node `{id}` toggles undeclared scene.state key `{key}`"
                );
            }
            StateAction::ToggleAllGames | StateAction::OpenSearch | StateAction::OpenAppearance => {
            }
        }
    }
    Ok(())
}

fn validate_variant_rule(rule: &VariantRule, node_id: &str, idx: usize) -> Result<()> {
    if let (Some(from), Some(below)) = (rule.from_rem, rule.below_rem) {
        ensure!(
            from < below && below <= 512,
            "node `{node_id}`.variants[{idx}]: invalid rem range"
        );
    }
    for (field, value, range) in [
        ("aspect_min", rule.aspect_min, 0.25..=6.0),
        ("opacity", rule.opacity, 0.0..=1.0),
        ("scale", rule.scale, 0.5..=2.0),
    ] {
        ensure!(
            value.is_none_or(|v| range.contains(&v)),
            "node `{node_id}`.variants[{idx}]: {field} must be within {range:?}"
        );
    }
    Ok(())
}

fn validate_focus_neighbors(node: &CompiledNodeV2, seen_ids: &BTreeSet<&str>) -> Result<()> {
    if let Some(neighbors) = &node.node.focus_neighbors {
        for (dir, target) in [
            ("up", &neighbors.up),
            ("down", &neighbors.down),
            ("left", &neighbors.left),
            ("right", &neighbors.right),
        ] {
            if let Some(target_id) = target {
                ensure!(
                    seen_ids.contains(target_id.as_str()),
                    "node `{}`.focus_neighbors.{dir} references unknown node `{target_id}`",
                    node.node.id
                );
            }
        }
    }
    for child in &node.children {
        validate_focus_neighbors(child, seen_ids)?;
    }
    Ok(())
}
