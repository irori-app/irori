//! Frozen `manifest_version = 1` golden contract fixtures for extensions,
//! `irori-ext-host` JSON-RPC payloads, and declarative `UiSlotNode` trees.
//!
//! Keeping these fixtures locked prevents accidental wire-format breakage for
//! published v1 community extensions and packs over 5+ years.

use irori_extensions::{
    ArtworkSearchRequest, CollectionFilterInput, ExtensionManifest, FeedItemRecord,
    GamePageSlotPayload, LaunchBeforeRequest, MetadataResolveRequest, UiActionOutcome,
    UiActionPayload, UiSlotKind, UiSlotNode, validate_action_outcome, validate_slot_tree,
};

const GOLDEN_MANIFEST_V1_MINIMAL: &str = r#"{
  "manifest_version": 1,
  "id": "community.minimal",
  "name": "Minimal Extension",
  "version": "1.0.0",
  "api_version": "1",
  "entry": "dist/index.js"
}"#;

const GOLDEN_MANIFEST_V1_FULL: &str = r#"{
  "manifest_version": 1,
  "id": "community.hltb-shelf",
  "name": "Completionist Shelf",
  "version": "1.2.0",
  "api_version": "1",
  "entry": "dist/index.js",
  "permissions": {
    "hosts": ["https://api.example.org"],
    "library_read": true,
    "metadata_write": false,
    "pre_launch_hook": true,
    "store_adapter": false,
    "ui_slots": ["game_card_badge", "game_page_section", "sidebar_page", "bigpicture_shelf"],
    "kv": true,
    "secrets": false,
    "fs_read_roots": [],
    "launch_uri_schemes": [],
    "multi_account": false
  },
  "future_v1_optional_field": "ignored"
}"#;

const GOLDEN_UI_BADGE_V1: &str = r#"{
  "type": "badge",
  "label": "12h Main",
  "tone": "accent"
}"#;

const GOLDEN_UI_GAME_PAGE_V1: &str = r#"{
  "type": "card",
  "title": "Completionist Estimate",
  "children": [
    { "type": "heading", "text": "HowLongToBeat" },
    {
      "type": "row",
      "children": [
        { "type": "metric", "label": "Main Story", "value": "12 h" },
        { "type": "metric", "label": "Completionist", "value": "38 h" }
      ]
    },
    { "type": "progress", "label": "Progress", "value": 0.5 },
    { "type": "text", "text": "Cached locally via host.kv.", "muted": true },
    { "type": "button", "label": "Copy Launch Flags", "action_id": "copy_flags" },
    { "type": "link", "label": "Details", "href": "https://example.org/game/1" }
  ]
}"#;

const GOLDEN_UI_BIGPICTURE_SHELF_V1: &str = r#"{
  "type": "shelf",
  "title": "Short Weekend Games",
  "entries": [
    { "runner": "legendary", "app_name": "sugar-123", "subtitle": "8 h" },
    { "runner": "gog", "app_name": "1207658924" }
  ]
}"#;

const GOLDEN_UI_ACTION_PAYLOAD_V1: &str = r#"{
  "slot": "game_page_section",
  "action_id": "copy_flags",
  "game": {
    "slot": "game_page_section",
    "runner": "steam",
    "app_name": "504230",
    "title": "Celeste",
    "steam_app_id": "504230",
    "os": "linux"
  }
}"#;

const GOLDEN_UI_ACTION_OUTCOME_V1: &str = r#"{
  "node": {
    "type": "card",
    "title": "Applied",
    "children": [
      { "type": "text", "text": "Copied launch options.", "muted": false }
    ]
  },
  "copy_text": "PROTON_ENABLE_NVAPI=1 %command%",
  "notice": "Copied launch options"
}"#;

#[test]
fn compat_v1_extension_manifest_golden_contracts() {
    let minimal: ExtensionManifest =
        serde_json::from_str(GOLDEN_MANIFEST_V1_MINIMAL).expect("parse minimal v1 manifest");
    assert_eq!(minimal.manifest_version, 1);
    assert_eq!(minimal.api_version, "1");
    // Default-deny permissions guarantee.
    assert!(minimal.permissions.hosts.is_empty());
    assert!(!minimal.permissions.library_read);
    assert!(!minimal.permissions.metadata_write);
    assert!(!minimal.permissions.pre_launch_hook);
    assert!(!minimal.permissions.store_adapter);
    assert!(!minimal.permissions.kv);
    assert!(!minimal.permissions.secrets);

    let full: ExtensionManifest =
        serde_json::from_str(GOLDEN_MANIFEST_V1_FULL).expect("parse full v1 manifest");
    assert_eq!(full.id, "community.hltb-shelf");
    assert_eq!(full.permissions.hosts, vec!["https://api.example.org"]);
    assert_eq!(full.permissions.ui_slots.len(), 4);
    assert!(full.permissions.kv);
    assert!(full.permissions.pre_launch_hook);

    // Round-trip preserves all manifest fields.
    let re_encoded = serde_json::to_string(&full).expect("encode manifest");
    let decoded: ExtensionManifest = serde_json::from_str(&re_encoded).expect("decode manifest");
    assert_eq!(full, decoded);
}

#[test]
fn compat_v1_ui_slot_nodes_and_action_payloads_golden_contracts() {
    let badge: UiSlotNode = serde_json::from_str(GOLDEN_UI_BADGE_V1).expect("parse v1 badge slot");
    validate_slot_tree(UiSlotKind::GameCardBadge, &badge).expect("badge valid");

    let section: UiSlotNode =
        serde_json::from_str(GOLDEN_UI_GAME_PAGE_V1).expect("parse v1 game_page_section");
    validate_slot_tree(UiSlotKind::GamePageSection, &section).expect("game_page_section valid");
    validate_slot_tree(UiSlotKind::SidebarPage, &section).expect("sidebar_page valid");

    let shelf: UiSlotNode =
        serde_json::from_str(GOLDEN_UI_BIGPICTURE_SHELF_V1).expect("parse v1 bigpicture_shelf");
    validate_slot_tree(UiSlotKind::BigpictureShelf, &shelf).expect("bigpicture_shelf valid");

    let action_req: UiActionPayload =
        serde_json::from_str(GOLDEN_UI_ACTION_PAYLOAD_V1).expect("parse v1 ui.action payload");
    assert_eq!(action_req.slot, UiSlotKind::GamePageSection);
    assert_eq!(action_req.action_id, "copy_flags");
    assert_eq!(action_req.game.app_name, "504230");

    let outcome: UiActionOutcome =
        serde_json::from_str(GOLDEN_UI_ACTION_OUTCOME_V1).expect("parse v1 ui.action outcome");
    validate_action_outcome(UiSlotKind::GamePageSection, &outcome).expect("outcome valid");

    let slot_payload = GamePageSlotPayload {
        slot: UiSlotKind::GamePageSection,
        runner: "steam".into(),
        app_name: "504230".into(),
        title: "Celeste".into(),
        steam_app_id: Some("504230".into()),
        os: "linux".into(),
    };
    let encoded_payload = serde_json::to_value(&slot_payload).expect("encode slot payload");
    assert_eq!(encoded_payload["slot"], "game_page_section");
    let decoded_payload: GamePageSlotPayload =
        serde_json::from_value(encoded_payload).expect("decode slot payload");
    assert_eq!(decoded_payload, slot_payload);
}

#[test]
fn compat_v1_hook_rpc_payloads_golden_contracts() {
    let meta: MetadataResolveRequest =
        serde_json::from_str(r#"{"runner":"gog","app_name":"1207658924","title":"Hollow Knight"}"#)
            .expect("parse v1 metadata.resolve request");
    assert_eq!(meta.app_name, "1207658924");

    let art: ArtworkSearchRequest = serde_json::from_str(
        r#"{"runner":"gog","app_name":"1207658924","title":"Hollow Knight","slot":"cover"}"#,
    )
    .expect("parse v1 artwork.search request");
    assert_eq!(art.title, "Hollow Knight");
    assert_eq!(art.slot.as_deref(), Some("cover"));

    let feed: FeedItemRecord = serde_json::from_str(
        r#"{"ext_id":"community.news","id":"item-1","title":"Patch 1.5","url":"https://example.org/news/1","summary":"Notes","published_at":"2026-12-01T00:00:00Z"}"#,
    )
    .expect("parse v1 feed.items record");
    assert_eq!(feed.title, "Patch 1.5");
    assert_eq!(feed.ext_id, "community.news");

    let coll: CollectionFilterInput = serde_json::from_str(
        r#"{"runner":"gog","app_name":"1207658924","title":"Hollow Knight","genres":["Metroidvania"],"tags":["Indie"],"playtime_mins":90,"is_installed":true}"#,
    )
    .expect("parse v1 collection.filter input");
    assert_eq!(coll.app_name, "1207658924");
    assert_eq!(coll.playtime_mins, 90);
    assert!(coll.is_installed);

    let launch: LaunchBeforeRequest = serde_json::from_str(
        r#"{"runner":"steam","app_name":"504230","title":"Celeste","sandboxed":true}"#,
    )
    .expect("parse v1 launch.before request");
    assert_eq!(launch.app_name, "504230");
    assert!(launch.sandboxed);
}
