use super::*;
use irori_core::{AppSettings, EventBus, WineKind};

#[test]
fn launcher_kind_and_sign_in_conversions_round_trip() {
    assert_eq!(
        irori_ui::store_ports::launchers::XBOX_APP,
        irori_launchers::XBOX_APP
    );
    assert_eq!(
        LauncherKind::ALL.len(),
        irori_launchers::LauncherKind::ALL.len()
    );
    for kind in LauncherKind::ALL {
        let store_kind = to_store_kind(kind);
        assert_eq!(from_store_kind(store_kind), kind);
        assert_eq!(kind.id(), store_kind.id());
        assert_eq!(kind.display_name(), store_kind.display_name());
        assert_eq!(LauncherKind::from_id(kind.id()), Some(kind));
    }
    assert_eq!(
        from_sign_in(irori_launchers::LauncherSignIn::SignedIn),
        LauncherSignIn::SignedIn
    );
    assert_eq!(
        from_sign_in(irori_launchers::LauncherSignIn::SignedOut),
        LauncherSignIn::SignedOut
    );
    assert_eq!(
        from_sign_in(irori_launchers::LauncherSignIn::Unknown),
        LauncherSignIn::Unknown
    );
}

#[tokio::test]
async fn launchers_port_offline_status_adopt_wine_settings_and_forget() {
    let dir = tempfile::tempdir().unwrap();
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    let port = new(store);

    assert!(!port.has_xbox_account());
    assert!(port.xbox_friends_identity().is_none());
    assert!(port.xbox_friends(false).await.unwrap().is_none());
    assert_eq!(port.xbox_account_status().gamertag, None);
    assert_eq!(port.xbox_status().games, 0);
    assert!(port.known_launchers().is_empty());
    assert!(
        !port
            .default_prefix(LauncherKind::BattleNet)
            .as_os_str()
            .is_empty()
    );
    assert_eq!(port.statuses().len(), LauncherKind::ALL.len());
    assert!(port.wine_settings(LauncherKind::BattleNet).is_none());

    // Adopt a prefix containing a fake Battle.net executable, update wine settings, then forget.
    let prefix = dir.path().join("bnet-prefix");
    let bnet_exe = prefix.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
    std::fs::create_dir_all(bnet_exe.parent().unwrap()).unwrap();
    std::fs::write(&bnet_exe, b"MZ").unwrap();

    let wine = WineInstallation {
        bin: "/opt/proton/bin/wine".into(),
        name: "Test Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    if cfg!(windows) {
        // Windows discovers native launchers directly instead of adopting Wine prefixes.
        let err = port
            .adopt(LauncherKind::BattleNet, prefix.clone(), Some(wine.clone()))
            .await
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("Windows"),
            "expected Windows-specific error from adopt, got {err:#}"
        );
        return;
    }
    port.adopt(LauncherKind::BattleNet, prefix.clone(), Some(wine.clone()))
        .await
        .unwrap();
    assert_eq!(port.known_launchers(), vec![LauncherKind::BattleNet]);

    let statuses = port.statuses();
    let bnet = statuses
        .iter()
        .find(|s| s.launcher == LauncherKind::BattleNet)
        .expect("BattleNet status present");
    let setup = bnet.setup.as_ref().expect("setup persisted after adopt");
    assert_eq!(setup.prefix, prefix);
    assert_eq!(setup.wine.name, "Test Proton");

    let vars = vec![EnvVar {
        key: "DXVK_HUD".into(),
        value: "fps".into(),
    }];
    port.set_wine_settings(LauncherKind::BattleNet, wine.clone(), vars.clone())
        .await
        .unwrap();
    let (saved_wine, saved_vars) = port
        .wine_settings(LauncherKind::BattleNet)
        .expect("wine settings saved");
    assert_eq!(saved_wine.name, wine.name);
    assert_eq!(saved_vars, vars);

    port.forget(LauncherKind::BattleNet).await.unwrap();
    assert!(port.wine_settings(LauncherKind::BattleNet).is_none());
}
