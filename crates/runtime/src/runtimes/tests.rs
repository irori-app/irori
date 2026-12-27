use super::*;

#[test]
fn runtimes_come_from_known_https_hosts() {
    assert!(is_trusted_url(
        "https://github.com/Open-Wine-Components/umu/x.tar.gz"
    ));
    assert!(!is_trusted_url("http://github.com/x"));
    assert!(!is_trusted_url("https://github.com.evil.org/x"));
    assert!(!is_trusted_url("https://evil.org/github.com/x"));
}

#[test]
fn runtime_names() {
    assert_eq!(steam_runtime_protonpath("sniper"), "umu-sniper");
    assert_eq!(steam_runtime_protonpath("umu-soldier"), "umu-soldier");
    assert_eq!(RuntimeName::EacRuntime.id(), "eac_runtime");
}

#[test]
fn parses_runtime_list() {
    let json = r#"[{"id":1,"name":"umu","created_at":"2024-01-14T19:38:26.671443Z","architecture":"x86_64","url":"https://x/umu.tar.xz"},{"name":"other"}]"#;
    let list: Vec<Runtime> = serde_json::from_str(json).unwrap();
    assert_eq!(list[0].url.as_deref(), Some("https://x/umu.tar.xz"));
    assert_eq!(list[1].created_at, "");
}

#[test]
fn umu_support_rules() {
    let mut gs = GameSettings::default();
    gs.wine_version.kind = WineKind::Proton;
    assert_eq!(is_umu_supported(&gs, false), cfg!(target_os = "linux"));
    gs.disable_umu = true;
    assert!(!is_umu_supported(&gs, false));
    gs.disable_umu = false;
    gs.wine_version.kind = WineKind::Wine;
    assert!(!is_umu_supported(&gs, false));
}

#[tokio::test]
async fn skips_network_when_no_managed_runtime_is_installed() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let default_umu = tmp.path().join("umu/umu_run.py");
    let installed =
        installed_managed_runtimes(&default_umu, &default_umu, |n| tmp.path().join(n.id()));
    assert!(installed.is_empty());

    let called = AtomicBool::new(false);
    let updates = check_updates_with(installed, || {
        called.store(true, Ordering::SeqCst);
        async { anyhow::bail!("network must not be called") }
    })
    .await
    .unwrap();
    assert!(updates.is_empty());
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn skips_network_when_only_system_or_heroic_umu_exists() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let default_umu = tmp.path().join("umu/umu_run.py");
    // Even if a stale `current_version` sits under Irori's umu dir, a
    // system or Heroic `umu` takes precedence and is left to its owner.
    std::fs::create_dir_all(tmp.path().join("umu")).unwrap();
    std::fs::write(tmp.path().join("umu/current_version"), "2025-01-01").unwrap();

    for external_umu in [
        PathBuf::from("/usr/bin/umu-run"),
        tmp.path().join("heroic/tools/runtimes/umu/umu_run.py"),
    ] {
        let installed =
            installed_managed_runtimes(&external_umu, &default_umu, |n| tmp.path().join(n.id()));
        assert!(installed.is_empty(), "{external_umu:?}");

        let called = AtomicBool::new(false);
        let updates = check_updates_with(installed, || {
            called.store(true, Ordering::SeqCst);
            async { anyhow::bail!("network must not be called") }
        })
        .await
        .unwrap();
        assert!(updates.is_empty());
        assert!(!called.load(Ordering::SeqCst));
    }
}

#[tokio::test]
async fn checks_updates_when_managed_runtime_is_installed() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let default_umu = tmp.path().join("umu/umu_run.py");
    std::fs::create_dir_all(tmp.path().join("eac_runtime")).unwrap();
    std::fs::write(
        tmp.path().join("eac_runtime/current_version"),
        "2025-01-01T00:00:00Z",
    )
    .unwrap();

    let installed =
        installed_managed_runtimes(&default_umu, &default_umu, |n| tmp.path().join(n.id()));
    assert_eq!(
        installed,
        vec![(RuntimeName::EacRuntime, "2025-01-01T00:00:00Z".to_string())]
    );

    let calls = AtomicUsize::new(0);
    let updates = check_updates_with(installed, || {
        calls.fetch_add(1, Ordering::SeqCst);
        async {
            Ok(vec![Runtime {
                name: "eac_runtime".to_string(),
                created_at: "2026-02-01T00:00:00Z".to_string(),
                url: Some("https://lutris.net/files/eac.tar.xz".to_string()),
            }])
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        updates,
        vec![(
            RuntimeName::EacRuntime,
            "2025-01-01T00:00:00Z".to_string(),
            "2026-02-01T00:00:00Z".to_string(),
        )]
    );
}

#[test]
fn resolve_umu_prefers_system_then_irori_then_heroic() {
    let tmp = tempfile::tempdir().unwrap();
    let own = tmp.path().join("irori/tools/runtimes/umu/umu_run.py");
    let heroic_tools = tmp.path().join("heroic/tools");
    let heroic_umu = heroic_tools.join("runtimes/umu/umu_run.py");
    let system = PathBuf::from("/usr/bin/umu-run");

    // Nothing installed yet.
    assert_eq!(resolve_umu_from(None, &own, Some(&heroic_tools)), None);

    // Heroic-managed copy is picked when neither system nor Irori exists.
    std::fs::create_dir_all(heroic_umu.parent().unwrap()).unwrap();
    std::fs::write(&heroic_umu, b"").unwrap();
    assert_eq!(
        resolve_umu_from(None, &own, Some(&heroic_tools)),
        Some(ResolvedUmu {
            path: heroic_umu.clone(),
            manager: UmuManager::Heroic,
        })
    );

    // Irori-managed copy wins over Heroic.
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, b"").unwrap();
    assert_eq!(
        resolve_umu_from(None, &own, Some(&heroic_tools)),
        Some(ResolvedUmu {
            path: own.clone(),
            manager: UmuManager::Irori,
        })
    );

    // System PATH wins over both launcher-managed copies.
    assert_eq!(
        resolve_umu_from(Some(system.clone()), &own, Some(&heroic_tools)),
        Some(ResolvedUmu {
            path: system,
            manager: UmuManager::System,
        })
    );
}
