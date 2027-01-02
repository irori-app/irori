//! Route-level visibility and disclosure regressions for Wine compatibility.
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};
use irori_core::{GameId, Runner};

use super::{FormTarget, SettingsForm};
use crate::registry::FieldSection;
use crate::ui_tests::open;

fn draw(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let button = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is visible"));
    vcx.simulate_click(button.center(), Modifiers::none());
    draw(vcx);
}

#[gpui_kit::test]
fn compatibility_separates_graphics_from_wine_libraries_without_changing_defaults(
    cx: &mut TestAppContext,
) {
    let (handle, view) = open(cx, |w, cx| SettingsForm::new(FormTarget::Defaults, w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        view.update(cx, |form, cx| {
            form.set_sections(vec![FieldSection::Wine], cx);
        })
    });
    draw(&mut vcx);
    let defaults = vcx.read(|cx| irori_ui::backend(cx).settings.app().game.clone());
    assert!(vcx.debug_bounds("row-defaults-prefix-mode").is_some());
    let graphics = vcx.debug_bounds("wine-graphics").expect("graphics group");
    let sync = vcx
        .debug_bounds("wine-sync")
        .expect("synchronization group");
    assert!(graphics.origin.y < sync.origin.y);
    assert!(vcx.debug_bounds("row-autoInstallDxvk").is_none());
    click(&mut vcx, "wine-libraries");
    assert!(vcx.debug_bounds("row-autoInstallDxvk").is_some());
    assert!(vcx.debug_bounds("row-autoInstallVkd3d").is_some());
    click(&mut vcx, "wine-libraries");
    assert!(vcx.debug_bounds("row-autoInstallDxvk").is_none());
    vcx.read(|cx| {
        let current = irori_ui::backend(cx).settings.app();
        assert_eq!(
            serde_json::to_value(&current.game).unwrap(),
            serde_json::to_value(&defaults).unwrap()
        );
    });
}

#[gpui_kit::test]
fn compatibility_exposes_prefix_backups_and_keeps_stop_under_maintenance(cx: &mut TestAppContext) {
    let target = FormTarget::Game(GameId::new(Runner::Gog, "wine-compat-tools-test"));
    let (handle, view) = open(cx, |w, cx| SettingsForm::new(target, w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        view.update(cx, |form, cx| {
            form.prefix_actions = true;
            form.set_sections(vec![FieldSection::Wine], cx);
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("row-winePrefix").is_some());
    assert!(vcx.debug_bounds("prefix-backups-shortcut").is_some());
    assert!(vcx.debug_bounds("prefix-stop").is_none());
    click(&mut vcx, "prefix-advanced");
    assert!(vcx.debug_bounds("prefix-stop").is_some());
    click(&mut vcx, "prefix-advanced");
    assert!(vcx.debug_bounds("prefix-stop").is_none());
}

#[gpui_kit::test]
fn compatibility_shows_ddraw_override_priority_without_leaking_other_values(
    cx: &mut TestAppContext,
) {
    let target = FormTarget::Game(GameId::new(Runner::Gog, "wine-compat-ddraw-test"));
    let (handle, view) = open(cx, |w, cx| SettingsForm::new(target, w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        view.update(cx, |form, cx| {
            form.set_sections(vec![FieldSection::Wine], cx);
            let path = "iroriCncDdraw";
            form.write_for_test(path, true.into(), w, cx);
            assert!(form.help_for_test(path).contains("ddraw=n,b"));
            form.write_for_test(
                "enviromentOptions",
                serde_json::json!([
                    {"key":"WineDllOverrides","value":"sensitive=n;DDRAW.DLL,wined3d=b"}
                ]),
                w,
                cx,
            );
            assert_eq!(
                form.help_for_test(path).as_ref(),
                "WINEDLLOVERRIDES · ddraw"
            );
            form.write_for_test(
                "iroriDllOverrides",
                serde_json::json!([
                    {"dll":"DDraw.dll","mode":"b,n"}
                ]),
                w,
                cx,
            );
            assert!(form.help_for_test(path).ends_with("ddraw=b,n"));

            // When disabled, supported classics show the concise compatibility
            // hint while unsupported games stay quiet.
            form.write_for_test(path, false.into(), w, cx);
            assert!(form.help_for_test(path).is_empty());
            form.cnc_ddraw_supported = true;
            assert_eq!(
                form.help_for_test(path),
                irori_ui::i18n::t("settings.field.cnc_ddraw.supported_hint")
            );
            // Enabling again restores the override priority help.
            form.write_for_test(path, true.into(), w, cx);
            assert!(form.help_for_test(path).ends_with("ddraw=b,n"));
        });
    });
}

#[gpui_kit::test]
fn compatibility_offline_keeps_saved_builds_and_hides_technical_errors(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| SettingsForm::new(FormTarget::Defaults, w, cx));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        view.update(cx, |form, cx| {
            for path in ["iroriDxvkVersion", "iroriVkd3dVersion"] {
                form.write_for_test(path, "test-1".into(), w, cx);
                form.record_tool_versions(
                    path,
                    Err(anyhow::anyhow!("could not reach release API")),
                );
                assert_eq!(
                    form.errors.get(path),
                    Some(&irori_ui::i18n::t("settings.tool_version.unavailable"))
                );
                let versions = form.tool_version_items(path);
                assert_eq!(versions[0].key.as_ref(), "");
                assert_eq!(versions[1].key.as_ref(), "test-1");
                form.record_tool_versions(path, Ok(vec!["test-1".into()]));
                assert!(!form.errors.contains_key(path));
                assert_eq!(form.tool_version_items(path).len(), 2);
            }
        });
    });
}
