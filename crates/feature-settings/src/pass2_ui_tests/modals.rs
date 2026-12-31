//! Migrated modal tests (`open_modal_shell` and `open_confirm_modal`):
//! - Clamped width on narrow (`960x600`) and Steam Deck (`1280x800`) viewports.
//! - Pinned footer visible outside scrollable area when body overflows.
//! - Clean close via `close_modal_button`, `window.defer`, and `Escape`.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _,
    Render, SharedString, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};
use irori_services_prefixes::storage::{
    Cleanup, CleanupItem, CleanupKind, DiskUsage, Drive, Holding, ItemNote, StorageReport,
};
use irori_ui::components::{
    CapsuleBtn, ModalBodyFn, ModalFooterFn, ModalShellSpec, PillTone, clamped_modal_width,
    close_modal_button, modal_footer, open_modal_shell,
};
use irori_ui::style::visible_size;

use super::{assert_bounds_in_viewport, draw_twice, open_at};
use crate::launch_programs::CapsuleBtnExt as _;
use crate::steam_launch_bar::open_close_steam_confirm_for_test;
use crate::storage::{StoragePanel, StorageTab};
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

struct BlankHost;

impl Render for BlankHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[gpui_kit::test]
fn open_confirm_modal_clamps_width_and_closes_on_escape_at_960x600_and_1280x800(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    for (w, h) in [(960., 600.), (1280., 800.)] {
        let (handle, _) = open_at(w, h, cx, |_, _| BlankHost);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let confirmed = Rc::new(Cell::new(0usize));
        let confirmed_cb = Rc::clone(&confirmed);

        vcx.update(|window, cx| {
            let rem = window.rem_size();
            let clamped = clamped_modal_width(28.0, window);
            let max_w = (visible_size(window).width - rem * 4.0).max(rem * 16.0);
            assert!(
                clamped <= max_w,
                "modal width {clamped:?} exceeded clamped limit {max_w:?} at {w}x{h}"
            );
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "pass2-confirm",
                    icon: IconName::Trash,
                    title: SharedString::new_static("Delete item"),
                    description: SharedString::new_static(
                        "This removes the temporary configuration entry.",
                    ),
                    confirm_label: SharedString::new_static("Delete"),
                    danger: true,
                },
                move |_, _| {
                    confirmed_cb.set(confirmed_cb.get() + 1);
                },
                window,
                cx,
            );
        });
        draw_twice(&mut vcx);
        assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));

        // Escape dismisses without invoking on_confirm.
        vcx.simulate_keystrokes("escape");
        draw_twice(&mut vcx);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(confirmed.get(), 0);
    }
}

#[gpui_kit::test]
fn open_modal_shell_pins_footer_below_tall_scroll_body_and_defers_close(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    for (w, h) in [(960., 600.), (1280., 800.)] {
        let (handle, _) = open_at(w, h, cx, |_, _| BlankHost);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let closed = Rc::new(Cell::new(0usize));
        let closed_cb = Rc::clone(&closed);
        let confirmed = Rc::new(Cell::new(0usize));
        let confirmed_cb = Rc::clone(&confirmed);

        vcx.update(|window, cx| {
            let spec = ModalShellSpec {
                icon: Some((IconName::Settings, PillTone::Primary)),
                scroll: Some((
                    ElementId::Name(SharedString::new_static("pass2-modal-scroll")),
                    30.0,
                )),
                on_close: Some(Rc::new(move |_, _| {
                    closed_cb.set(closed_cb.get() + 1);
                })),
                ..ModalShellSpec::new(SharedString::new_static("Wide settings modal"), 64.0)
            };
            let body: ModalBodyFn = Rc::new(|_, _| {
                div()
                    .debug_selector(|| "pass2-modal-tall-body".into())
                    .w_full()
                    .h(px(1400.))
                    .child("Tall overflowing content")
                    .into_any_element()
            });
            let footer: ModalFooterFn = Rc::new(move |_, cx| {
                let confirmed_cb = Rc::clone(&confirmed_cb);
                let ok_btn =
                    CapsuleBtn::primary("pass2-modal-ok", SharedString::new_static("Apply"))
                        .debug("pass2-modal-ok")
                        .on_press(move |_, window, cx| {
                            window.close_dialog(cx);
                            let cb = Rc::clone(&confirmed_cb);
                            window.defer(cx, move |_, _| cb.set(cb.get() + 1));
                        })
                        .into_any_element();
                modal_footer(
                    Some(SharedString::new_static("Footer stays pinned")),
                    vec![
                        close_modal_button(
                            "pass2-modal-cancel",
                            SharedString::new_static("Cancel"),
                        ),
                        ok_btn,
                    ],
                    cx,
                )
            });
            open_modal_shell(spec, body, Some(footer), window, cx);
        });
        draw_twice(&mut vcx);

        assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
        let cancel_bounds = vcx
            .debug_bounds("pass2-modal-cancel")
            .expect("cancel button missing");
        let ok_bounds = vcx
            .debug_bounds("pass2-modal-ok")
            .expect("ok button missing");
        assert_bounds_in_viewport("pass2-modal-cancel", cancel_bounds, w, h);
        assert_bounds_in_viewport("pass2-modal-ok", ok_bounds, w, h);

        // Clicking Cancel closes via Cancel action and fires deferred on_close.
        vcx.simulate_click(cancel_bounds.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(closed.get(), 1);
        assert_eq!(confirmed.get(), 0);
    }
}

#[gpui_kit::test]
fn storage_cleanup_modal_shell_pins_footer_with_many_items_at_960x600_and_1280x800(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    const GIB: u64 = 1024 * 1024 * 1024;
    for (w, h) in [(960., 600.), (1280., 800.)] {
        let (handle, panel) = open_at(w, h, cx, StoragePanel::new);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let items: Vec<CleanupItem> = (0..24)
            .map(|i| CleanupItem {
                path: format!("/tmp/irori-modal-test/item-{i}").into(),
                bytes: 1024 * 1024,
                note: ItemNote::ArtThumbnails,
            })
            .collect();
        let report = StorageReport {
            disks: vec![DiskUsage {
                drive: Drive {
                    name: String::new(),
                    mount: "/".into(),
                    total: 500 * GIB,
                    free: 250 * GIB,
                },
                games: Vec::new(),
                support: BTreeMap::from([(Holding::IroriData, 24 * 1024 * 1024)]),
            }],
            cleanups: vec![Cleanup {
                kind: CleanupKind::ArtCache,
                items,
            }],
        };
        vcx.update(|window, cx| {
            panel.update(cx, |p, cx| {
                p.set_report_for_test(report, cx);
                p.set_tab_for_test(StorageTab::Cleanup, cx);
                p.confirm_selected_from_header(window, cx);
            });
        });
        draw_twice(&mut vcx);
        assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));

        let cancel = vcx
            .debug_bounds("storage-cleanup-dialog-cancel")
            .expect("storage cleanup cancel missing");
        assert_bounds_in_viewport("storage-cleanup-dialog-cancel", cancel, w, h);

        // Escape dismisses cleanly.
        vcx.simulate_keystrokes("escape");
        draw_twice(&mut vcx);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    }
}

#[gpui_kit::test]
fn steam_close_confirm_modal_shell_renders_clamped_and_dismisses_at_960x600_and_1280x800(
    cx: &mut TestAppContext,
) {
    let _guard = crate::lock_test_settings();
    for (w, h) in [(960., 600.), (1280., 800.)] {
        let (handle, _) = open_at(w, h, cx, |_, _| BlankHost);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            open_close_steam_confirm_for_test(
                Some("MANGOHUD=1 gamemoderun %command%".into()),
                true,
                window,
                cx,
            );
        });
        draw_twice(&mut vcx);
        assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
        let cancel = vcx
            .debug_bounds("steam-close-cancel")
            .expect("steam-close-cancel missing");
        assert_bounds_in_viewport("steam-close-cancel", cancel, w, h);

        // Close via Cancel button.
        vcx.simulate_click(cancel.center(), Modifiers::default());
        draw_twice(&mut vcx);
        assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    }
}
