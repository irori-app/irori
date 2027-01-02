use super::*;

fn manifest(enabled: bool) -> Manifest {
    serde_json::from_value(serde_json::json!({
        "version": "6.8.0", "exe": "/g/Game.exe", "machine": "x64", "api": "dxgi",
        "dll": "dxgi.dll", "dir": "/g", "enabled": enabled, "complete": true,
        "overrides": ["dxgi", "d3dcompiler_47"], "files": []
    }))
    .unwrap()
}

#[test]
fn steams_line_follows_reshade() {
    use irori_services::steam_launch_compose::{
        SteamLaunchComposition, SteamProposal, propose_steam_line,
    };
    use irori_settings_schema::steam_sync::{LaunchOptionsState, LaunchRecord};
    let on = manifest(true);
    let mut comp = SteamLaunchComposition::default();
    comp.dll_overrides = on.overrides;
    comp.command = Some("WINEDLLOVERRIDES".into());
    for original in [Some("-novid".to_string()), None] {
        let mut state = LaunchOptionsState {
            line: original.clone(),
            ..Default::default()
        };
        let SteamProposal::Apply(Some(line)) =
            propose_steam_line(&state, &comp, &Default::default())
        else {
            panic!("expected ReShade options")
        };
        assert!(line.contains("dxgi=n,b;d3dcompiler_47=n,b"));
        state.line = Some(line);
        state.record = Some(LaunchRecord {
            version: 1,
            original: original.clone(),
            applied: state.line.clone(),
        });
        assert_eq!(
            propose_steam_line(&state, &comp, &Default::default()),
            SteamProposal::Current
        );
        assert_eq!(
            propose_steam_line(&state, &Default::default(), &Default::default()),
            SteamProposal::Apply(original)
        );
    }
}

#[test]
fn ask_to_disable_both_only_for_a_complete_active_addon() {
    let mut status = ReshadeStatus::default();
    assert!(!disable_addon(&status));
    for (enabled, complete, requires_confirm) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let mut addon = manifest(enabled);
        addon.kind = GraphicsMod::Renodx;
        addon.complete = complete;
        status.renodx = Some(addon);
        assert_eq!(disable_addon(&status), requires_confirm);
    }
}
