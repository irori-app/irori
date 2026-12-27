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
    let on = manifest(true);
    let line = wanted_line(Some("-novid"), Some(&on), &[])
        .unwrap()
        .unwrap();
    assert_eq!(
        line,
        "WINEDLLOVERRIDES='dxgi=n,b;d3dcompiler_47=n,b' %command% -novid"
    );
    assert_eq!(wanted_line(Some(&line), Some(&on), &[]), None);
    // Turned off: the overrides leave, the rest of the line stays.
    assert_eq!(
        wanted_line(Some(&line), Some(&manifest(false)), &[]),
        Some(Some("-novid".to_string()))
    );
    // Removed: the remembered DLLs leave; an empty line clears it.
    let removed = vec!["dxgi".to_string(), "d3dcompiler_47".to_string()];
    let only = "WINEDLLOVERRIDES='dxgi=n,b;d3dcompiler_47=n,b' %command%";
    assert_eq!(wanted_line(Some(only), None, &removed), Some(None));
    assert_eq!(wanted_line(None, None, &[]), None);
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
