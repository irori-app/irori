use super::*;
use crate::ui_tests::{open_root_window, setup};
use gpui_kit::{TestAppContext, VisualTestContext};

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let b = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(b.center(), Default::default());
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn cheats_gecko_opens_on_demand_and_filters_keep_hardcore_visible(cx: &mut TestAppContext) {
    setup(cx);
    let (mut vcx, panel) = open_root_window(cx, 1440., 1000., |w, cx| {
        let mut p = EmuCheatsPanel::new(
            GameId::new(irori_core::Runner::Emulation, "cheat-ui"),
            w,
            cx,
        );
        p.load = LoadState::Ready(CheatListResult {
            engine_id: "dolphin".into(),
            serial: Some("GIRA01".into()),
            config_path: None,
            can_update_official: false,
            can_add_custom_gecko: true,
            entries: [
                (CheatCategory::Fps60, RaCompatibility::Compatible),
                (CheatCategory::Widescreen, RaCompatibility::Unknown),
                (CheatCategory::Patch, RaCompatibility::DisablesHardcore),
                (CheatCategory::Cheat, RaCompatibility::DisablesHardcore),
            ]
            .into_iter()
            .enumerate()
            .map(|(ix, (category, ra_compat))| CheatEntry {
                id: ix.to_string(),
                name: format!("Adjustment {ix}"),
                group: None,
                category,
                enabled: ix < 3,
                ra_compat,
            })
            .collect(),
        });
        p
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("cheats-add-gecko").is_none(),
        "Gecko should not expose its form until requested"
    );
    for (button, filter) in [
        ("cheats-tab-fps", CheatFilter::Fps60),
        ("cheats-tab-wide", CheatFilter::Widescreen),
        ("cheats-tab-patch", CheatFilter::Patch),
        ("cheats-tab-cheat", CheatFilter::Cheat),
        ("cheats-tab-all", CheatFilter::All),
    ] {
        click(&mut vcx, button);
        assert_eq!(vcx.read(|cx| panel.read(cx).filter), filter);
        assert!(vcx.debug_bounds("cheats-disable-conflicts").is_some());
    }
    click(&mut vcx, "cheats-show-gecko");
    assert!(vcx.debug_bounds("cheats-add-gecko").is_some());
    click(&mut vcx, "cheats-add-gecko");
    assert!(vcx.debug_bounds("cheats-gecko-error").is_some());
    assert!(vcx.read(|cx| panel.read(cx).gecko_error == Some(t("settings.cheats.gecko_invalid"))));
    vcx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.gecko_name.update(cx, |state, cx| {
                state.set_value("$Adjustment 0".to_owned(), window, cx)
            });
            panel.gecko_code.update(cx, |state, cx| {
                state.set_value("00000000 00000000".to_owned(), window, cx)
            });
        })
    });
    vcx.run_until_parked();
    click(&mut vcx, "cheats-add-gecko");
    assert!(
        vcx.read(|cx| panel.read(cx).gecko_error == Some(t("settings.cheats.gecko_duplicate")))
    );
    assert!(!vcx.read(|cx| panel.read(cx).adding_gecko));
    click(&mut vcx, "cheats-cancel-gecko");
    assert!(vcx.debug_bounds("cheats-add-gecko").is_none());
}
