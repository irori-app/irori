use super::*;

#[test]
fn extension_builder_wraps_multi_account_and_keeps_single_account_unwrapped() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = Arc::new(irori_core::Paths::under(tmp.path()));
    let host_caps = Arc::new(irori_extensions::HostCapabilities::from_paths(&paths));
    let ext_host = Arc::new(irori_extensions::ExtHostManager::new());
    let make_ctx = |id: &str, multi: bool| {
        let manifest = irori_extensions::ExtensionManifest {
            commands: Vec::new(),
            events: Default::default(),
            options: None,
            manifest_version: 1,
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: irori_extensions::ExtensionPermissions {
                store_adapter: true,
                multi_account: multi,
                ..Default::default()
            },
        };
        irori_store_extension::ExtensionStoreContext::new(
            manifest,
            String::new(),
            tmp.path().join(id),
            Arc::clone(&ext_host),
            Arc::clone(&host_caps),
            Arc::clone(&paths),
            None,
        )
        .expect("valid context")
    };
    let app = Arc::new(irori_settings_schema::AppSettings::default());
    let mut b = StoreBuilder {
        stores: Vec::new(),
        bus: EventBus::new(),
        settings: Arc::new(move || Arc::clone(&app)),
    };
    b.stores.push(wrap_extension_store(
        make_ctx("mock.multi", true),
        b.bus.clone(),
        b.settings.clone(),
    ));
    b.stores.push(wrap_extension_store(
        make_ctx("mock.single", false),
        b.bus.clone(),
        b.settings.clone(),
    ));
    assert_eq!(b.stores.len(), 2);
    assert!(b.stores[0].can_add_account());
    assert!(b.stores[0].descriptor().capabilities.multi_account);
    assert!(!b.stores[1].can_add_account());
    assert!(!b.stores[1].descriptor().capabilities.multi_account);
    assert_eq!(ext_host.active_worker_count(), 0);
}
