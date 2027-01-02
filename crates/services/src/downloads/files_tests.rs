use irori_core::{ExtraFile, Runner};
use irori_extensions::{ExtensionGrant, ExtensionManifest, ExtensionPermissions, sha256_hex};

use crate::Backend;

#[test]
fn extension_extra_transfer_enforces_hosts_size_and_filename() {
    let dir = tempfile::tempdir().unwrap();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let runner = Runner::extension("community.extra").unwrap();
    let ext_id = runner.extension_id().unwrap();
    let perms = ExtensionPermissions {
        store_adapter: true,
        hosts: vec!["https://cdn.example.org".into()],
        ..Default::default()
    };
    let manifest = ExtensionManifest {
        commands: Vec::new(),
        options: None,
        manifest_version: 1,
        id: ext_id.to_owned(),
        name: "Extra".into(),
        version: "1.0.0".into(),
        api_version: "1".into(),
        entry: "index.js".into(),
        events: Default::default(),
        permissions: perms.clone(),
    };
    backend
        .ext_host
        .register_extension("main", manifest, String::new());

    let dest = dir.path().join("extras");
    let file = ExtraFile {
        id: "manual".into(),
        name: "Manual.pdf".into(),
        size: 1024,
        ..Default::default()
    };

    // Without an approved consent or dev session grant, transfer fails closed.
    assert!(
        backend
            .ext_host
            .prepare_extension_extra_download(
                ext_id,
                &dest,
                file.size,
                "https://cdn.example.org/manual.pdf",
                "Manual.pdf",
            )
            .is_err()
    );

    backend.ext_host.set_dev_session_grant(ExtensionGrant {
        ext_id: ext_id.to_owned(),
        version: "1.0.0".into(),
        bundle_sha256: sha256_hex(b""),
        catalog_zip_sha256: None,
        catalog_manifest_sha256: None,
        granted_permissions: perms,
        revoked_hosts: Vec::new(),
        granted_at_unix: 1,
    });

    let (_, safe_name) = backend
        .ext_host
        .prepare_extension_extra_download(
            ext_id,
            &dest,
            file.size,
            "https://cdn.example.org/manual.pdf",
            "../evil/Manual.pdf",
        )
        .unwrap();
    assert_eq!(safe_name, "Manual.pdf");

    // Ungranted host, non-HTTPS, and zero-size extras must fail closed.
    assert!(
        backend
            .ext_host
            .prepare_extension_extra_download(
                ext_id,
                &dest,
                file.size,
                "https://evil.example.net/a.bin",
                "a.bin",
            )
            .is_err()
    );
    assert!(
        backend
            .ext_host
            .prepare_extension_extra_download(
                ext_id,
                &dest,
                file.size,
                "http://127.0.0.1:6800/rpc",
                "a.bin",
            )
            .is_err()
    );
    assert!(
        backend
            .ext_host
            .prepare_extension_extra_download(
                ext_id,
                &dest,
                0,
                "https://cdn.example.org/manual.pdf",
                "m.pdf",
            )
            .is_err()
    );
}
