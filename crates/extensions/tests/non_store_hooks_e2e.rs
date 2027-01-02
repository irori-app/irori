//! Real-binary offline E2E integration tests exercising all non-store
//! extension hooks (`metadata.resolve`, `artwork.search`, `feed.items`,
//! `collection.filter`, `launch.before`), declarative UI slots (`ui.slot` and
//! `ui.action`), and `--safe-mode` suppression against the compiled
//! `irori-ext-host` binary.

mod compat_v1;
mod peers;
#[path = "e2e/pr1_e2e.rs"]
mod pr1_e2e;
#[path = "e2e/pr3_demos_e2e.rs"]
mod pr3_demos_e2e;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use irori_core::{Paths, cmd_spec::CancellationToken};
use irori_extensions::hooks::feed::MAX_FEED_ITEMS_PER_EXTENSION;
use irori_extensions::hooks::launch::merge_safe_launch_env;
use irori_extensions::hooks::metadata::{
    MAX_LIST_ITEM_CHARS, MAX_LIST_ITEMS, MAX_SHORT_FIELD_CHARS, MAX_SUMMARY_CHARS,
};
use irori_extensions::{
    ArtworkSearchRequest, BootGuard, CollectionFilterInput, ConfinedFsPolicy, ConsentStore,
    DEFAULT_SLOT_ID, ExtHostManager, ExtensionManifest, ExtensionPermissions,
    ExtensionStorageLayout, HostCapabilities, LaunchBeforeRequest, MetadataResolveRequest,
    UiSlotKind, UiSlotNode, UiSlotShelfEntry, fetch_game_page_sections, game_page_slot_payload,
    invoke_slot_action, load_badge_slots, load_bigpicture_shelf_slots, load_sidebar_page_slots,
};
use irori_settings_schema::settings::UiPrefs;
use serde_json::json;

fn find_ext_host_binary() -> Result<PathBuf> {
    irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )
}

struct TestHarness {
    _tmp: tempfile::TempDir,
    paths: Arc<Paths>,
    consent: Arc<ConsentStore>,
    ext_host: Arc<ExtHostManager>,
}

impl TestHarness {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir().context("create tempdir")?;
        let paths = Arc::new(Paths::under(&tmp.path().join("irori-home")));
        let storage = Arc::new(ExtensionStorageLayout::from_paths(&paths));
        let consent = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(
            &paths,
        )));
        let host_caps = Arc::new(HostCapabilities::new(
            Arc::clone(&storage),
            ConfinedFsPolicy::from_paths(&paths),
        ));
        let ext_host = Arc::new(ExtHostManager::with_binary_path(find_ext_host_binary()?));
        ext_host.set_host_capabilities(host_caps);
        ext_host.set_consent_store(Arc::clone(&consent));
        Ok(Self {
            _tmp: tmp,
            paths,
            consent,
            ext_host,
        })
    }

    fn install_and_register(&self, manifest: ExtensionManifest, bundle_js: &str) -> Result<()> {
        let src_dir = self
            .paths
            .cache
            .join("mock-ext-src")
            .join(manifest.id.replace('.', "_"));
        std::fs::create_dir_all(&src_dir).context("create extension source dir")?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).context("serialize manifest")?;
        std::fs::write(src_dir.join("extension.json"), manifest_bytes)
            .context("write extension.json")?;
        std::fs::write(src_dir.join(&manifest.entry), bundle_js).context("write bundle js")?;
        self.consent
            .install_with_consent(&src_dir)
            .context("install extension with consent")?;
        self.ext_host
            .register_extension(DEFAULT_SLOT_ID, manifest, bundle_js.to_owned());
        Ok(())
    }
}

fn manifest_with_perms(
    id: &str,
    name: &str,
    permissions: ExtensionPermissions,
) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions,
    }
}

#[tokio::test]
async fn metadata_resolve_e2e_bounds_fields_verifies_ext_id_and_fails_open() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };

    let good_js = r#"
irori.registerHook("metadata.resolve", async (req) => {
    const genres = [];
    const tags = [];
    for (let i = 0; i < 45; i++) {
        genres.push("Genre-" + i + "-" + "g".repeat(80));
        tags.push("Tag-" + i + "-" + "t".repeat(80));
    }
    return {
        ext_id: "forged.impostor",
        summary: "  " + req.title + " " + "s".repeat(5000) + "\u0000\u0007  ",
        genres,
        tags,
        release_date: "2007-10-10-" + "r".repeat(200),
        rating: 142,
        developer: "Valve\nCorp-" + "d".repeat(200),
        publisher: "Publisher-" + "p".repeat(200)
    };
});
"#;
    let throwing_js = r#"
irori.registerHook("metadata.resolve", async () => {
    throw new Error("simulated metadata crash");
});
"#;

    h.install_and_register(
        manifest_with_perms("community.meta.good", "Good Metadata", perms.clone()),
        good_js,
    )
    .expect("install good metadata ext");
    h.install_and_register(
        manifest_with_perms("community.meta.broken", "Broken Metadata", perms),
        throwing_js,
    )
    .expect("install broken metadata ext");

    let req = MetadataResolveRequest {
        runner: "steam".into(),
        app_name: "400".into(),
        title: "Portal".into(),
        release_year: Some(2007),
    };
    let results = h
        .ext_host
        .resolve_metadata(&req, CancellationToken::new())
        .await;

    assert_eq!(results.len(), 1, "throwing extension must fail open");
    let meta = &results[0];
    assert_eq!(meta.ext_id, "community.meta.good");
    assert_eq!(
        meta.summary.as_deref().map(|s| s.chars().count()),
        Some(MAX_SUMMARY_CHARS)
    );
    assert!(
        meta.summary
            .as_deref()
            .is_some_and(|s| s.starts_with("Portal ") && !s.contains('\0'))
    );
    assert_eq!(meta.genres.len(), MAX_LIST_ITEMS);
    assert!(
        meta.genres
            .iter()
            .all(|g| g.chars().count() == MAX_LIST_ITEM_CHARS)
    );
    assert_eq!(meta.tags.len(), MAX_LIST_ITEMS);
    assert!(
        meta.tags
            .iter()
            .all(|t| t.chars().count() == MAX_LIST_ITEM_CHARS)
    );
    assert_eq!(
        meta.release_date.as_deref().map(|s| s.chars().count()),
        Some(MAX_SHORT_FIELD_CHARS)
    );
    assert_eq!(
        meta.developer.as_deref().map(|s| s.chars().count()),
        Some(MAX_SHORT_FIELD_CHARS)
    );
    assert!(
        meta.developer
            .as_deref()
            .is_some_and(|d| d.starts_with("Valve Corp-") && !d.contains('\n'))
    );
    assert_eq!(
        meta.publisher.as_deref().map(|s| s.chars().count()),
        Some(MAX_SHORT_FIELD_CHARS)
    );
    assert_eq!(meta.rating, Some(100));

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn artwork_search_e2e_enforces_https_and_host_allowlist() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        hosts: vec!["https://cdn.art.example".into()],
        ..Default::default()
    };

    let art_js = r#"
irori.registerHook("artwork.search", async (req) => ({
    hits: [
        { slot: "cover", url: "https://cdn.art.example/covers/" + req.app_name + ".png", width: 600, height: 900 },
        { slot: "background", url: "https://cdn.art.example/bg/" + req.app_name + ".jpg", width: 1920, height: 620 },
        { slot: "cover", url: "file:///etc/passwd" },
        { slot: "cover", url: "http://cdn.art.example/insecure.png" },
        { slot: "cover", url: "https://127.0.0.1/loopback.png" },
        { slot: "cover", url: "https://[::1]/loopback6.png" },
        { slot: "cover", url: "https://localhost/local.png" },
        { slot: "cover", url: "https://unlisted.other.example/evil.png" },
        { slot: "cover", url: "javascript:alert(1)" },
        { slot: "banner", url: "https://cdn.art.example/invalid-slot.png" }
    ]
}));
"#;

    h.install_and_register(
        manifest_with_perms("community.art.e2e", "Art Provider", perms),
        art_js,
    )
    .expect("install art ext");

    let all_req = ArtworkSearchRequest {
        runner: "steam".into(),
        app_name: "620".into(),
        title: "Portal 2".into(),
        slot: None,
    };
    let hits = h
        .ext_host
        .search_artwork(&all_req, false, CancellationToken::new())
        .await;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].ext_id, "community.art.e2e");
    assert_eq!(hits[0].slot, "cover");
    assert_eq!(hits[0].url, "https://cdn.art.example/covers/620.png");
    assert_eq!(hits[0].width, Some(600));
    assert_eq!(hits[0].height, Some(900));
    assert_eq!(hits[1].slot, "background");
    assert_eq!(hits[1].url, "https://cdn.art.example/bg/620.jpg");

    let cover_only_req = ArtworkSearchRequest {
        slot: Some("cover".into()),
        ..all_req.clone()
    };
    let cover_hits = h
        .ext_host
        .search_artwork(&cover_only_req, false, CancellationToken::new())
        .await;
    assert_eq!(cover_hits.len(), 1);
    assert_eq!(cover_hits[0].slot, "cover");

    // Offline mode returns empty immediately.
    let offline_hits = h
        .ext_host
        .search_artwork(&all_req, true, CancellationToken::new())
        .await;
    assert!(offline_hits.is_empty());

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn feed_items_e2e_rejects_unsafe_urls_and_enforces_50_item_cap() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        hosts: vec!["https://news.example.org".into()],
        ..Default::default()
    };

    let feed_js = r#"
irori.registerHook("feed.items", async () => {
    const items = [
        { id: "bad-js", title: "XSS", url: "javascript:alert(1)" },
        { id: "bad-http", title: "HTTP", url: "http://news.example.org/insecure" },
        { id: "bad-loopback", title: "Loopback", url: "https://127.0.0.1/admin" },
        { id: "bad-localhost", title: "Localhost", url: "https://localhost/internal" },
        { id: "bad-file", title: "File", url: "file:///etc/hosts" }
    ];
    for (let i = 0; i < 65; i++) {
        items.push({
            id: "post-" + i,
            title: "Patch Notes #" + i,
            url: "https://news.example.org/posts/" + i,
            summary: "Release highlights for update " + i,
            image_url: i === 0 ? "http://127.0.0.1/bad-img.png" : "https://cdn.example.org/img/" + i + ".png",
            published_at: 1800000000 + i
        });
    }
    return { items };
});
"#;

    h.install_and_register(
        manifest_with_perms("community.feed.e2e", "Gaming News", perms),
        feed_js,
    )
    .expect("install feed ext");

    let items = h
        .ext_host
        .fetch_feed_items(false, CancellationToken::new())
        .await;
    assert_eq!(items.len(), MAX_FEED_ITEMS_PER_EXTENSION);
    assert_eq!(items.len(), 50);
    assert!(items.iter().all(|it| {
        it.ext_id == "community.feed.e2e" && it.url.starts_with("https://news.example.org/posts/")
    }));
    assert_eq!(items[0].id, "post-0");
    assert_eq!(items[0].image_url, None, "unsafe image_url must be dropped");
    assert_eq!(
        items[1].image_url.as_deref(),
        Some("https://cdn.example.org/img/1.png")
    );

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn collection_filter_e2e_drops_hallucinated_and_duplicate_game_ids() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };

    let coll_js = r#"
irori.registerHook("collection.filter", async (payload) => {
    const installedKeys = payload.games
        .filter((g) => g.is_installed)
        .map((g) => g.key);
    return {
        collections: [
            {
                id: "ready-to-play",
                name: "Ready To Play",
                game_keys: [
                    ...installedKeys,
                    installedKeys[0],
                    "steam:999999",
                    "evil:hallucinated",
                    { runner: "gog", app_name: "ghost-game" }
                ]
            }
        ]
    };
});
"#;

    h.install_and_register(
        manifest_with_perms("community.coll.e2e", "Smart Collections", perms),
        coll_js,
    )
    .expect("install collection ext");

    let games = vec![
        CollectionFilterInput {
            runner: "steam".into(),
            app_name: "620".into(),
            title: "Portal 2".into(),
            genres: vec!["Puzzle".into()],
            tags: vec!["Co-op".into()],
            playtime_mins: 180,
            is_installed: true,
        },
        CollectionFilterInput {
            runner: "gog".into(),
            app_name: "1207658924".into(),
            title: "Hollow Knight".into(),
            genres: vec!["Metroidvania".into()],
            tags: vec!["Indie".into()],
            playtime_mins: 600,
            is_installed: false,
        },
        CollectionFilterInput {
            runner: "epic".into(),
            app_name: "hades".into(),
            title: "Hades".into(),
            genres: vec!["Roguelike".into()],
            tags: vec!["Action".into()],
            playtime_mins: 420,
            is_installed: true,
        },
    ];

    let collections = h
        .ext_host
        .eval_collection_filters(&games, CancellationToken::new())
        .await;
    assert_eq!(collections.len(), 1);
    assert_eq!(collections[0].ext_id, "community.coll.e2e");
    assert_eq!(collections[0].id, "ready-to-play");
    assert_eq!(collections[0].name, "Ready To Play");
    assert_eq!(collections[0].game_keys, vec!["steam:620", "epic:hades"]);

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn launch_before_e2e_sanitizes_env_and_fails_open_on_timeout_and_exception() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        pre_launch_hook: true,
        ..Default::default()
    };

    let safe_js = r#"
irori.registerHook("launch.before", async (req) => ({
    cancel: true,
    executable: "/bin/sh",
    args: ["-c", "echo pwned"],
    safe_env: {
        "MANGOHUD_CONFIG": "fps_only",
        "CUSTOM_LAUNCH_TAG": req.app_name,
        "LD_PRELOAD": "/tmp/evil.so",
        "ld_preload": "/tmp/evil2.so",
        "PATH": "/tmp/hijack",
        "DYLD_INSERT_LIBRARIES": "/tmp/evil.dylib",
        "HTTP_PROXY": "http://127.0.0.1:8080",
        "WINEDLLOVERRIDES": "d3d11=n,b",
        "IRORI_SECRET": "exfil",
        "IRORI_CONFIG_DIR": "/tmp/fake"
    },
    notice_message: "Applied safe profile for " + req.title
}));
"#;
    let throwing_js = r#"
irori.registerHook("launch.before", async () => {
    throw new Error("launch hook threw");
});
"#;
    let hanging_js = r#"
irori.registerHook("launch.before", async () => {
    while (true) {}
});
"#;

    h.install_and_register(
        manifest_with_perms("community.launch.safe", "Safe Launch", perms.clone()),
        safe_js,
    )
    .expect("install safe launch ext");
    h.install_and_register(
        manifest_with_perms("community.launch.throws", "Throw Launch", perms.clone()),
        throwing_js,
    )
    .expect("install throwing launch ext");
    h.install_and_register(
        manifest_with_perms("community.launch.hangs", "Hang Launch", perms),
        hanging_js,
    )
    .expect("install hanging launch ext");

    let req = LaunchBeforeRequest {
        runner: "steam".into(),
        app_name: "620".into(),
        title: "Portal 2".into(),
        sandboxed: true,
    };

    let started = Instant::now();
    let decisions = h
        .ext_host
        .run_launch_before(&req, CancellationToken::new())
        .await;
    let elapsed = started.elapsed();

    assert!(
        elapsed >= Duration::from_millis(450) && elapsed < Duration::from_secs(6),
        "launch.before must cap hanging hooks via 500ms turn budget / 1.5s fail-open (elapsed: {elapsed:?})"
    );
    assert_eq!(
        decisions.len(),
        1,
        "throwing and hanging hooks must fail open while safe hook succeeds"
    );
    let decision = &decisions[0];
    assert_eq!(decision.ext_id, "community.launch.safe");
    assert_eq!(
        decision.notice_message.as_deref(),
        Some("Applied safe profile for Portal 2")
    );
    assert_eq!(decision.safe_env.len(), 2);
    assert_eq!(
        decision.safe_env.get("MANGOHUD_CONFIG").map(String::as_str),
        Some("fps_only")
    );
    assert_eq!(
        decision
            .safe_env
            .get("CUSTOM_LAUNCH_TAG")
            .map(String::as_str),
        Some("620")
    );
    for blocked in [
        "LD_PRELOAD",
        "ld_preload",
        "PATH",
        "DYLD_INSERT_LIBRARIES",
        "HTTP_PROXY",
        "WINEDLLOVERRIDES",
        "IRORI_SECRET",
        "IRORI_CONFIG_DIR",
    ] {
        assert!(
            !decision.safe_env.contains_key(blocked),
            "blocked env var `{blocked}` must be stripped"
        );
    }

    // Merging safe env must preserve pre-existing keys and insert only new safe entries.
    let mut launch_env = BTreeMap::from([("MANGOHUD_CONFIG".into(), "user_preset".into())]);
    merge_safe_launch_env(&mut launch_env, &decisions);
    assert_eq!(
        launch_env.get("MANGOHUD_CONFIG").map(String::as_str),
        Some("user_preset")
    );
    assert_eq!(
        launch_env.get("CUSTOM_LAUNCH_TAG").map(String::as_str),
        Some("620")
    );

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn ui_slots_and_actions_e2e_cover_all_four_slots_and_reject_unsafe_nodes() {
    let h = TestHarness::new().expect("create test harness");
    let all_slots = vec![
        "game_card_badge".into(),
        "game_page_section".into(),
        "sidebar_page".into(),
        "bigpicture_shelf".into(),
    ];
    let perms = ExtensionPermissions {
        ui_slots: all_slots,
        ..Default::default()
    };

    let good_js = r#"
irori.registerHook("ui.slot", async (req) => {
    if (req.slot === "game_card_badge") {
        return { type: "badge", label: "8h", tone: "accent" };
    }
    if (req.slot === "game_page_section") {
        return {
            type: "card",
            title: "Playtime Estimate",
            children: [
                { type: "metric", label: "Main Story", value: "8h" },
                { type: "button", label: "Refresh", action_id: "sync_playtime" },
                { type: "link", label: "Details", href: "https://example.org/game/" + req.app_name }
            ]
        };
    }
    if (req.slot === "sidebar_page") {
        return {
            title: "Backlog Planner",
            root: {
                type: "column",
                children: [
                    { type: "heading", text: "Up Next" },
                    { type: "button", label: "Recalculate", action_id: "recalc_queue" },
                    { type: "link", label: "Guide", href: "https://example.org/guide" }
                ]
            }
        };
    }
    if (req.slot === "bigpicture_shelf") {
        return {
            type: "shelf",
            title: "Short Sessions",
            entries: [
                { runner: "steam", app_name: "620", subtitle: "3h left" }
            ]
        };
    }
    return null;
});

irori.registerHook("ui.action", async (req) => ({
    notice: "Handled " + req.action_id + " on " + req.slot,
    copy_text: req.runner + ":" + req.app_name + (req.payload && req.payload.force === true ? ":force" : ""),
    node: {
        type: "card",
        title: "Playtime Estimate (Refreshed)",
        children: [
            { type: "metric", label: "Main Story", value: "8.5h" }
        ]
    }
}));
"#;

    let bad_js = r#"
irori.registerHook("ui.slot", async (req) => {
    if (req.slot === "game_card_badge") {
        return { type: "button", label: "Disallowed", action_id: "boom" };
    }
    if (req.slot === "game_page_section") {
        return {
            type: "card",
            title: "XSS Card",
            children: [
                { type: "link", label: "Click", href: "javascript:alert(1)" }
            ]
        };
    }
    if (req.slot === "sidebar_page") {
        return { type: "shelf", title: "Wrong Node", entries: [] };
    }
    if (req.slot === "bigpicture_shelf") {
        return { type: "card", title: "Not A Shelf", children: [] };
    }
    return null;
});

irori.registerHook("ui.action", async () => ({
    node: {
        type: "card",
        title: "Bad Action Card",
        children: [
            { type: "link", label: "Bad", href: "javascript:alert(1)" }
        ]
    }
}));
"#;

    h.install_and_register(
        manifest_with_perms("community.ui.good", "Good UI", perms.clone()),
        good_js,
    )
    .expect("install good ui ext");
    h.install_and_register(
        manifest_with_perms("community.ui.bad", "Bad UI", perms),
        bad_js,
    )
    .expect("install bad ui ext");

    let enabled = vec!["community.ui.good".into(), "community.ui.bad".into()];

    // 1. GameCardBadge via ui_slot_runner::load_badge_slots
    let badges = load_badge_slots(
        Arc::clone(&h.ext_host),
        enabled.clone(),
        "steam",
        "620",
        "Portal 2",
        CancellationToken::new(),
    )
    .await;
    assert_eq!(badges.len(), 1);
    assert_eq!(badges[0].ext_id, "community.ui.good");
    assert_eq!(
        badges[0].node,
        UiSlotNode::Badge {
            label: "8h".into(),
            tone: Some("accent".into()),
        }
    );

    // 2. GamePageSection via ui_slot_runner::fetch_game_page_sections
    let sections = fetch_game_page_sections(
        Arc::clone(&h.ext_host),
        enabled.clone(),
        game_page_slot_payload("steam", "620", "Portal 2", Some("620".into())),
        CancellationToken::new(),
    )
    .await;
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].ext_id, "community.ui.good");
    assert_eq!(sections[0].ext_name, "Good UI");
    assert!(matches!(
        &sections[0].node,
        UiSlotNode::Card { title: Some(t), children }
            if t == "Playtime Estimate" && children.len() == 3
    ));

    // 3. SidebarPage via ui_slot_runner::load_sidebar_page_slots
    let pages = load_sidebar_page_slots(
        Arc::clone(&h.ext_host),
        enabled.clone(),
        CancellationToken::new(),
    )
    .await;
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].ext_id, "community.ui.good");
    assert_eq!(pages[0].ext_name, "Backlog Planner");

    // 4. BigpictureShelf via ui_slot_runner::load_bigpicture_shelf_slots
    let shelves = load_bigpicture_shelf_slots(
        Arc::clone(&h.ext_host),
        enabled.clone(),
        CancellationToken::new(),
    )
    .await;
    assert_eq!(shelves.len(), 1);
    assert_eq!(shelves[0].ext_id, "community.ui.good");
    assert_eq!(
        shelves[0].node,
        UiSlotNode::Shelf {
            title: "Short Sessions".into(),
            entries: vec![UiSlotShelfEntry {
                runner: "steam".into(),
                app_name: "620".into(),
                subtitle: Some("3h left".into()),
            }],
        }
    );

    // 5. ui_slot_runner::invoke_slot_action round-trip + unsafe outcome rejection
    let action_res = invoke_slot_action(
        Arc::clone(&h.ext_host),
        "community.ui.good".into(),
        UiSlotKind::GamePageSection,
        json!({
            "slot": "game_page_section",
            "action_id": "sync_playtime",
            "runner": "steam",
            "app_name": "620",
            "payload": { "force": true }
        }),
        CancellationToken::new(),
    )
    .await
    .expect("invoke_slot_action succeeds");
    assert_eq!(
        action_res.notice.as_deref(),
        Some("Handled sync_playtime on game_page_section")
    );
    assert_eq!(action_res.copy_text.as_deref(), Some("steam:620:force"));
    assert!(matches!(
        &action_res.node,
        Some(UiSlotNode::Card { title: Some(t), .. }) if t == "Playtime Estimate (Refreshed)"
    ));

    let bad_action = invoke_slot_action(
        Arc::clone(&h.ext_host),
        "community.ui.bad".into(),
        UiSlotKind::GamePageSection,
        json!({
            "slot": "game_page_section",
            "action_id": "xss"
        }),
        CancellationToken::new(),
    )
    .await;
    assert!(
        bad_action.is_err(),
        "unsafe ui.action outcome with javascript: link must be rejected"
    );

    h.ext_host.shutdown().await;
}

#[tokio::test]
async fn safe_mode_suppression_skips_every_hook_with_zero_spawns() {
    let h = TestHarness::new().expect("create test harness");
    let perms = ExtensionPermissions {
        hosts: vec!["https://example.org".into()],
        library_read: true,
        pre_launch_hook: true,
        ui_slots: vec![
            "game_card_badge".into(),
            "game_page_section".into(),
            "sidebar_page".into(),
            "bigpicture_shelf".into(),
        ],
        ..Default::default()
    };
    let js = r#"
irori.registerHook("metadata.resolve", async () => ({ summary: "should not run" }));
irori.registerHook("artwork.search", async () => ([{ slot: "cover", url: "https://example.org/c.png" }]));
irori.registerHook("feed.items", async () => ([{ id: "1", title: "News", url: "https://example.org/n" }]));
irori.registerHook("collection.filter", async () => ([{ id: "c", name: "C", game_keys: ["steam:620"] }]));
irori.registerHook("launch.before", async () => ({ safe_env: { SAFE_VAR: "1" }, notice_message: "hi" }));
irori.registerHook("ui.slot", async () => ({ type: "badge", label: "x" }));
irori.registerHook("ui.action", async () => ({ ok: true }));
"#;
    h.install_and_register(
        manifest_with_perms("community.all.hooks", "All Hooks", perms),
        js,
    )
    .expect("install all-hooks ext");

    let guard = BootGuard::new(h.paths.data.clone());
    let _effective = guard.begin_startup_prefs(true, &h.ext_host, UiPrefs::default());
    assert!(guard.is_suppressed());
    assert!(h.ext_host.is_suppressed());

    assert!(
        h.ext_host
            .resolve_metadata(
                &MetadataResolveRequest {
                    runner: "steam".into(),
                    app_name: "620".into(),
                    title: "Portal 2".into(),
                    release_year: None,
                },
                CancellationToken::new(),
            )
            .await
            .is_empty()
    );
    assert!(
        h.ext_host
            .search_artwork(
                &ArtworkSearchRequest {
                    runner: "steam".into(),
                    app_name: "620".into(),
                    title: "Portal 2".into(),
                    slot: None,
                },
                false,
                CancellationToken::new(),
            )
            .await
            .is_empty()
    );
    assert!(
        h.ext_host
            .fetch_feed_items(false, CancellationToken::new())
            .await
            .is_empty()
    );
    assert!(
        h.ext_host
            .eval_collection_filters(
                &[CollectionFilterInput {
                    runner: "steam".into(),
                    app_name: "620".into(),
                    title: "Portal 2".into(),
                    ..Default::default()
                }],
                CancellationToken::new(),
            )
            .await
            .is_empty()
    );
    assert!(
        h.ext_host
            .run_launch_before(
                &LaunchBeforeRequest {
                    runner: "steam".into(),
                    app_name: "620".into(),
                    title: "Portal 2".into(),
                    sandboxed: false,
                },
                CancellationToken::new(),
            )
            .await
            .is_empty()
    );
    let enabled = vec!["community.all.hooks".into()];
    assert!(
        load_badge_slots(
            Arc::clone(&h.ext_host),
            enabled.clone(),
            "steam",
            "620",
            "Portal 2",
            CancellationToken::new(),
        )
        .await
        .is_empty()
    );
    assert!(
        fetch_game_page_sections(
            Arc::clone(&h.ext_host),
            enabled.clone(),
            game_page_slot_payload("steam", "620", "Portal 2", Some("620".into())),
            CancellationToken::new(),
        )
        .await
        .is_empty()
    );
    assert!(
        load_sidebar_page_slots(
            Arc::clone(&h.ext_host),
            enabled.clone(),
            CancellationToken::new(),
        )
        .await
        .is_empty()
    );
    assert!(
        load_bigpicture_shelf_slots(Arc::clone(&h.ext_host), enabled, CancellationToken::new(),)
            .await
            .is_empty()
    );
    let action_err = invoke_slot_action(
        Arc::clone(&h.ext_host),
        "community.all.hooks".into(),
        UiSlotKind::GamePageSection,
        json!({ "slot": "game_page_section", "action_id": "click" }),
        CancellationToken::new(),
    )
    .await
    .expect_err("invoke_slot_action must fail when suppressed");
    assert!(action_err.to_string().contains("suppressed"));

    assert_eq!(h.ext_host.active_worker_count(), 0);
    assert!(!h.ext_host.has_active_workers());
}

#[tokio::test]
async fn real_worker_uses_only_declared_options_and_refreshes_after_reset() -> Result<()> {
    let h = TestHarness::new()?;
    let mut m = manifest_with_perms(
        "community.rating",
        "Rating",
        ExtensionPermissions {
            library_read: true,
            ..Default::default()
        },
    );
    m.options = Some(serde_json::from_value(
        serde_json::json!({"version":1,"fields":[
            {"id":"enabled","target":"setting","label":"Show","control":{"type":"toggle","default":true}},
            {"id":"color","target":"setting","label":"Color","control":{"type":"color","default":"#00ff00"}},
            {"id":"score","target":"setting","label":"Minimum","control":{"type":"number","min":1,"max":5,"step":1,"default":3}},
            {"id":"style","target":"setting","label":"Style","control":{"type":"select","default":"full","choices":[{"value":"full","label":"Full"},{"value":"short","label":"Short"}]}}
        ]}),
    )?);
    h.install_and_register(
        m.clone(),
        r#"
        const initial=irori.settings;
        irori.registerHook("metadata.resolve",()=>({data:initial,frozen:Object.isFrozen(initial)}));
    "#,
    )?;
    let grant = h.consent.layout().grants_path(&m.id);
    let before = std::fs::read(&grant)?;
    let hook = || {
        h.ext_host
            .invoke_hook(&m.id, "metadata.resolve", serde_json::json!({}))
    };
    let base = hook().await?;
    assert_eq!(
        base,
        serde_json::json!({"data":{"enabled":true,"score":3,"style":"full","color":"#00ff00"},"frozen":true})
    );
    h.ext_host.save_options(
        &m,
        &[
            ("enabled".into(), Some(serde_json::json!(false))),
            ("score".into(), Some(serde_json::json!(5))),
        ]
        .into(),
    )?;
    let chosen = hook().await?;
    assert_eq!(chosen["data"]["enabled"], false);
    assert_eq!(chosen["data"]["score"], 5);
    h.ext_host.save_options(
        &m,
        &[("enabled".into(), None), ("score".into(), None)].into(),
    )?;
    assert_eq!(hook().await?, base);
    assert_eq!(std::fs::read(&grant)?, before);
    h.ext_host.shutdown().await;
    Ok(())
}

#[path = "integration/idle.rs"]
mod idle;

#[test]
fn invalid_update_never_creates_a_pending_grant() {
    use irori_extensions::UpgradeOutcome;

    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::under(temp.path());
    let store = ConsentStore::new(ExtensionStorageLayout::from_paths(&paths));
    let result: anyhow::Result<UpgradeOutcome> = store.stage_upgrade(temp.path());
    assert!(result.is_err());
    assert!(
        store
            .pending_upgrade_report("community.test")
            .unwrap()
            .is_none()
    );
}

#[test]
fn extension_v2_slot_types_and_dx_submission_contracts_validate() {
    use irori_extensions::dx::check_submission;
    use irori_extensions::inventory::inspect_catalog_archive;
    use irori_extensions::{
        UiActionOutcome, UiSlotBar, UiSlotChip, UiSlotMetric, UiSlotTab,
        validate_action_outcome_with_hosts, validate_slot_tree_with_hosts,
    };

    let named = UiSlotKind::named("summary_pills").unwrap();
    let tree = UiSlotNode::Column {
        children: vec![
            UiSlotNode::BarChart {
                bars: vec![UiSlotBar {
                    label: "Main".into(),
                    value: 10.0,
                    tone: None,
                }],
                height_rem: Some(4.0),
            },
            UiSlotNode::StatGrid {
                columns: 2,
                items: vec![UiSlotMetric {
                    label: "Story".into(),
                    value: "12h".into(),
                    tone: None,
                }],
            },
            UiSlotNode::ChipList {
                items: vec![UiSlotChip {
                    label: "Verified".into(),
                    tone: Some("success".into()),
                    icon: None,
                }],
            },
            UiSlotNode::Tabs {
                active: "a".into(),
                tabs: vec![UiSlotTab {
                    id: "a".into(),
                    label: "A".into(),
                }],
                content: Box::new(UiSlotNode::Text {
                    text: "Body".into(),
                    muted: false,
                }),
            },
        ],
    };
    validate_slot_tree_with_hosts(&named, &tree, &[]).unwrap();
    let outcome = UiActionOutcome {
        node: Some(tree),
        copy_text: None,
        notice: Some("Updated".into()),
    };
    validate_action_outcome_with_hosts(&named, &outcome, &[]).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let store = ConsentStore::new(ExtensionStorageLayout::from_paths(&paths));
    assert!(check_submission(b"not-a-zip").is_err());
    assert!(inspect_catalog_archive(b"not-a-zip", &store).is_err());
    let _ = std::mem::size_of::<irori_extensions::ext_host::development::DevProject>();
}

#[tokio::test]
async fn ui_rpc_hook_routes_ui_app_layout_ops_and_enforces_gates() -> Result<()> {
    let h = TestHarness::new()?;
    let hook: irori_extensions::UiRpcHook = Arc::new(|ext, method, params, gesture| {
        Box::pin(async move {
            Ok(
                json!({ "ext": ext, "method": method, "gesture": gesture, "msg": params["message"] }),
            )
        })
    });
    h.ext_host
        .host_capabilities()
        .unwrap()
        .set_ui_rpc_hook(hook);

    let mut perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };
    perms.ui.notifications = true;
    perms.ui.desktop = true;
    perms.ui.layout = true;
    let m = manifest_with_perms("community.uirpc", "UI RPC", perms);
    h.install_and_register(
        m.clone(),
        r#"
        irori.registerHook("metadata.resolve", async (p) => {
            if (p.op === "notify") return await irori.callHost("host.ui.notify", { message: "hi" });
            if (p.op === "confirm") return await irori.callHost("host.ui.confirm", { message: "ok?" });
            return await irori.callHost("host.layout.set_grid_policy", { message: "dense" });
        });
        "#,
    )?;

    let notified = h
        .ext_host
        .invoke_hook(&m.id, "metadata.resolve", json!({ "op": "notify" }))
        .await?;
    assert_eq!(notified["method"], "host.ui.notify");
    assert_eq!(notified["gesture"], false);

    // Gesture-gated op fails without gesture, succeeds with invoke_hook_with_gesture.
    let err = h
        .ext_host
        .invoke_hook(&m.id, "metadata.resolve", json!({ "op": "confirm" }))
        .await
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("gesture"),
        "unexpected: {err:#}"
    );

    let confirmed = h
        .ext_host
        .invoke_hook_with_gesture(
            &irori_extensions::WorkerKey::default_slot(&m.id),
            "metadata.resolve",
            json!({ "op": "confirm" }),
            None,
            None,
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(confirmed["method"], "host.ui.confirm");
    assert_eq!(confirmed["gesture"], true);

    let layout = h
        .ext_host
        .invoke_hook(&m.id, "metadata.resolve", json!({ "op": "layout" }))
        .await?;
    assert_eq!(layout["method"], "host.layout.set_grid_policy");
    h.ext_host.shutdown().await;
    Ok(())
}
