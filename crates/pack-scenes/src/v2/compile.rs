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
        let mut node_count = 0usize;
        let mut walk_steps = 0usize;
        let root = compile_node(
            &self.root,
            1,
            &self.state,
            &mut seen_ids,
            &mut node_count,
            &mut walk_steps,
        )?;

        validate_focus_neighbors(&root, &seen_ids)?;

        Ok(PreparedV2 {
            root,
            state: self.state.clone(),
            drawer: self.drawer.clone(),
            node_count,
        })
    }
}

fn compile_node(
    node: &NodeV2,
    depth: usize,
    state_decls: &BTreeMap<String, StateDecl>,
    seen_ids: &mut BTreeSet<String>,
    node_count: &mut usize,
    walk_steps: &mut usize,
) -> Result<CompiledNodeV2> {
    *walk_steps += 1;
    ensure!(
        *walk_steps <= MAX_WALK_STEPS_V2,
        "scene v2 traversal exceeded {MAX_WALK_STEPS_V2} steps"
    );
    ensure!(
        depth <= MAX_DEPTH_V2,
        "scene v2 depth exceeds {MAX_DEPTH_V2} at `{}`",
        node.id
    );
    *node_count += 1;
    ensure!(
        *node_count <= MAX_NODES_V2,
        "scene v2 exceeds {MAX_NODES_V2} nodes"
    );
    ensure!(valid_id(&node.id), "invalid node id `{}`", node.id);
    ensure!(
        seen_ids.insert(node.id.clone()),
        "duplicate scene v2 node id `{}`",
        node.id
    );

    validate_node_fields(node, state_decls)?;

    let when_expr = node
        .when
        .as_deref()
        .map(Expr::parse)
        .transpose()
        .with_context(|| format!("node `{}`.when", node.id))?;

    ensure!(
        node.variants.len() <= MAX_VARIANTS_PER_NODE,
        "node `{}` exceeds {MAX_VARIANTS_PER_NODE} variants",
        node.id
    );
    let mut variants = Vec::with_capacity(node.variants.len());
    for (idx, rule) in node.variants.iter().enumerate() {
        validate_variant_rule(rule, &node.id, idx)?;
        let v_when = rule
            .when
            .as_deref()
            .map(Expr::parse)
            .transpose()
            .with_context(|| format!("node `{}`.variants[{idx}].when", node.id))?;
        variants.push(CompiledVariant {
            rule: rule.clone(),
            when_expr: v_when,
        });
    }

    let raw_children = if node.kind == KindV2::Stack && !node.layers.is_empty() {
        ensure!(
            node.children.is_empty(),
            "stack `{}` must use either `layers` or `children`, not both",
            node.id
        );
        ensure!(
            node.layers.len() <= MAX_LAYERS_V2,
            "stack `{}` exceeds {MAX_LAYERS_V2} layers",
            node.id
        );
        &node.layers
    } else {
        ensure!(
            node.layers.is_empty(),
            "node `{}` only supports `layers` on kind `stack`",
            node.id
        );
        if node.kind == KindV2::Stack {
            ensure!(
                node.children.len() <= MAX_LAYERS_V2,
                "stack `{}` exceeds {MAX_LAYERS_V2} layers",
                node.id
            );
        }
        &node.children
    };

    if !node.kind.is_container() {
        ensure!(
            raw_children.is_empty(),
            "leaf node `{}` ({:?}) cannot have children",
            node.id,
            node.kind
        );
    }

    let mut children = Vec::with_capacity(raw_children.len());
    for child in raw_children {
        children.push(compile_node(
            child,
            depth + 1,
            state_decls,
            seen_ids,
            node_count,
            walk_steps,
        )?);
    }

    Ok(CompiledNodeV2 {
        node: node.clone(),
        when_expr,
        variants,
        children,
    })
}

fn validate_node_fields(node: &NodeV2, state_decls: &BTreeMap<String, StateDecl>) -> Result<()> {
    if let Some(inset) = node.inset {
        inset
            .check()
            .with_context(|| format!("node `{}`", node.id))?;
    }
    ensure!(
        node.columns.len() <= MAX_GRID_TRACKS && node.rows.len() <= MAX_GRID_TRACKS,
        "grid `{}` exceeds {MAX_GRID_TRACKS} tracks",
        node.id
    );
    for t in node.columns.iter().chain(node.rows.iter()) {
        t.check().with_context(|| format!("grid `{}`", node.id))?;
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
                "node `{}`.{name} must be within 0..=256 rem",
                node.id
            );
        }
    }
    if let Some(g) = node.grow {
        ensure!(
            g.is_finite() && (0.0..=16.0).contains(&g),
            "node `{}`.grow must be within 0..=16",
            node.id
        );
    }
    if let Some(q) = &node.query {
        q.check().with_context(|| format!("node `{}`", node.id))?;
    }
    if let Some(o) = node.orbit {
        o.check().with_context(|| format!("node `{}`", node.id))?;
    }
    if node.kind == KindV2::ExtensionSlot {
        let spec = node.extension_slot.as_ref().with_context(|| {
            format!(
                "extension_slot node `{}` requires `extension_slot`",
                node.id
            )
        })?;
        spec.check()
            .with_context(|| format!("node `{}`", node.id))?;
    }
    if let Some(action) = &node.on_press {
        match action {
            StateAction::SetState { key, value } => {
                let decl = state_decls.get(key).with_context(|| {
                    format!(
                        "node `{}` references undeclared scene.state key `{key}`",
                        node.id
                    )
                })?;
                ensure!(
                    decl.accepts(value),
                    "node `{}` sets invalid value for scene.state key `{key}`",
                    node.id
                );
            }
            StateAction::ToggleState { key } => {
                ensure!(
                    state_decls.contains_key(key),
                    "node `{}` toggles undeclared scene.state key `{key}`",
                    node.id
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
    if let Some(a) = rule.aspect_min {
        ensure!(
            a.is_finite() && (0.25..=6.0).contains(&a),
            "node `{node_id}`.variants[{idx}]: aspect_min must be within 0.25..=6.0"
        );
    }
    if let Some(op) = rule.opacity {
        ensure!(
            op.is_finite() && (0.0..=1.0).contains(&op),
            "node `{node_id}`.variants[{idx}]: opacity must be within 0.0..=1.0"
        );
    }
    if let Some(sc) = rule.scale {
        ensure!(
            sc.is_finite() && (0.5..=2.0).contains(&sc),
            "node `{node_id}`.variants[{idx}]: scale must be within 0.5..=2.0"
        );
    }
    Ok(())
}

fn validate_focus_neighbors(node: &CompiledNodeV2, seen_ids: &BTreeSet<String>) -> Result<()> {
    if let Some(neighbors) = &node.node.focus_neighbors {
        for (dir, target) in [
            ("up", &neighbors.up),
            ("down", &neighbors.down),
            ("left", &neighbors.left),
            ("right", &neighbors.right),
        ] {
            if let Some(target_id) = target {
                ensure!(
                    seen_ids.contains(target_id),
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
