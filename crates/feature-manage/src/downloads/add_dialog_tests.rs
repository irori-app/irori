use super::*;
use gpui_kit::{Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px, size};

#[test]
fn recognizes_http_https_and_magnet_links() {
    assert!(is_download_link_text("https://example.com/game.zip"));
    assert!(is_download_link_text(
        "  HTTP://files.example.org/demo.7z  "
    ));
    assert!(is_download_link_text(
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
    ));
    assert!(!is_download_link_text(""));
    assert!(!is_download_link_text("file:///etc/passwd"));
    assert!(!is_download_link_text("just some notes"));
    assert!(!is_download_link_text("https://a.test\nhttps://b.test"));
}

#[gpui_kit::test]
fn renders_direct_after_download_switches_and_copyable_aria2_command(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |m, cx| {
            std::sync::Arc::make_mut(&mut m.app)
                .web_downloads
                .bittorrent = true;
            cx.notify();
        });
    });

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, dialog) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                AddDownloadDialog::new(
                    Some(
                        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Demo"
                            .into(),
                    ),
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Inject a missing aria2c state with copyable command + terminal launcher.
    // Cancel background probes so async completions cannot shift layout before clicks.
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.aria2_check_task = None;
            d.free_space_task = None;
            d.checking_aria2 = false;
            d.aria2_status = Some(Aria2Status::Missing {
                can_auto_install: false,
                install_command: Some("sudo pacman -S aria2".into()),
                install_hint: "Install aria2c using your system package manager, then check again:"
                    .into(),
                can_open_terminal: true,
            });
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    // All 3 After download switches are directly visible in 3 side-by-side columns without More options.
    let extract_card = vcx
        .debug_bounds("add-opt-extract-card")
        .expect("extract card bounds");
    let trash_card = vcx
        .debug_bounds("add-opt-trash-card")
        .expect("trash card bounds");
    let lib_card = vcx
        .debug_bounds("add-opt-add-library-card")
        .expect("library card bounds");
    assert!(
        extract_card.right() <= trash_card.left() && trash_card.right() <= lib_card.left(),
        "3 option cards must sit side-by-side without overlap: {extract_card:?} {trash_card:?} {lib_card:?}"
    );
    assert!(vcx.debug_bounds("add-aria2-cmd-box").is_some());
    assert!(vcx.debug_bounds("add-aria2-copy").is_some());
    assert!(vcx.debug_bounds("add-aria2-open-terminal").is_some());

    // Clicking either the Switch or the surrounding card toggles cleanly ONCE (no double-toggle).
    let before_extract = vcx.read(|cx| dialog.read(cx).auto_extract);
    let switch_bounds = vcx
        .debug_bounds("add-opt-extract")
        .expect("extract switch bounds");
    vcx.simulate_click(switch_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| dialog.read(cx).auto_extract),
        !before_extract,
        "clicking switch directly must toggle once"
    );
    vcx.simulate_click(
        gpui_kit::point(extract_card.left() + px(12.), extract_card.center().y),
        gpui_kit::Modifiers::default(),
    );
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| dialog.read(cx).auto_extract),
        before_extract,
        "clicking card label must also toggle once"
    );

    // Clicking Copy writes ONLY the raw shell command to the clipboard and flips copied feedback.
    let copy_bounds = vcx
        .debug_bounds("add-aria2-copy")
        .expect("copy button bounds");
    vcx.simulate_click(copy_bounds.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    let copied_text = vcx.read(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied_text.as_deref(), Some("sudo pacman -S aria2"));
    assert!(vcx.read(|cx| dialog.read(cx).aria2_copied));

    // Inside Flatpak (`can_open_terminal: false`), Open in terminal is hidden.
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.aria2_status = Some(Aria2Status::Missing {
                can_auto_install: false,
                install_command: Some("brew install aria2".into()),
                install_hint: "Install aria2 with Homebrew.".into(),
                can_open_terminal: false,
            });
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("add-aria2-cmd-box").is_some());
    assert!(vcx.debug_bounds("add-aria2-open-terminal").is_none());
}

#[gpui_kit::test]
fn disk_bar_spans_full_width_of_save_to_card(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, dialog) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| AddDownloadDialog::new(None, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.free_space_task = None;
            d.free_space = Some(1_200_000_000_000);
            d.total_space = Some(2_000_000_000_000);
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    let card = vcx
        .debug_bounds("add-save-to-card")
        .expect("save-to card bounds");
    let bar = vcx
        .debug_bounds("add-download-disk-bar")
        .expect("disk bar bounds");
    let change_btn = vcx
        .debug_bounds("add-change-folder")
        .expect("change folder button bounds");

    assert!(
        bar.size.width > card.size.width * 0.85,
        "disk bar should span the save-to card width: bar={bar:?} card={card:?}"
    );
    assert!(
        (bar.right() - change_btn.right()).abs() <= px(2.),
        "disk bar right edge should align with Change button: bar={bar:?} button={change_btn:?}"
    );
}

#[gpui_kit::test]
fn magnet_shows_two_choice_tiles_unconfigured_and_cloud_route_when_debrid_ready(
    cx: &mut TestAppContext,
) {
    crate::ui_tests::setup(cx);
    cx.update(|cx| {
        let settings = models(cx).settings.clone();
        settings.update(cx, |m, cx| {
            let web = &mut std::sync::Arc::make_mut(&mut m.app).web_downloads;
            web.bittorrent = false;
            web.debrid_provider = DebridProvider::Off;
            cx.notify();
        });
    });

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1200.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, dialog) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                AddDownloadDialog::new(
                    Some(
                        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Hades+II"
                            .into(),
                    ),
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Unconfigured: both choice tiles render and submit is blocked.
    assert!(vcx.debug_bounds("add-bt-choice-tiles").is_some());
    assert!(vcx.debug_bounds("add-bt-setup-debrid").is_some());
    assert!(vcx.debug_bounds("add-bt-enable").is_some());
    assert!(!vcx.read(|cx| dialog.read(cx).can_submit(cx)));

    // Simulate a configured cloud debrid provider (no local P2P, no aria2c required).
    vcx.update(|window, cx| {
        dialog.update(cx, |d, cx| {
            d.active_debrid = Some(DebridProvider::RealDebrid);
            d.selected_transport = WebDownloadTransport::Debrid(DebridProvider::RealDebrid);
            d.aria2_status = None;
            cx.notify();
        });
        window.refresh();
        let _ = window.draw(cx);
    });

    assert!(vcx.debug_bounds("add-debrid-route-card").is_some());
    assert!(vcx.debug_bounds("add-route-switcher").is_some());
    assert!(vcx.debug_bounds("add-bt-choice-tiles").is_none());
    assert!(
        vcx.read(|cx| dialog.read(cx).can_submit(cx)),
        "magnet with configured debrid must be submittable without aria2c or local P2P"
    );

    // Switching to Local P2P disables submit when local P2P is off.
    let local_btn = vcx
        .debug_bounds("add-route-local")
        .expect("local route toggle bounds");
    vcx.simulate_click(local_btn.center(), gpui_kit::Modifiers::default());
    vcx.run_until_parked();
    assert!(!vcx.read(|cx| dialog.read(cx).using_debrid()));
    assert!(!vcx.read(|cx| dialog.read(cx).can_submit(cx)));
}
