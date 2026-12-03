use irori_engines::Os;

use super::*;

fn built_in_manifest(id: &str) -> EngineManifest {
    let json = irori_engines::BUILT_IN
        .iter()
        .find(|(built_in_id, _)| *built_in_id == id)
        .map(|(_, json)| *json)
        .expect("built-in engine");
    EngineManifest::parse(json).expect("built-in manifest")
}

#[test]
fn every_catalog_system_has_a_bundled_logo() {
    for sys in systems::all() {
        assert!(
            SystemLogo::of(&sys.id, rems(8.), rems(4.)).is_some(),
            "missing bundled SVG logo for system {}",
            sys.id
        );
    }
}

#[test]
fn maker_filter_groups_all_catalog_makers() {
    assert!(MakerFilter::Sony.matches("Sony", false));
    assert!(!MakerFilter::Sony.matches("Nintendo", true));
    assert!(MakerFilter::PcAndArcade.matches("NEC", false));
    assert!(MakerFilter::PcAndArcade.matches("Various", false));
    assert!(MakerFilter::PcAndArcade.matches("id Software", false));
    assert!(!MakerFilter::PcAndArcade.matches("Microsoft", false));
    assert!(MakerFilter::Ready.matches("Sony", true));
    assert!(!MakerFilter::Ready.matches("Sony", false));
}

#[test]
fn can_install_engine_checks_host_and_flatpak() {
    let linux = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let dolphin = built_in_manifest("dolphin");
    assert!(!can_install_engine(&dolphin, linux, false));
    assert!(can_install_engine(&dolphin, linux, true));
    let ryujinx = built_in_manifest("ryujinx");
    assert!(!can_install_engine(&ryujinx, linux, false));
    assert!(can_install_engine(&ryujinx, linux, true));
}

#[test]
fn systems_attention_ignores_systems_without_games() {
    assert!(!system_needs_attention(0, false, true));
    assert!(!system_needs_attention(0, false, false));
    assert!(system_needs_attention(2, false, false));
    assert!(system_needs_attention(2, true, true));
    assert!(!system_needs_attention(2, true, false));
}
