use std::path::Path;
use std::sync::OnceLock;

use gpui_kit::TestAppContext;
use irori_core::{Paths, Runner};
use irori_extensions::{
    ConsentStore, ExtensionManifest, ExtensionPermissions, ExtensionStatus, ExtensionStorageLayout,
    inspect_local_extension, list_installed_extensions,
};
use irori_services::Backend;

use crate::model::{AddonsTab, capability_items, is_safe_addon_id, short_sha256};
use crate::ops::{self, ToggleOutcome};

fn ensure_test_paths() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("create temp test paths dir");
        let _ = Paths::init(Paths::under(tmp.path()));
        tmp
    });
    dir.path()
}

fn write_ext_dir(
    dir: &Path,
    id: &str,
    name: &str,
    version: &str,
    permissions: &ExtensionPermissions,
    bundle: &str,
) {
    std::fs::create_dir_all(dir).expect("create ext dir");
    let manifest = ExtensionManifest {
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: name.into(),
        version: version.into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: permissions.clone(),
    };
    std::fs::write(
        dir.join("extension.json"),
        serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write manifest");
    std::fs::write(dir.join("index.js"), bundle).expect("write bundle");
}

#[test]
fn headless_helpers_classify_ids_capabilities_and_digests() {
    assert!(is_safe_addon_id("community.midnight-shelf"));
    assert!(is_safe_addon_id("store_v1.alpha"));
    assert!(!is_safe_addon_id(""));
    assert!(!is_safe_addon_id("../escape"));
    assert!(!is_safe_addon_id(".hidden"));
    assert!(!is_safe_addon_id("bad/slash"));
    assert!(!is_safe_addon_id(" community.foo "));
    assert!(!is_safe_addon_id("community.foo\n"));
    assert!(!is_safe_addon_id(&"a".repeat(129)));
    assert!(is_safe_addon_id(&"a".repeat(128)));

    assert_eq!(short_sha256("0123456789abcdef0123"), "0123456789ab...");
    assert_eq!(short_sha256("short"), "short");

    let perms = ExtensionPermissions {
        store_adapter: true,
        secrets: true,
        library_read: true,
        hosts: vec!["https://api.example.org".into()],
        ..Default::default()
    };
    let caps = capability_items(&perms, None);
    assert_eq!(caps.len(), 3);
    assert!(
        caps.iter()
            .any(|c| c.key == "settings.addons.perm.store_adapter" && c.elevated)
    );
    assert!(
        caps.iter()
            .any(|c| c.key == "settings.addons.perm.secrets" && c.elevated)
    );
}

#[test]
fn consent_install_per_host_revocation_and_safe_mode_inventory_work_offline() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let layout = ExtensionStorageLayout::under(tmp.path());
    let consent = ConsentStore::new(layout);

    let src = tmp.path().join("src-store");
    let perms = ExtensionPermissions {
        store_adapter: true,
        hosts: vec![
            "https://api.example.org".into(),
            "https://cdn.example.org".into(),
        ],
        ..Default::default()
    };
    write_ext_dir(
        &src,
        "community.indie-store",
        "Indie Store",
        "1.0.0",
        &perms,
        "irori.registerHook('store.games', async () => []);",
    );

    let candidate = inspect_local_extension(&src, &consent).expect("inspect local extension");
    assert!(!candidate.is_upgrade);
    assert_eq!(candidate.report.ext_id, "community.indie-store");
    assert!(candidate.report.requires_consent);

    let (_, grant) = consent
        .install_with_consent(&candidate.staging_dir)
        .expect("install with consent");
    assert_eq!(grant.effective_hosts().len(), 2);

    // Revoke one host and verify effective_hosts excludes it while bundle verification still passes.
    let updated = consent
        .revoke_host("community.indie-store", "https://cdn.example.org")
        .expect("revoke host");
    assert_eq!(updated.effective_hosts(), vec!["https://api.example.org"]);
    assert!(updated.is_host_revoked("https://cdn.example.org"));

    let listed = list_installed_extensions(&consent, &["community.indie-store".into()], &[], false);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].status, ExtensionStatus::Active);
    assert_eq!(listed[0].effective_hosts(), vec!["https://api.example.org"]);

    // Restore host.
    let restored = consent
        .restore_host("community.indie-store", "https://cdn.example.org")
        .expect("restore host");
    assert_eq!(restored.effective_hosts().len(), 2);

    // Safe mode suppresses active extensions in inventory status.
    let safe_listed =
        list_installed_extensions(&consent, &["community.indie-store".into()], &[], true);
    assert_eq!(safe_listed[0].status, ExtensionStatus::Suppressed);

    // Rogue folder whose directory name mismatches manifest.id must be skipped.
    let rogue = consent.layout().extensions_data_dir().join("decoy-folder");
    write_ext_dir(
        &rogue,
        "community.indie-store",
        "Decoy Store",
        "9.9.9",
        &perms,
        "/* decoy */",
    );
    let after_rogue =
        list_installed_extensions(&consent, &["community.indie-store".into()], &[], false);
    assert_eq!(after_rogue.len(), 1);
    assert_eq!(after_rogue[0].manifest.name, "Indie Store");
}

#[gpui_kit::test]
async fn addons_view_renders_empty_and_filters_tabs_and_safe_mode(cx: &mut TestAppContext) {
    // The real inventory scan wakes GPUI from the backend's Tokio runtime.
    cx.executor().allow_parking();
    ensure_test_paths();
    // The real backend wakes GPUI from its Tokio I/O workers.
    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let view = cx.add_window(crate::AddonsView::new);
    let root = view.root(cx).expect("addons root");
    cx.condition(&root, |v, _| !v.loading).await;
    assert_eq!(cx.read(|cx| root.read(cx).tab()), AddonsTab::All);
    for tab in [AddonsTab::Extensions, AddonsTab::Packs, AddonsTab::All] {
        view.update(cx, |v, _, cx| v.set_tab(tab, cx))
            .expect("switch addons tab");
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| root.read(cx).tab()), tab);
    }

    backend.ext_host.set_suppressed(true);
    view.update(cx, |v, window, cx| v.reload(window, cx))
        .expect("reload suppressed addons");
    cx.condition(&root, |v, _| !v.loading).await;
    assert!(cx.read(|cx| root.read(cx).snapshot().suppressed));
    backend.ext_host.set_suppressed(false);
}

#[test]
fn dev_session_consent_approves_in_memory_without_writing_grants_json() {
    let root = ensure_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
    let dev_dir = root.join("dev-ext-sample");
    let perms = ExtensionPermissions {
        library_read: true,
        hosts: vec!["https://api.example.org".into()],
        ..Default::default()
    };
    write_ext_dir(
        &dev_dir,
        "community.dev-sample",
        "Dev Sample",
        "0.1.0",
        &perms,
        "irori.registerHook('metadata.resolve', async () => ({}));",
    );

    let inspected = backend
        .runtime()
        .block_on(ops::inspect_dev_extension(dev_dir.clone(), backend.clone()))
        .expect("inspect dev extension");

    // Mutating the bundle on disk between inspection and approval must fail closed (TOCTOU).
    std::fs::write(
        dev_dir.join("index.js"),
        "irori.registerHook('metadata.resolve', async () => ({ tampered: true }));",
    )
    .expect("tamper dev bundle");
    let toctou_err = backend
        .runtime()
        .block_on(ops::approve_dev_extension(
            dev_dir.clone(),
            inspected.clone(),
            backend.clone(),
            None,
        ))
        .expect_err("tampered dev bundle must fail approval");
    assert!(
        toctou_err.to_string().contains("changed on disk"),
        "unexpected error: {toctou_err:#}"
    );
    assert!(
        backend
            .ext_host
            .dev_session_grant("community.dev-sample")
            .is_none()
    );

    // Restore clean bundle and approve against matching inspected report.
    std::fs::write(
        dev_dir.join("index.js"),
        "irori.registerHook('metadata.resolve', async () => ({}));",
    )
    .expect("restore dev bundle");
    let report = backend
        .runtime()
        .block_on(ops::approve_dev_extension(
            dev_dir.clone(),
            inspected,
            backend.clone(),
            None,
        ))
        .expect("approve dev extension");
    assert_eq!(report.ext_id, "community.dev-sample");
    assert!(
        backend
            .ext_host
            .dev_session_grant("community.dev-sample")
            .is_some()
    );
    let consent = ops::consent_store(&backend);
    assert!(
        consent
            .read_grant("community.dev-sample")
            .expect("read grant")
            .is_none(),
        "--ext-dev must never write to grants.json"
    );

    // Approved --ext-dev extension must appear in Addons snapshot as Active,
    // allow in-memory host revocation, and unload cleanly without touching disk.
    let snap = backend
        .runtime()
        .block_on(ops::load_snapshot(backend.clone()));
    let dev_row = snap
        .find_extension("community.dev-sample")
        .expect("approved --ext-dev extension must appear in Addons snapshot");
    assert_eq!(dev_row.status, irori_extensions::ExtensionStatus::Active);
    assert!(dev_row.enabled);
    assert!(dev_row.grant.is_some());

    let updated = backend
        .runtime()
        .block_on(ops::set_host_revoked(
            "community.dev-sample".into(),
            "api.example.test".into(),
            true,
            false,
            true,
            backend.clone(),
            None,
        ))
        .expect("revoke host on dev session extension");
    assert!(
        updated
            .revoked_hosts
            .iter()
            .any(|h| h == "api.example.test")
    );
    assert!(
        consent
            .read_grant("community.dev-sample")
            .expect("read grant")
            .is_none(),
        "dev session host revocation must stay in memory"
    );

    backend
        .runtime()
        .block_on(ops::uninstall_extension(
            "community.dev-sample".into(),
            false,
            backend.clone(),
        ))
        .expect("unload dev session extension");
    let snap_after = backend
        .runtime()
        .block_on(ops::load_snapshot(backend.clone()));
    assert!(
        snap_after.find_extension("community.dev-sample").is_none(),
        "unloaded --ext-dev extension should disappear from Addons snapshot"
    );

    // TOCTOU check on approve_and_install_extension for a local folder.
    let cand_tamper = backend
        .runtime()
        .block_on(ops::inspect_extension_source(
            dev_dir.clone(),
            backend.clone(),
        ))
        .expect("inspect for tamper");
    std::fs::write(dev_dir.join("index.js"), "/* mutated */").expect("mutate folder");
    assert!(
        backend
            .runtime()
            .block_on(ops::approve_and_install_extension(
                cand_tamper,
                backend.clone(),
                None,
            ))
            .is_err()
    );
    std::fs::write(
        dev_dir.join("index.js"),
        "irori.registerHook('metadata.resolve', async () => ({}));",
    )
    .expect("restore folder");

    // Toggle/uninstall lifecycle test on installed extension.
    let cand = backend
        .runtime()
        .block_on(ops::inspect_extension_source(
            dev_dir.clone(),
            backend.clone(),
        ))
        .expect("inspect");
    backend
        .runtime()
        .block_on(ops::approve_and_install_extension(
            cand,
            backend.clone(),
            None,
        ))
        .expect("install");
    assert!(
        backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == "community.dev-sample")
    );
    let outcome = backend
        .runtime()
        .block_on(ops::toggle_extension(
            "community.dev-sample".into(),
            false,
            false,
            backend.clone(),
            None,
        ))
        .expect("disable");
    assert_eq!(outcome, ToggleOutcome::Disabled);
    assert!(
        !backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == "community.dev-sample")
    );

    // Reviewing an update is independent of the enable switch.
    std::fs::write(dev_dir.join("index.js"), "/* next */").unwrap();
    let update = backend
        .runtime()
        .block_on(ops::inspect_extension_source(dev_dir, backend.clone()))
        .unwrap();
    assert!(update.is_upgrade);
    backend
        .runtime()
        .block_on(ops::approve_and_install_extension(
            update,
            backend.clone(),
            None,
        ))
        .unwrap();
    assert!(
        !backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == "community.dev-sample")
    );

    // Enabling a tampered installed bundle must fail closed and leave enabled_extensions unchanged.
    let installed_bundle = consent
        .layout()
        .bundle_dir("community.dev-sample")
        .join("index.js");
    std::fs::write(&installed_bundle, "/* tampered installed */").expect("tamper installed");
    assert!(
        backend
            .runtime()
            .block_on(ops::toggle_extension(
                "community.dev-sample".into(),
                true,
                false,
                backend.clone(),
                None,
            ))
            .is_err()
    );
    assert!(
        !backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == "community.dev-sample")
    );
    let _ = backend
        .runtime()
        .block_on(ops::uninstall_extension(
            "community.dev-sample".into(),
            false,
            backend.clone(),
        ))
        .expect("uninstall");
    assert!(
        consent
            .read_grant("community.dev-sample")
            .expect("read grant after uninstall")
            .is_none()
    );
    // Runner::extension round-trip sanity check.
    let runner = Runner::extension("community.dev-sample").expect("runner");
    assert_eq!(runner.extension_id(), Some("community.dev-sample"));
}

#[test]
fn hooks_populates_all_addon_surfaces() {
    let bundle = crate::hooks(irori_ui::hooks::PackApplyCallbacks::default());
    assert!(bundle.packs_settings_panel.is_some());
    assert!(bundle.extensions_manage_tab.is_some());
    assert!(bundle.trial_bar_view.is_some());
    assert!(bundle.game_card_badges.is_some());
    assert!(bundle.sidebar_pages.is_some());
    assert!(bundle.bp_extension_shelves.is_some());
    assert!(bundle.bp_packs_panel.is_some());
}

#[test]
fn a_renamed_extension_must_not_be_routed_as_a_theme() {
    use std::io::Write as _;
    let tmp = tempfile::tempdir().unwrap();
    let misleading = tmp.path().join("badge.irori-pack.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&misleading).unwrap());
    zip.start_file("extension.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"{}").unwrap();
    zip.finish().unwrap();
    assert!(
        matches!(irori_packs::local::review_local_source(&misleading).unwrap(), irori_packs::local::LocalReview::Extension(p) if p == misleading)
    );
}

fn exercise_live_session(with_helper: bool) {
    use crate::dev_extension::Edit;
    ensure_test_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let id = "community.dev-watch";
    let domain = "https://api.example.org".to_owned();
    let mut permissions = ExtensionPermissions {
        library_read: true,
        hosts: vec![domain.clone()],
        ..Default::default()
    };
    let save =
        |p: &ExtensionPermissions, src: &str| write_ext_dir(&dir, id, "Watch", "0.2.1", p, src);
    let valid = "irori.registerHook('metadata.resolve', async () => ({}));";
    save(&permissions, valid);
    b.runtime().block_on(async {
        let read = || Edit::inspect(id.into(), b.clone());
        let grant = || b.ext_host.dev_session_grant(id).unwrap();
        let report = ops::inspect_dev_extension(dir.clone(), b.clone())
            .await
            .unwrap();
        ops::approve_dev_extension(dir.clone(), report, b.clone(), None)
            .await
            .unwrap();
        assert!(read().await.unwrap().is_none());
        let revoked = ops::set_host_revoked(
            id.into(),
            domain.clone(),
            true,
            false,
            true,
            b.clone(),
            None,
        )
        .await
        .unwrap();
        assert!(revoked.effective_hosts().is_empty());
        assert!(!b.ext_host.has_active_workers());
        save(&permissions, "irori.registerHook(");
        if with_helper {
            let result = read()
                .await
                .unwrap()
                .unwrap()
                .apply(false, b.clone(), None)
                .await;
            assert!(format!("{:#}", result.unwrap_err()).contains("index.js"));
            assert_eq!(b.ext_host.dev_project(id).unwrap().source, valid);
        }
        assert_eq!(grant(), revoked);
        permissions.hosts.push("https://covers.example.org".into());
        save(&permissions, "/* added host */");
        let edit = read().await.unwrap().unwrap();
        assert!(edit.report.requires_consent);
        assert!(edit.apply(false, b.clone(), None).await.is_err());
        let stale = read().await.unwrap().unwrap();
        save(&permissions, "/* changed again */");
        let err = stale.apply(true, b.clone(), None).await.unwrap_err();
        assert!(err.to_string().contains("changed on disk"));
        assert_eq!(grant(), revoked);
        assert!(!b.ext_host.has_active_workers());
        if with_helper {
            read()
                .await
                .unwrap()
                .unwrap()
                .apply(true, b.clone(), None)
                .await
                .unwrap();
            assert_eq!(
                grant().effective_hosts(),
                vec!["https://covers.example.org"]
            );
            permissions.hosts.pop();
            save(&permissions, "/* reduced */");
            let edit = read().await.unwrap().unwrap();
            assert!(!edit.report.requires_consent);
            edit.apply(false, b.clone(), None).await.unwrap();
            assert!(grant().effective_hosts().is_empty());
            assert_eq!(grant().revoked_hosts, vec![domain.clone()]);
            assert!(!b.ext_host.has_active_workers());
        }
        save(&permissions, "/* stale after disable */");
        let edit = read().await.unwrap().unwrap();
        ops::toggle_extension(id.into(), false, false, b.clone(), None)
            .await
            .unwrap();
        assert!(edit.apply(true, b.clone(), None).await.is_err());
        assert!(b.ext_host.dev_project(id).is_none());
        assert!(b.ext_host.dev_session_grant(id).is_none());
        assert!(ops::consent_store(&b).read_grant(id).unwrap().is_none());
    });
}

#[test]
fn dev_edits_require_current_approval_and_preserve_revocation() {
    exercise_live_session(false);
}

#[test]
#[ignore = "requires irori-ext-host next to the test binary"]
fn dev_edits_use_a_real_disposable_worker() {
    exercise_live_session(true);
}
