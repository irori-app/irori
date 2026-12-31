use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui_kit::TestAppContext;
use irori_core::{Paths, Runner};
use irori_extensions::{
    DEFAULT_SLOT_ID, ExtensionManifest, ExtensionPermissions, RenderedSlotSection, UiSlotKind,
    UiSlotNode, UiSlotShelfEntry,
};
use irori_services::{Backend, LibrarySnapshot};

use super::*;

fn ensure_slot_test_paths() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp test paths dir");
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
    dir.path()
}

fn sample_section(ext_id: &str, ext_name: &str, node: UiSlotNode) -> RenderedSlotSection {
    RenderedSlotSection {
        ext_id: ext_id.into(),
        ext_name: ext_name.into(),
        node,
    }
}

fn manifest_with_slots(id: &str, slots: &[&str]) -> ExtensionManifest {
    ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: id.into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: ExtensionPermissions {
            ui_slots: slots.iter().map(|s| (*s).to_owned()).collect(),
            ..Default::default()
        },
    }
}

#[test]
fn shelf_extraction_deduplicates_validates_and_caps_entries() {
    let mut raw_entries = vec![
        UiSlotShelfEntry {
            runner: " steam ".into(),
            app_name: " 620 ".into(),
            subtitle: Some(" 3h ".into()),
        },
        // Duplicate of steam:620 must be dropped.
        UiSlotShelfEntry {
            runner: "steam".into(),
            app_name: "620".into(),
            subtitle: Some("duplicate".into()),
        },
        // Blank runner or app_name must be dropped.
        UiSlotShelfEntry {
            runner: "   ".into(),
            app_name: "100".into(),
            subtitle: None,
        },
        UiSlotShelfEntry {
            runner: "gog".into(),
            app_name: "".into(),
            subtitle: None,
        },
        // Oversized runner must be dropped.
        UiSlotShelfEntry {
            runner: "x".repeat(MAX_TEXT_CHARS + 1),
            app_name: "101".into(),
            subtitle: None,
        },
        // Valid entry with whitespace-only subtitle normalizes subtitle to None.
        UiSlotShelfEntry {
            runner: "gog".into(),
            app_name: "1207658924".into(),
            subtitle: Some("   ".into()),
        },
    ];
    for idx in 0..(MAX_SHELF_ENTRIES + 8) {
        raw_entries.push(UiSlotShelfEntry {
            runner: "epic".into(),
            app_name: format!("app-{idx}"),
            subtitle: Some("short".into()),
        });
    }

    let shelf_node = UiSlotNode::Shelf {
        title: " Short Games ".into(),
        entries: raw_entries,
    };

    let entries = ui_slot_shelf_to_entries(&shelf_node);
    assert_eq!(entries.len(), MAX_SHELF_ENTRIES);
    assert_eq!(entries[0].runner, "steam");
    assert_eq!(entries[0].app_name, "620");
    assert_eq!(entries[0].subtitle.as_deref(), Some("3h"));
    assert_eq!(entries[1].runner, "gog");
    assert_eq!(entries[1].app_name, "1207658924");
    assert_eq!(entries[1].subtitle, None);

    let shelf_sec = sample_section("community.hltb", "HLTB", shelf_node);
    let bp_shelf = extract_bp_shelf(&shelf_sec).expect("bp shelf extracted");
    assert_eq!(bp_shelf.extension_id, "community.hltb");
    assert_eq!(bp_shelf.title, "Short Games");
    assert_eq!(bp_shelf.entries.len(), MAX_SHELF_ENTRIES);

    // Blank shelf title returns None.
    let blank_title = sample_section(
        "community.hltb",
        "HLTB",
        UiSlotNode::Shelf {
            title: "   ".into(),
            entries: vec![],
        },
    );
    assert!(extract_bp_shelf(&blank_title).is_none());

    // Non-shelf nodes return empty entries and None for extract_bp_shelf.
    let non_shelf = UiSlotNode::Text {
        text: "hello".into(),
        muted: false,
    };
    assert!(ui_slot_shelf_to_entries(&non_shelf).is_empty());
    let non_shelf_sec = sample_section("community.hltb", "HLTB", non_shelf);
    assert!(extract_bp_shelf(&non_shelf_sec).is_none());
}

#[test]
fn build_slot_action_params_populates_slot_action_os_and_optional_game() {
    let sidebar = build_slot_action_params(UiSlotKind::SidebarPage, "refresh", None);
    assert_eq!(sidebar["slot"], "sidebar_page");
    assert_eq!(sidebar["action_id"], "refresh");
    assert_eq!(sidebar["os"], current_os_name());
    assert!(sidebar.get("runner").is_none());

    let id = GameId::new(Runner::Steam, "620");
    let badge = build_slot_action_params(
        UiSlotKind::GameCardBadge,
        "inspect",
        Some((&id, "Portal 2")),
    );
    assert_eq!(badge["slot"], "game_card_badge");
    assert_eq!(badge["action_id"], "inspect");
    assert_eq!(badge["runner"], "steam");
    assert_eq!(badge["app_name"], "620");
    assert_eq!(badge["title"], "Portal 2");
}

#[test]
fn slot_cache_enforces_lru_cap_and_revision_invalidation() {
    let cache = SlotCache::with_capacity(3);
    assert_eq!(cache.capacity(), 3);
    assert!(cache.is_empty());

    let sample = |ext: &str| {
        vec![sample_section(
            ext,
            ext,
            UiSlotNode::Badge {
                label: ext.into(),
                tone: None,
            },
        )]
    };

    let k1 = SlotCacheKey::new(UiSlotKind::GameCardBadge, "steam:1", 1);
    let k2 = SlotCacheKey::new(UiSlotKind::GameCardBadge, "steam:2", 1);
    let k3 = SlotCacheKey::new(UiSlotKind::GameCardBadge, "steam:3", 1);
    let k4 = SlotCacheKey::new(UiSlotKind::GameCardBadge, "steam:4", 1);

    cache.invalidate(1);
    cache.insert(k1.clone(), sample("ext.1"));
    cache.insert(k2.clone(), sample("ext.2"));
    cache.insert(k3.clone(), sample("ext.3"));
    assert_eq!(cache.len(), 3);

    // Touch k1 so k2 becomes least-recently-used.
    assert!(cache.get_entry(&k1).is_some());

    // Inserting k4 must evict k2 while preserving k1, k3, k4.
    cache.insert(k4.clone(), sample("ext.4"));
    assert_eq!(cache.len(), 3);
    assert!(cache.get_entry(&k1).is_some());
    assert!(cache.get_entry(&k2).is_none());
    assert!(cache.get_entry(&k3).is_some());
    assert!(cache.get_entry(&k4).is_some());

    // Revision invalidation clears all cached entries and bumps epoch.
    let prev_epoch = cache.epoch();
    cache.invalidate(2);
    assert_eq!(cache.revision(), 2);
    assert_ne!(cache.epoch(), prev_epoch);
    assert!(cache.is_empty());
}

#[test]
fn slot_cache_deduplicates_fetches_cancels_stale_epochs_and_replaces_nodes() {
    let cache = SlotCache::new();
    assert_eq!(cache.capacity(), MAX_SLOT_CACHE_ENTRIES);

    let key = SlotCacheKey::new(UiSlotKind::SidebarPage, "", 5);
    cache.invalidate(5);

    let (epoch, token) = cache.begin_fetch(&key).expect("first fetch starts");
    assert!(!token.is_cancelled());
    assert!(
        cache.begin_fetch(&key).is_none(),
        "duplicate in-flight fetch must be suppressed"
    );

    // Invalidation mid-flight cancels the in-flight token and discards stale finish_fetch.
    cache.invalidate_on_extension_toggle();
    assert!(token.is_cancelled());
    assert!(!cache.finish_fetch(key.clone(), epoch, Vec::new()));
    assert!(cache.get_entry(&key).is_none());

    // Fresh fetch after invalidation succeeds and populates cache.
    let (epoch2, token2) = cache
        .begin_fetch(&key)
        .expect("post-invalidation fetch starts");
    assert!(!token2.is_cancelled());
    let initial = vec![sample_section(
        "community.planner",
        "Planner",
        UiSlotNode::Text {
            text: "Before".into(),
            muted: false,
        },
    )];
    assert!(cache.finish_fetch(key.clone(), epoch2, initial));
    assert_eq!(cache.get(UiSlotKind::SidebarPage, "").len(), 1);

    // In-place node replacement updates only the matching extension.
    let updated_node = UiSlotNode::Text {
        text: "After".into(),
        muted: true,
    };
    assert!(cache.replace_section_node(
        UiSlotKind::SidebarPage,
        "",
        "community.planner",
        updated_node.clone(),
    ));
    assert!(!cache.replace_section_node(
        UiSlotKind::SidebarPage,
        "",
        "community.missing",
        updated_node.clone(),
    ));
    let after = cache.get(UiSlotKind::SidebarPage, "");
    assert_eq!(after[0].node, updated_node);

    // Per-slot invalidation removes only that slot/scope.
    let other = SlotCacheKey::new(UiSlotKind::BigpictureShelf, "", 5);
    cache.insert(other.clone(), Vec::new());
    cache.invalidate_slot(UiSlotKind::SidebarPage, "");
    assert!(cache.get_entry(&key).is_none());
    assert!(cache.get_entry(&other).is_some());
}

#[gpui_kit::test]
fn slot_host_zero_spawns_when_suppressed_or_no_matching_extension(cx: &mut TestAppContext) {
    ensure_slot_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    backend
        .settings
        .update_app(|s| s.enabled_extensions.clear());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        install_slot_host(cx);
    });

    let id = GameId::new(Runner::Steam, "620");

    // 1. No extensions enabled -> zero spawns, empty results.
    cx.update(|cx| {
        assert!(!has_potential_slot_extension(UiSlotKind::GameCardBadge, cx));
        assert!(!has_potential_slot_extension(UiSlotKind::SidebarPage, cx));
        assert!(!has_potential_slot_extension(
            UiSlotKind::BigpictureShelf,
            cx
        ));
        assert!(game_card_badges(&id, cx).is_empty());
        assert!(sidebar_pages(cx).is_empty());
        assert!(bp_extension_shelves(cx).is_empty());
        assert!(!request_slot_fetch(
            SlotFetchRequest {
                slot: UiSlotKind::SidebarPage,
                game: None,
                title: None,
            },
            String::new(),
            0,
            cx,
        ));
    });
    assert_eq!(backend.ext_host.active_worker_count(), 0);

    // 2. Registered extension that declares only game_page_section -> zero spawns for other slots.
    backend.ext_host.register_extension(
        DEFAULT_SLOT_ID,
        manifest_with_slots("community.game-only", &["game_page_section"]),
        "// game_page_section only".into(),
    );
    cx.update(|cx| {
        assert!(!has_potential_slot_extension(UiSlotKind::GameCardBadge, cx));
        assert!(!has_potential_slot_extension(UiSlotKind::SidebarPage, cx));
        assert!(!has_potential_slot_extension(
            UiSlotKind::BigpictureShelf,
            cx
        ));
        assert!(game_card_badges(&id, cx).is_empty());
        assert!(sidebar_pages(cx).is_empty());
        assert!(bp_extension_shelves(cx).is_empty());
    });
    assert_eq!(backend.ext_host.active_worker_count(), 0);

    // 3. Registered matching badge extension, suppressed in safe mode -> zero spawns and hides cache.
    backend.ext_host.register_extension(
        DEFAULT_SLOT_ID,
        manifest_with_slots("community.badge-ext", &["game_card_badge"]),
        "// badge".into(),
    );
    backend.ext_host.set_suppressed(true);
    cx.update(|cx| {
        let model = install_slot_host(cx);
        let rev = current_library_revision(cx);
        model.read(cx).cache.insert(
            SlotCacheKey::new(UiSlotKind::GameCardBadge, id.key(), rev),
            vec![sample_section(
                "community.badge-ext",
                "Badge",
                UiSlotNode::Badge {
                    label: "12h".into(),
                    tone: Some("accent".into()),
                },
            )],
        );
        assert!(!has_potential_slot_extension(UiSlotKind::GameCardBadge, cx));
        assert!(game_card_badges(&id, cx).is_empty());
        assert!(!request_slot_fetch(
            SlotFetchRequest {
                slot: UiSlotKind::GameCardBadge,
                game: Some(id.clone()),
                title: Some("Portal 2".into()),
            },
            id.key(),
            rev,
            cx,
        ));
    });
    backend.ext_host.set_suppressed(false);
    assert_eq!(backend.ext_host.active_worker_count(), 0);
}

#[gpui_kit::test]
fn slot_host_renders_cached_badges_sidebar_pages_and_bp_shelves(cx: &mut TestAppContext) {
    ensure_slot_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    backend
        .settings
        .update_app(|s| s.enabled_extensions.clear());

    let id = GameId::new(Runner::Steam, "620");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        let model = install_slot_host(cx);
        let rev = current_library_revision(cx);
        let cache = &model.read(cx).cache;

        // Badge + unsupported Icon: ui_slot_node_to_widget converts Badge and filters Icon.
        cache.insert(
            SlotCacheKey::new(UiSlotKind::GameCardBadge, id.key(), rev),
            vec![
                sample_section(
                    "community.hltb",
                    "HLTB",
                    UiSlotNode::Badge {
                        label: "14h".into(),
                        tone: Some("accent".into()),
                    },
                ),
                sample_section(
                    "community.icon-only",
                    "Icon",
                    UiSlotNode::Icon {
                        name: "clock".into(),
                    },
                ),
            ],
        );

        // Sidebar page with interactive controls and https link.
        cache.insert(
            SlotCacheKey::new(UiSlotKind::SidebarPage, "", rev),
            vec![sample_section(
                "community.planner",
                "Backlog Planner",
                UiSlotNode::Column {
                    children: vec![
                        UiSlotNode::Heading {
                            text: "Queue".into(),
                        },
                        UiSlotNode::Row {
                            children: vec![
                                UiSlotNode::Button {
                                    label: "Sync".into(),
                                    action_id: "sync".into(),
                                },
                                UiSlotNode::Link {
                                    label: "Docs".into(),
                                    href: "https://example.org/planner".into(),
                                },
                            ],
                        },
                    ],
                },
            )],
        );

        // Big Picture shelf.
        cache.insert(
            SlotCacheKey::new(UiSlotKind::BigpictureShelf, "", rev),
            vec![sample_section(
                "community.short",
                "Short",
                UiSlotNode::Shelf {
                    title: "Quick Sessions".into(),
                    entries: vec![UiSlotShelfEntry {
                        runner: "steam".into(),
                        app_name: "620".into(),
                        subtitle: Some("3h".into()),
                    }],
                },
            )],
        );

        let badges = game_card_badges(&id, cx);
        assert_eq!(badges.len(), 1);

        let shelves = bp_extension_shelves(cx);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].extension_id, "community.short");
        assert_eq!(shelves[0].title, "Quick Sessions");
        assert_eq!(shelves[0].entries.len(), 1);
        assert_eq!(shelves[0].entries[0].app_name, "620");
    });

    // Mount the returned sidebar page view in a test window and verify it renders cleanly.
    let pages = cx.update(|cx| sidebar_pages(cx));
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].ext_id, "community.planner");
    assert_eq!(pages[0].title.as_ref(), "Backlog Planner");

    let render_page = pages[0].render_page.clone();
    let _win = cx.add_window(move |window, cx| {
        let view = render_page(window, cx);
        struct Host {
            child: gpui_kit::AnyView,
        }
        impl gpui_kit::Render for Host {
            fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                use gpui_kit::{ParentElement as _, Styled as _};
                gpui_kit::div().size_full().child(self.child.clone())
            }
        }
        Host { child: view }
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn slot_host_invalidates_on_library_revision_and_settings_change(cx: &mut TestAppContext) {
    ensure_slot_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    backend
        .settings
        .update_app(|s| s.enabled_extensions.clear());

    let model = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        install_slot_host(cx)
    });

    // Seed cache at initial library revision.
    let (rev0, epoch0, gen0) = cx.update(|cx| {
        let rev = current_library_revision(cx);
        let m = model.read(cx);
        m.cache.insert(
            SlotCacheKey::new(UiSlotKind::SidebarPage, "", rev),
            vec![sample_section(
                "community.planner",
                "Planner",
                UiSlotNode::Text {
                    text: "v1".into(),
                    muted: false,
                },
            )],
        );
        assert_eq!(m.cache.len(), 1);
        (rev, m.cache.epoch(), m.generation)
    });

    // Simulate Event::LibraryUpdated advancing snapshot.revision.
    let next_rev = rev0 + 1;
    cx.update(|cx| {
        let lib = models(cx).library.clone();
        lib.update(cx, |l, cx| {
            l.snapshot = Arc::new(LibrarySnapshot::new(
                next_rev,
                Default::default(),
                Default::default(),
            ));
            cx.notify();
        });
    });
    cx.run_until_parked();

    let (epoch1, gen1) = cx.update(|cx| {
        let m = model.read(cx);
        assert!(m.cache.is_empty(), "library revision bump must clear cache");
        assert_eq!(m.cache.revision(), next_rev);
        assert!(m.cache.epoch() > epoch0);
        assert!(m.generation > gen0);
        // Re-seed cache at the new revision.
        m.cache.insert(
            SlotCacheKey::new(UiSlotKind::SidebarPage, "", next_rev),
            vec![sample_section(
                "community.planner",
                "Planner",
                UiSlotNode::Text {
                    text: "v2".into(),
                    muted: false,
                },
            )],
        );
        (m.cache.epoch(), m.generation)
    });

    // Simulate settings change toggling enabled_extensions.
    backend.settings.update_app(|s| {
        s.enabled_extensions.push("community.planner".into());
    });
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            s.app = backend.settings.app();
            cx.notify();
        });
    });
    cx.run_until_parked();

    let (epoch2, gen2) = cx.update(|cx| {
        let m = model.read(cx);
        assert!(
            m.cache.is_empty(),
            "enabled_extensions settings change must invalidate cache"
        );
        assert!(m.cache.epoch() > epoch1);
        assert!(m.generation > gen1);
        (m.cache.epoch(), m.generation)
    });

    // Explicit invalidate_slots also bumps epoch & generation.
    cx.update(|cx| {
        invalidate_slots(cx);
        let m = model.read(cx);
        assert!(m.cache.epoch() > epoch2);
        assert!(m.generation > gen2);
    });

    // Clean up shared test settings.
    backend
        .settings
        .update_app(|s| s.enabled_extensions.clear());
}

#[test]
fn slot_cache_get_arc_shares_allocation_and_tracks_empty_fast_hint() {
    let cache = SlotCache::new();
    assert!(cache.is_empty_fast());
    cache.invalidate(3);
    assert!(cache.is_empty_fast());

    let key = SlotCacheKey::new(UiSlotKind::GameCardBadge, "steam:620", 3);
    cache.insert(
        key,
        vec![sample_section(
            "community.hltb",
            "HLTB",
            UiSlotNode::Badge {
                label: "9h".into(),
                tone: None,
            },
        )],
    );
    assert!(!cache.is_empty_fast());

    let first = cache
        .get_arc(UiSlotKind::GameCardBadge, "steam:620", 3)
        .expect("cached arc");
    let second = cache
        .get_arc(UiSlotKind::GameCardBadge, "steam:620", 3)
        .expect("second cached arc");
    assert!(
        Arc::ptr_eq(&first, &second),
        "repeated slot cache reads must share Arc without deep-cloning slot trees"
    );

    // Wrong library revision misses without mutating entry count.
    assert!(
        cache
            .get_arc(UiSlotKind::GameCardBadge, "steam:620", 4)
            .is_none()
    );
    assert!(!cache.is_empty_fast());

    cache.invalidate_slot(UiSlotKind::GameCardBadge, "steam:620");
    assert!(cache.is_empty_fast());
}

#[gpui_kit::test]
fn slot_host_potential_mask_fails_open_for_unregistered_and_narrows_on_refresh(
    cx: &mut TestAppContext,
) {
    ensure_slot_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    backend
        .settings
        .update_app(|s| s.enabled_extensions = vec!["community.lazy".into()]);

    let model = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        install_slot_host(cx)
    });

    // Enabled extension not yet registered in ext_host -> fails open for all slots.
    cx.read(|cx| {
        let m = model.read(cx);
        assert!(m.has_potential_slot(UiSlotKind::GameCardBadge));
        assert!(m.has_potential_slot(UiSlotKind::SidebarPage));
        assert!(m.has_potential_slot(UiSlotKind::BigpictureShelf));
    });

    // After lazy manifest registration declaring only sidebar_page + refresh, mask narrows.
    backend.ext_host.register_extension(
        DEFAULT_SLOT_ID,
        manifest_with_slots("community.lazy", &["sidebar_page"]),
        "// lazy".into(),
    );
    cx.update(|cx| {
        refresh_potential_slots(cx);
        let m = model.read(cx);
        assert!(!m.has_potential_slot(UiSlotKind::GameCardBadge));
        assert!(m.has_potential_slot(UiSlotKind::SidebarPage));
        assert!(!m.has_potential_slot(UiSlotKind::BigpictureShelf));
        // Uncached sidebar_page with a matching extension reports loading -> shell preserves ActiveAddonPage.
        assert!(is_sidebar_page_loading(cx));
        let rev = current_library_revision(cx);
        m.cache
            .insert(SlotCacheKey::new(UiSlotKind::SidebarPage, "", rev), vec![]);
        assert!(!is_sidebar_page_loading(cx));
        // Clearing slot cache on tray hide restores loading state until reload completes.
        clear_slot_cache(cx);
        assert!(is_sidebar_page_loading(cx));
    });

    // Clearing enabled extensions + refresh clears all bits.
    backend
        .settings
        .update_app(|s| s.enabled_extensions.clear());
    backend
        .ext_host
        .set_enabled_extensions(Vec::<String>::new());
    cx.update(|cx| {
        refresh_potential_slots(cx);
        let m = model.read(cx);
        assert!(!m.has_potential_slot(UiSlotKind::GameCardBadge));
        assert!(!m.has_potential_slot(UiSlotKind::SidebarPage));
        assert!(!m.has_potential_slot(UiSlotKind::BigpictureShelf));
    });
}
