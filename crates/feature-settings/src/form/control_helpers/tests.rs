use super::*;
use irori_core::WineKind;

fn build(kind: WineKind) -> WineInstallation {
    WineInstallation {
        bin: "/opt/runner/bin/wine".into(),
        name: "Test".into(),
        kind,
        ..Default::default()
    }
}

#[test]
fn hidden_for_wine_kind_hides_manual_dxvk_vkd3d_for_proton_and_proton_fields_for_wine() {
    let proton = build(WineKind::Proton);
    let wine = build(WineKind::Wine);
    let unset = WineInstallation::default();

    for path in [
        "autoInstallDxvk",
        "autoInstallVkd3d",
        "iroriDxvkVersion",
        "iroriVkd3dVersion",
        "preferSystemLibs",
    ] {
        let spec = registry::find(path).unwrap();
        assert!(hidden_for_wine_kind(spec, &proton), "{path}");
        assert!(!hidden_for_wine_kind(spec, &wine), "{path}");
        assert!(!hidden_for_wine_kind(spec, &unset), "{path}");
    }

    for path in ["disableUMU", "iroriProtonPreferSdl", "iroriDlssUpgrade"] {
        let spec = registry::find(path).unwrap();
        assert!(!hidden_for_wine_kind(spec, &proton), "{path}");
        assert!(hidden_for_wine_kind(spec, &wine), "{path}");
        assert!(!hidden_for_wine_kind(spec, &unset), "{path}");
    }

    // cnc-ddraw applies to both Wine and Proton prefixes.
    let cnc_ddraw = registry::find("iroriCncDdraw").unwrap();
    assert!(!hidden_for_wine_kind(cnc_ddraw, &proton));
    assert!(!hidden_for_wine_kind(cnc_ddraw, &wine));
    assert!(!hidden_for_wine_kind(cnc_ddraw, &unset));
}

#[test]
fn hidden_for_parent_off_hides_dlss_indicator_when_upgrade_is_off() {
    let off = serde_json::json!({ "iroriDlssUpgrade": false });
    let on = serde_json::json!({ "iroriDlssUpgrade": true });
    assert!(hidden_for_parent_off("iroriDlssIndicator", &off));
    assert!(!hidden_for_parent_off("iroriDlssIndicator", &on));
}

#[test]
fn hidden_for_saves_context_allows_saves_path_for_emulation_when_cloud_supported() {
    use irori_core::Runner;
    let saves_path = registry::find("savesPath").unwrap();
    assert!(!hidden_for_saves_context(
        saves_path,
        Runner::Emulation,
        true,
        false
    ));
    assert!(hidden_for_saves_context(
        saves_path,
        Runner::Emulation,
        false,
        false
    ));
    assert!(!hidden_for_saves_context(
        saves_path,
        Runner::Legendary,
        true,
        false
    ));
    assert!(hidden_for_saves_context(
        saves_path,
        Runner::Gog,
        true,
        false
    ));
}
