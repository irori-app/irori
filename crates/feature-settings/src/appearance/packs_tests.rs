//! Offline GPUI tests for embedding `packs_settings_panel` inside `Settings > Appearance`.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, WindowOptions, div, px, size,
};
use irori_ui::hooks::{AddonsHooks, Hooks};

use crate::view::{SettingsSection, SettingsView};

struct StubPacksPanel;

impl Render for StubPacksPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("stub-packs-panel-inner")
            .debug_selector(|| "stub-packs-panel-inner".into())
            .w_full()
            .h(gpui_kit::rems(4.))
    }
}

#[test]
fn packs_route_aliases_resolve_to_appearance() {
    assert_eq!(
        SettingsSection::from_id("packs"),
        SettingsSection::Appearance
    );
    assert_eq!(
        SettingsSection::from_id("appearance/packs"),
        SettingsSection::Appearance
    );
    assert_eq!(SettingsSection::from_id("addons"), SettingsSection::Addons);
}

fn setup_settings(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::ui_tests::test_backend();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
    });
}

#[gpui_kit::test]
fn appearance_embeds_packs_panel_in_wide_and_compact_layouts(cx: &mut TestAppContext) {
    setup_settings(cx);
    cx.update(|cx| {
        irori_ui::hooks::install(
            Hooks {
                addons: AddonsHooks {
                    packs_settings_panel: Some(Arc::new(|_, cx| cx.new(|_| StubPacksPanel).into())),
                    ..AddonsHooks::default()
                },
                ..Hooks::default()
            },
            cx,
        );
    });

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| SettingsView::new("appearance".into(), window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);

    // Wide 2-column split (>= 80 rem).
    vcx.simulate_resize(size(px(1600.), px(900.)));
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("settings-appearance-packs-panel")
            .is_some(),
        "Packs panel wrapper renders in wide 2-column Appearance split"
    );
    assert!(
        vcx.debug_bounds("stub-packs-panel-inner").is_some(),
        "Embedded packs panel view renders in wide split"
    );

    // Compact 1-column layout (narrow window < 80 rem).
    vcx.simulate_resize(size(px(960.), px(640.)));
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("settings-appearance-packs-panel")
            .is_some(),
        "Packs panel wrapper renders in narrow 1-column Appearance layout"
    );
    assert!(
        vcx.debug_bounds("stub-packs-panel-inner").is_some(),
        "Embedded packs panel view renders in narrow 1-column layout"
    );
}

#[gpui_kit::test]
fn appearance_omits_packs_panel_when_addons_hook_absent(cx: &mut TestAppContext) {
    setup_settings(cx);
    cx.update(|cx| {
        irori_ui::hooks::install(Hooks::default(), cx);
    });

    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| SettingsView::new("appearance".into(), window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.simulate_resize(size(px(1600.), px(900.)));
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("settings-appearance-packs-panel")
            .is_none(),
        "Packs panel wrapper is omitted when AddonsHooks::packs_settings_panel is unset"
    );
}
