//! Offline E2E test for compiling `pack.ts` projects via `irori-ext-host`
//! (`pack.compile`), verifying deterministic canonical output, v2 scene
//! validation, and sandbox isolation.

use irori_pack_scenes::compiler::compile_project_dir;
use irori_pack_scenes::surfaces::Template;
use irori_pack_scenes::v2::CompositionV2;

#[test]
fn compiles_ts_project_deterministically_and_blocks_escape_or_io() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("palette.ts"),
        r##"
export interface Seed {
  background: string;
  surface: string;
  foreground: string;
  accent: string;
}
export const SEED: Seed = {
  background: "#0B0E14",
  surface: "#151B26",
  foreground: "#F2F6FC",
  accent: "#4FD1C5",
};
"##,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("pack.ts"),
        r#"
import { definePack, zStack, hudOverlay, virtualOrbit, extensionSlot } from "./irori-pack.d.ts";
import { SEED } from "./palette.ts";

export default definePack({
  manifest_version: 2,
  id: "studio.console-deck",
  version: "1.0.0",
  name: "Console Deck",
  targets: ["desktop", "bigpicture"],
  seed: SEED,
  scenes: {
    "desktop.library": zStack({
      layers: [
        { id: "hero-bg", kind: "artwork", source: "selected.hero_or_video", blur_rem: 0.25, vignette: "bottom_heavy", pointer_events: "passthrough" },
        hudOverlay({
          anchor: "top_left",
          padding_rem: 2.5,
          max_width_rem: 38,
          children: [
            { id: "logo", kind: "logo", fallback: "title", max_height_rem: 5.5 },
            extensionSlot({ id: "hltb", provider: "community.hltb", slot: "summary_pills" }),
          ],
        }),
        virtualOrbit({
          id: "main-wheel",
          anchor: "bottom",
          height_rem: 15,
          query: { source: "filtered_library", sort: "recent_then_title" },
          follow_selection: true,
        }),
      ],
      drawer: { id: "all-games-drawer", kind: "virtual_grid", trigger_label_key: "library.all_games" },
    }),
  },
});
"#,
    )
    .unwrap();

    let first = compile_project_dir(dir.path(), None).unwrap();
    let second = compile_project_dir(dir.path(), None).unwrap();
    let bytes_a = serde_json::to_vec(&first).unwrap();
    let bytes_b = serde_json::to_vec(&second).unwrap();
    assert_eq!(
        bytes_a, bytes_b,
        "manifest compilation must be byte-for-byte deterministic"
    );

    // Validate the emitted v2 scene against the v2 IR compiler.
    let comp: CompositionV2 =
        serde_json::from_value(first["scenes"]["desktop.library"]["composition"].clone()).unwrap();
    let prepared = comp.compile(Template::Library).unwrap();
    assert_eq!(prepared.node_count, 6);
    assert!(prepared.drawer.is_some());

    // Attempting to call host APIs, fetch, or fs inside pack.ts must fail cleanly.
    let bad_io = tempfile::tempdir().unwrap();
    std::fs::write(
        bad_io.path().join("pack.ts"),
        "export default { leaked: typeof fetch !== 'undefined' ? fetch('https://example.com') : host.fs.read('/etc/passwd') };",
    )
    .unwrap();
    assert!(compile_project_dir(bad_io.path(), None).is_err());
}

#[test]
fn pack_scenes_v2_and_scene_public_contracts_round_trip() {
    use irori_pack_scenes::cards::Values;
    use irori_pack_scenes::jsonc::load_jsonc_project;
    use irori_pack_scenes::scenes::cards::{CardRow, orbit};
    use irori_pack_scenes::scenes::geometry::{Placed, intrinsic};
    use irori_pack_scenes::scenes::group::{AlignmentIssue, is_layer};
    use irori_pack_scenes::scenes::motion::{Curve, layout::LayoutMotion};
    use irori_pack_scenes::scenes::{Spacing, SpacingSpec, WidthControl};
    use irori_pack_scenes::surfaces::Protection;
    use irori_pack_scenes::v2::expr::{CmpOp, Literal};
    use irori_pack_scenes::v2::{
        Anchor, BoundValue, CollectionQuery, CompiledNodeV2, CompiledVariant, DrawerSpec,
        EvalContext, Expr, ExtensionSlotSpec, FieldRef, FocusNeighbors, GameBinding, GradientMask,
        GridTrack, InputMode, Inset, KindV2, LibraryBinding, NodeV2, OrbitConfig, OrbitCurve,
        PointerEvents, SceneState, SessionBinding, StateAction, StateDecl, StateValue,
        VariantFacts, VariantRule,
    };

    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("m.jsonc"), "{ /* c */ \"ok\": true, }").unwrap();
    assert_eq!(
        load_jsonc_project(tmp.path(), std::path::Path::new("m.jsonc")).unwrap()["ok"],
        true
    );

    let mut decls = std::collections::BTreeMap::new();
    decls.insert("open".into(), StateDecl::Bool { default: false });
    let mut state = SceneState::from_decls(&decls);
    assert!(state.apply(
        &decls,
        &StateAction::SetState {
            key: "open".into(),
            value: StateValue::Bool(true),
        }
    ));
    let game = GameBinding {
        title: "Hades",
        is_installed: true,
        ..Default::default()
    };
    let ctx = EvalContext {
        game: Some(&game),
        library: LibraryBinding::default(),
        session: SessionBinding::default(),
        options: None,
        state: Some(&state),
        ext_data: None,
    };
    let expr = Expr::Cmp(
        CmpOp::Eq,
        Box::new(Expr::Field(FieldRef::GameTitle)),
        Box::new(Expr::Lit(Literal::Str("Hades".into()))),
    );
    assert_eq!(expr.eval(&ctx), BoundValue::Bool(true));

    let node = NodeV2 {
        id: "root".into(),
        kind: KindV2::Grid,
        children: vec![],
        layers: vec![],
        columns: vec![GridTrack::Fr { value: 1.0 }],
        rows: vec![GridTrack::Auto],
        z_index: Some(0),
        anchor: Some(Anchor::Fill),
        inset: Some(Inset::default()),
        backdrop_blur_rem: None,
        blur_rem: None,
        vignette: Some(GradientMask::None),
        pointer_events: Some(PointerEvents::Auto),
        gap_rem: None,
        padding_rem: None,
        width_rem: None,
        height_rem: None,
        max_width_rem: None,
        max_height_rem: None,
        grow: None,
        source: None,
        fallback: None,
        primary_only: None,
        query: Some(CollectionQuery::default()),
        orbit: Some(OrbitConfig {
            curve: OrbitCurve::Arc,
            ..OrbitConfig::default()
        }),
        extension_slot: Some(ExtensionSlotSpec {
            provider: "community.hltb".into(),
            slot: "summary_pills".into(),
            fallback_text: None,
        }),
        on_press: None,
        label: None,
        when: None,
        variants: vec![VariantRule {
            input_mode: Some(InputMode::Gamepad),
            ..Default::default()
        }],
        focus_neighbors: Some(FocusNeighbors::default()),
    };
    let comp = CompositionV2 {
        version: 2,
        root: node,
        state: decls,
        drawer: Some(DrawerSpec {
            id: "drawer".into(),
            kind: "virtual_grid".into(),
            trigger_label_key: None,
        }),
    };
    let compiled = comp.compile(Template::Library).unwrap();
    let root_ref: &CompiledNodeV2 = &compiled.root;
    let first_var: &CompiledVariant = &root_ref.variants[0];
    assert!(first_var.matches(
        VariantFacts {
            input_mode: Some(InputMode::Gamepad),
            ..Default::default()
        },
        &ctx
    ));

    // Exercise re-exported v1 scene/card/surface contracts used by Layer 5 runtime.
    let _vals = Values::default();
    let _prot = Protection::Recovery;
    let _curve = Curve::EaseOut;
    let _ = is_layer as fn(&irori_pack_scenes::scenes::Node, &str) -> bool;
    let _ = std::mem::size_of::<(
        CardRow,
        Placed,
        AlignmentIssue,
        LayoutMotion,
        Spacing,
        SpacingSpec,
        WidthControl,
    )>();
    let _ = orbit(0.0, 0.0, 1.0, 1.0, 3);
    let _ = intrinsic(irori_pack_scenes::scenes::Kind::Banner, 10.0);
}
