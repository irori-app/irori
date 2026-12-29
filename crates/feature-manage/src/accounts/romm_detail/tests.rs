use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollDelta, ScrollWheelEvent, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, div, point, px, rems, size,
};
use irori_ui::store_ports::emulation::RommPlatformConfig;

use super::RommDetailPanel;
use crate::common::card;

fn platforms(count: u64) -> Vec<RommPlatformConfig> {
    (0..count)
        .map(|ix| RommPlatformConfig {
            platform_id: ix,
            slug: format!("platform-{ix}"),
            name: format!("Platform {ix}"),
            rom_count: ix + 1,
            enabled: ix % 2 == 0,
            system_id: None,
            // Platform 1 has its own folder; the rest use the global one.
            download_folder: (ix == 1).then(|| "/games/platform-1".to_string()),
            auto_extract: false,
        })
        .collect()
}

/// The platforms card inside a scrolling pane, below another card, as the
/// Stores hub lays out the RomM detail canvas.
struct PlatformsCanvas {
    panel: Entity<RommDetailPanel>,
    platforms: Vec<RommPlatformConfig>,
}

impl Render for PlatformsCanvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let platforms_card = self.panel.update(cx, |panel, cx| {
            panel.render_platforms_card(&self.platforms, window, cx)
        });
        div().size_full().child(
            div()
                .id("detail-canvas")
                .size_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(rems(48.0))
                        .gap_4()
                        .pb_4()
                        .child(card(cx).h(rems(16.0)))
                        .child(platforms_card),
                ),
        )
    }
}

fn open_canvas(cx: &mut TestAppContext, platform_count: u64) -> VisualTestContext {
    crate::ui_tests::setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let panel = cx.new(|cx| RommDetailPanel::new(window, cx));
            cx.new(|_| PlatformsCanvas {
                panel,
                platforms: platforms(platform_count),
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    vcx
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.set_rem_size(px(18.));
        window.refresh();
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn long_platform_list_scrolls_to_its_last_platform(cx: &mut TestAppContext) {
    let mut vcx = open_canvas(cx, 34);
    for _ in 0..40 {
        let list = vcx
            .debug_bounds("romm-platforms-list")
            .expect("platform list rendered");
        vcx.simulate_event(ScrollWheelEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            ..Default::default()
        });
        draw(&mut vcx);
    }

    let list = vcx
        .debug_bounds("romm-platforms-list")
        .expect("platform list rendered");
    let last = vcx
        .debug_bounds("romm-platform-last")
        .expect("last platform rendered");
    assert!(
        list.size.height <= px(22. * 18.) + px(1.),
        "the list keeps its height cap: {list:?}"
    );
    assert!(
        last.bottom() <= list.bottom() + px(1.) && last.top() >= list.top(),
        "scrolling brings the last platform into the list: {last:?} vs {list:?}"
    );
}

#[gpui_kit::test]
fn short_platform_list_fits_its_rows(cx: &mut TestAppContext) {
    let mut vcx = open_canvas(cx, 3);
    let list = vcx
        .debug_bounds("romm-platforms-list")
        .expect("platform list rendered");
    let last = vcx
        .debug_bounds("romm-platform-last")
        .expect("last platform rendered");
    // No empty space below the last row: only the list's 1px border.
    assert!(
        (list.bottom() - last.bottom()).abs() <= px(2.),
        "the list ends at its last platform: {last:?} vs {list:?}"
    );
}

#[gpui_kit::test]
fn platform_options_expand_under_their_row_and_badge_marks_custom_folder(cx: &mut TestAppContext) {
    let mut vcx = open_canvas(cx, 3);
    assert!(vcx.debug_bounds("romm-platform-folder-badge-1").is_some());
    assert!(vcx.debug_bounds("romm-platform-folder-badge-0").is_none());
    assert!(vcx.debug_bounds("romm-platform-panel-0").is_none());

    let toggle = vcx
        .debug_bounds("romm-platform-options-0")
        .expect("options toggle rendered");
    vcx.simulate_click(toggle.center(), Default::default());
    draw(&mut vcx);

    let panel = vcx
        .debug_bounds("romm-platform-panel-0")
        .expect("options panel opens");
    let next_toggle = vcx
        .debug_bounds("romm-platform-options-1")
        .expect("next row still rendered");
    assert!(
        panel.top() >= toggle.bottom() && panel.bottom() <= next_toggle.top(),
        "the panel sits between its row and the next: {panel:?}"
    );

    vcx.simulate_click(toggle.center(), Default::default());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("romm-platform-panel-0").is_none());
}

#[gpui_kit::test]
fn save_sync_card_renders_when_enabled_with_pending_and_scope_warning(cx: &mut TestAppContext) {
    struct SaveSyncCanvas {
        panel: Entity<RommDetailPanel>,
    }

    impl Render for SaveSyncCanvas {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let app = irori_settings_schema::AppSettings {
                romm: true,
                romm_save_sync: true,
                romm_sync_states: true,
                ..irori_settings_schema::AppSettings::default()
            };
            let status = irori_ui::store_ports::emulation::RommStatusSnapshot {
                connected: true,
                device_id: Some("3f1c2b9e-8a4d-4c7e-9f21-6d0b5a7e1c34".into()),
                device_name: "Deck".into(),
                pending_save_uploads: 2,
                save_sync_scope_error: true,
                ..Default::default()
            };
            let card = self.panel.update(cx, |panel, cx| {
                panel.render_save_sync_card(&app, &status, cx)
            });
            div().size_full().child(card)
        }
    }

    crate::ui_tests::setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1024.), px(720.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let panel = cx.new(|cx| RommDetailPanel::new(window, cx));
            cx.new(|_| SaveSyncCanvas { panel })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    assert!(vcx.debug_bounds("romm-save-sync-card").is_some());
}
