use super::*;
use crate::registry::steam_commands::Command::Log;
use irori_services::steam_launch_compose::SteamLaunchComposition;

#[test]
fn saving_changes_only_what_differs() {
    assert_eq!(change(Some("-novid"), " -novid "), None);
    assert_eq!(change(None, "   "), None);
    assert_eq!(change(Some("-novid"), ""), Some(None));
    assert_eq!(
        change(None, "%command% -x"),
        Some(Some("%command% -x".to_string()))
    );
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn steam_launch_commands_click_preview_cancel_and_native_filter(cx: &mut gpui_kit::TestAppContext) {
    use crate::form::{FormTarget, SettingsForm};
    use crate::registry::FieldSection;
    use gpui_kit::{VisualTestContext, px, size};
    use irori_core::Runner;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let config = root.join("userdata/1234/config/localconfig.vdf");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let fixture = r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" { "620" { "LaunchOptions" "-novid" } } } } } }"#;
    std::fs::write(&config, fixture).unwrap();
    let (handle, form) = crate::ui_tests::open(cx, move |w, cx| {
        let b = backend(cx);
        let settings = b.settings.clone();
        let store = crate::stores::test_steam_port(irori_steam::SteamStore::with_layout(
            b.bus.clone(),
            Arc::new(move || settings.app()),
            root.clone(),
            &root.join("irori"),
            irori_steam_api::Endpoints::default(),
        ));
        crate::stores::install_store_handles(Some(store), cx);
        let id = GameId::new(Runner::Steam, "620");
        let mut form = SettingsForm::new(FormTarget::Game(id), w, cx);
        form.set_sections(vec![FieldSection::Launch], cx);
        form
    });
    let panel = cx.update(|cx| form.read(cx).steam_launch_panel().unwrap());
    for _ in 0..200 {
        cx.run_until_parked();
        if cx.update(|cx| panel.read(cx).state_for_test().is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(960.), px(1600.)));
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            assert_eq!(p.current(), Some("-novid"));
            p.extras.is_proton_build = false;
            p.toggle_picker(w, cx);
        });
        w.refresh();
        w.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("PROTON_LOG").is_none());
    assert!(vcx.debug_bounds("useGameMode").is_some());
    vcx.update(|w, cx| {
        panel.update(cx, |p, cx| {
            p.extras.is_proton_build = true;
            cx.notify();
        });
        w.refresh();
        w.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    let switch = vcx.debug_bounds("PROTON_LOG").unwrap();
    assert!(switch.right() <= px(960.));
    vcx.simulate_click(switch.center(), Default::default());
    vcx.run_until_parked();
    vcx.read(|cx| {
        let p = panel.read(cx);
        assert_eq!(
            p.picker.draft.as_deref(),
            Some("PROTON_LOG=1 %command% -novid")
        );
        assert_eq!(p.current(), Some("-novid"));
    });
    let cancel = vcx.debug_bounds("steam-commands-cancel").unwrap();
    vcx.simulate_click(cancel.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.read(|cx| panel.read(cx).picker.draft.is_none()));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), fixture);

    let switch = vcx.debug_bounds("PROTON_LOG").unwrap();
    vcx.simulate_click(switch.center(), Default::default());
    vcx.run_until_parked();
    let save = vcx.debug_bounds("steam-launch-apply-irori").unwrap();
    vcx.simulate_click(save.center(), Default::default());
    let expected = "PROTON_LOG=1 %command% -novid";
    for _ in 0..200 {
        vcx.run_until_parked();
        if vcx.read(|cx| panel.read(cx).current() == Some(expected)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(vcx.read(|cx| panel.read(cx).picker.draft.is_none()));
    assert!(std::fs::read_to_string(config).unwrap().contains(expected));
}

#[test]
fn raw_preview_preserves_steam_only_wrappers_until_managed_settings_are_changed() {
    let original = "VAR='x y' gamescope -f -- gamemoderun %command% -novid";
    let draft = Log.edit_variable(original, true).unwrap();
    let preview = SteamPreview::new(
        Some(original),
        Some(&draft),
        false,
        &Default::default(),
        || panic!("should not replace wrappers"),
    );
    assert_eq!(preview.merged.as_deref(), Some(draft.as_str()));
    assert_eq!(preview.saved.as_deref(), Some(original));
    let cleared = SteamPreview::new(
        Some("PROTON_LOG=1 %command%"),
        Some(""),
        false,
        &Default::default(),
        SteamLaunchComposition::default,
    );
    assert_eq!(cleared.merged, None);
}

#[test]
fn compose_manual_and_managed_settings_together_without_duplicates() {
    let raw = Log.edit_variable("-novid", true).unwrap();
    let preview = SteamPreview::new(
        Some("-novid"),
        Some(&raw),
        true,
        &Default::default(),
        || {
            let mut c = SteamLaunchComposition::default();
            c.wrappers.push("gamemoderun".into());
            c
        },
    );
    assert_eq!(
        preview.merged.as_deref(),
        Some("PROTON_LOG=1 gamemoderun %command% -novid")
    );
}
