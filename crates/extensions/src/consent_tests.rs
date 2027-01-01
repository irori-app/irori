use std::path::Path;
use std::sync::Arc;

use irori_core::cmd_spec::CancellationToken;
use serde_json::json;

use super::*;
use crate::ext_host::{
    ExtHostConfig, ExtHostManager, ExtensionManifest, ExtensionPermissions, WorkerKey,
};

pub(super) fn write_ext_dir(
    dir: &Path,
    id: &str,
    version: &str,
    permissions: &ExtensionPermissions,
    bundle: &str,
) -> ExtensionManifest {
    std::fs::create_dir_all(dir).unwrap();
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        events: Default::default(),
        manifest_version: 1,
        options: None,
        id: id.into(),
        name: format!("Ext {id}"),
        version: version.into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        permissions: permissions.clone(),
    };
    std::fs::write(
        dir.join("extension.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(dir.join("index.js"), bundle).unwrap();
    manifest
}

#[test]
fn sha256_verification_blocks_tampered_bundle_and_ungranted_escalation() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ExtensionStorageLayout::under(tmp.path());
    let store = ConsentStore::new(layout);

    let src = tmp.path().join("src-v1");
    let perms = ExtensionPermissions {
        hosts: vec!["https://api.example.com".into()],
        library_read: true,
        ..Default::default()
    };
    let manifest = write_ext_dir(&src, "community.alpha", "1.0.0", &perms, "const x = 1;");

    // Before consent, verification fails.
    assert!(
        store
            .verify_bundle_before_spawn(&manifest, b"const x = 1;")
            .is_err()
    );

    // Install with explicit consent; verification succeeds.
    let (active_dir, grant) = store.install_with_consent(&src).unwrap();
    assert_eq!(grant.bundle_sha256, sha256_hex(b"const x = 1;"));
    let (_, _, verified) = store
        .verify_installed_before_spawn("community.alpha")
        .unwrap();
    assert_eq!(verified.version, "1.0.0");

    // 1-byte tamper in bundle fails SHA-256 verification before spawn.
    std::fs::write(active_dir.join("index.js"), "const x = 2;").unwrap();
    let err = store
        .verify_installed_before_spawn("community.alpha")
        .unwrap_err();
    assert!(err.to_string().contains("SHA-256 mismatch"));

    // Restore valid bundle, then escalate permissions in manifest without re-consent.
    std::fs::write(active_dir.join("index.js"), "const x = 1;").unwrap();
    let mut escalated = manifest.clone();
    escalated.permissions.secrets = true;
    let err = store
        .verify_bundle_before_spawn(&escalated, b"const x = 1;")
        .unwrap_err();
    assert!(err.to_string().contains("ungranted permissions"));
}

#[test]
fn escalating_upgrade_stages_in_pending_while_keeping_active_version_intact() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ExtensionStorageLayout::under(tmp.path());
    let store = ConsentStore::new(layout);

    // Install v1 with library_read only.
    let v1_src = tmp.path().join("v1");
    let v1_perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };
    write_ext_dir(&v1_src, "community.up", "1.0.0", &v1_perms, "/* v1 */");
    let (active_dir, v1_grant) = store.install_with_consent(&v1_src).unwrap();

    // v2 expands permissions (adds host + secrets) -> must stage in .pending/<ext_id>.
    let v2_src = tmp.path().join("v2");
    let v2_perms = ExtensionPermissions {
        library_read: true,
        hosts: vec!["https://new.example.com".into()],
        secrets: true,
        ..Default::default()
    };
    write_ext_dir(&v2_src, "community.up", "2.0.0", &v2_perms, "/* v2 */");

    let outcome = store.stage_upgrade(&v2_src).unwrap();
    let UpgradeOutcome::PendingConsent {
        pending_dir,
        report,
    } = outcome
    else {
        panic!("expected PendingConsent for permission-escalating upgrade");
    };
    assert_eq!(
        pending_dir,
        store.layout().pending_upgrade_dir("community.up")
    );
    assert!(pending_dir.is_dir());
    assert!(report.requires_consent);
    let diff = report.diff.as_ref().unwrap();
    assert!(diff.is_escalation());
    assert_eq!(diff.added_hosts, vec!["https://new.example.com"]);
    assert_eq!(diff.added_flags, vec!["secrets"]);

    // Active v1 bundle and grants.json remain 100% untouched!
    assert_eq!(
        std::fs::read_to_string(active_dir.join("index.js")).unwrap(),
        "/* v1 */"
    );
    assert_eq!(store.read_grant("community.up").unwrap().unwrap(), v1_grant);
    assert!(store.verify_installed_before_spawn("community.up").is_ok());

    // Discarding removes .pending/<ext_id> and preserves active v1.
    assert!(store.discard_pending_upgrade("community.up").unwrap());
    assert!(!pending_dir.exists());
    assert_eq!(
        std::fs::read_to_string(active_dir.join("index.js")).unwrap(),
        "/* v1 */"
    );

    // Re-stage v2, then explicitly approve -> replaces active bundle & removes .pending.
    let _ = store.stage_upgrade(&v2_src).unwrap();
    let v2_grant = store.approve_pending_upgrade("community.up").unwrap();
    assert_eq!(v2_grant.version, "2.0.0");
    assert!(!pending_dir.exists());
    assert_eq!(
        std::fs::read_to_string(active_dir.join("index.js")).unwrap(),
        "/* v2 */"
    );
    assert!(store.verify_installed_before_spawn("community.up").is_ok());

    // v2.1 narrows permissions (drops secrets) -> applies immediately without staging.
    let v21_src = tmp.path().join("v21");
    let v21_perms = ExtensionPermissions {
        library_read: true,
        hosts: vec!["https://new.example.com".into()],
        secrets: false,
        ..Default::default()
    };
    write_ext_dir(&v21_src, "community.up", "2.1.0", &v21_perms, "/* v2.1 */");
    let outcome = store.stage_upgrade(&v21_src).unwrap();
    assert!(matches!(outcome, UpgradeOutcome::Applied { .. }));
    assert!(!pending_dir.exists());
    assert_eq!(
        std::fs::read_to_string(active_dir.join("index.js")).unwrap(),
        "/* v2.1 */"
    );
}

#[test]
fn ext_dev_session_consent_requires_initial_approval_and_reapproval_on_growth() {
    let tmp = tempfile::tempdir().unwrap();
    let dev_dir = tmp.path().join("dev-ext");

    let p1 = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };
    write_ext_dir(&dev_dir, "local.dev", "0.1.0", &p1, "/* iter 1 */");

    let mut session = DevSessionConsent::new();
    // 1. Initial load requires session consent.
    assert!(matches!(
        session.evaluate(&dev_dir).unwrap(),
        DevConsentDecision::NeedsInitialApproval { .. }
    ));

    // 2. Approve for this session.
    session.approve(&dev_dir).unwrap();
    assert!(matches!(
        session.evaluate(&dev_dir).unwrap(),
        DevConsentDecision::Approved { .. }
    ));

    // 3. Code-only edit with same permissions stays approved without prompting.
    std::fs::write(dev_dir.join("index.js"), "/* iter 2 */").unwrap();
    let decision = session.evaluate(&dev_dir).unwrap();
    let DevConsentDecision::Approved { bundle_sha256, .. } = decision else {
        panic!("code edit with unchanged permissions should remain approved");
    };
    assert_eq!(bundle_sha256, sha256_hex(b"/* iter 2 */"));

    // 4. Expanding permissions requires re-approval!
    let p2 = ExtensionPermissions {
        library_read: true,
        hosts: vec!["https://api.example.com".into()],
        ..Default::default()
    };
    write_ext_dir(&dev_dir, "local.dev", "0.1.0", &p2, "/* iter 3 */");
    let decision = session.evaluate(&dev_dir).unwrap();
    let DevConsentDecision::NeedsReapproval { report } = decision else {
        panic!("permission growth in --ext-dev must require re-approval");
    };
    assert_eq!(
        report.diff.unwrap().added_hosts,
        vec!["https://api.example.com"]
    );

    // 5. Re-approving allows reload.
    session.approve(&dev_dir).unwrap();
    assert!(matches!(
        session.evaluate(&dev_dir).unwrap(),
        DevConsentDecision::Approved { .. }
    ));
}

#[tokio::test]
async fn ext_host_manager_rejects_spawn_when_bundle_sha256_fails_consent_store() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ExtensionStorageLayout::under(tmp.path());
    let store = Arc::new(ConsentStore::new(layout));

    let src = tmp.path().join("src");
    let perms = ExtensionPermissions {
        library_read: true,
        ..Default::default()
    };
    let manifest = write_ext_dir(&src, "community.guarded", "1.0.0", &perms, "/* good */");
    store.install_with_consent(&src).unwrap();

    let mgr = ExtHostManager::with_config(ExtHostConfig::default());
    mgr.set_consent_store(store);
    // Register tampered source bytes; spawn must fail BEFORE launching any binary.
    mgr.register_extension("default", manifest, "/* tampered */".into());

    let err = mgr
        .invoke_hook_for_slot(
            &WorkerKey::default_slot("community.guarded"),
            "metadata.resolve",
            json!({}),
            None,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("SHA-256 mismatch"),
        "expected SHA-256 rejection before spawn, got: {err:#}"
    );
    assert_eq!(mgr.active_worker_count(), 0);
}

#[test]
fn revoking_host_blocks_extension_sign_in_and_restoring_reallows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ExtensionStorageLayout::under(tmp.path());
    let store = Arc::new(ConsentStore::new(layout));

    let src = tmp.path().join("src-auth");
    let perms = ExtensionPermissions {
        store_adapter: true,
        hosts: vec![
            "https://auth.example.org".into(),
            "https://api.example.org".into(),
        ],
        ..Default::default()
    };
    let manifest = write_ext_dir(&src, "community.auth-ext", "1.0.0", &perms, "/* auth */");
    store.install_with_consent(&src).unwrap();

    let mgr = ExtHostManager::with_config(ExtHostConfig::default());
    mgr.set_consent_store(Arc::clone(&store));
    mgr.register_extension("default", manifest, "/* auth */".into());

    assert!(
        mgr.validate_extension_sign_in_url("community.auth-ext", "https://auth.example.org/login")
            .is_ok()
    );

    store
        .revoke_host("community.auth-ext", "https://auth.example.org")
        .unwrap();
    assert!(
        mgr.validate_extension_sign_in_url("community.auth-ext", "https://auth.example.org/login")
            .is_err()
    );

    store
        .restore_host("community.auth-ext", "https://auth.example.org")
        .unwrap();
    assert!(
        mgr.validate_extension_sign_in_url("community.auth-ext", "https://auth.example.org/login")
            .is_ok()
    );
}

#[test]
fn sign_in_validation_fails_closed_when_consent_grant_missing_or_corrupt() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = ExtensionStorageLayout::under(tmp.path());
    let store = Arc::new(ConsentStore::new(layout));

    let src = tmp.path().join("src-unapproved");
    let perms = ExtensionPermissions {
        store_adapter: true,
        hosts: vec!["https://auth.example.org".into()],
        ..Default::default()
    };
    let manifest = write_ext_dir(
        &src,
        "community.unapproved-auth",
        "1.0.0",
        &perms,
        "/* auth */",
    );

    let mgr = ExtHostManager::with_config(ExtHostConfig::default());
    mgr.set_consent_store(Arc::clone(&store));
    mgr.register_extension("default", manifest, "/* auth */".into());

    // Missing grants.json must fail closed rather than falling back to manifest hosts.
    let err = mgr
        .validate_extension_sign_in_url(
            "community.unapproved-auth",
            "https://auth.example.org/login",
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("no approved consent grant"),
        "expected missing-grant error, got: {err:#}"
    );

    // Corrupt grants.json must also fail closed.
    let grants_path = store.layout().grants_path("community.unapproved-auth");
    std::fs::create_dir_all(grants_path.parent().unwrap()).unwrap();
    std::fs::write(&grants_path, "{ not valid json").unwrap();
    let err = mgr
        .validate_extension_sign_in_url(
            "community.unapproved-auth",
            "https://auth.example.org/login",
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("read consent grant"),
        "expected read-grant error, got: {err:#}"
    );
}

#[test]
fn grant_failure_never_publishes_an_unapproved_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConsentStore::new(ExtensionStorageLayout::under(tmp.path()));
    let src = tmp.path().join("src");
    let id = "community.failure";
    write_ext_dir(&src, id, "1.0.0", &Default::default(), "const x=1;");
    let path = store.layout().grants_path(id);
    std::fs::create_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    std::fs::write(path.parent().unwrap(), b"occupied").unwrap();
    assert!(store.install_with_consent(&src).is_err());
    assert!(!store.layout().bundle_dir(id).exists());
}

#[test]
fn an_update_keeps_revoked_hosts_and_refuses_duplicate_initial_installs() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ConsentStore::new(ExtensionStorageLayout::under(tmp.path()));
    let src = tmp.path().join("src");
    let id = "community.persist";
    let host = "https://api.example.com";
    let permissions = ExtensionPermissions {
        hosts: vec![host.into()],
        ..Default::default()
    };
    write_ext_dir(&src, id, "1.0.0", &permissions, "const x=1;");
    store.install_with_consent(&src).unwrap();
    store.revoke_host(id, host).unwrap();
    write_ext_dir(&src, id, "2.0.0", &permissions, "const x=2;");
    store.stage_upgrade(&src).unwrap();
    let (_, _, grant) = store.verify_installed_before_spawn(id).unwrap();
    assert_eq!(grant.version, "2.0.0");
    assert!(grant.is_host_revoked(host));
    assert!(store.install_with_consent(&src).is_err());
}
