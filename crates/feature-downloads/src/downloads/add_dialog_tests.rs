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

#[gpui_kit::test]
fn paste_and_file_drop_replace_source_without_submitting(cx: &mut TestAppContext) {
    use gpui_kit::{ExternalPaths, FileDropEvent, InputEvent as _, Modifiers};
    crate::ui_tests::setup(cx);
    let (handle, dialog) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AddDownloadDialog::new(None, window, cx))
        })
        .expect("window opens")
    });
    let mut view = VisualTestContext::from_window(handle, cx);
    view.simulate_resize(size(px(800.), px(600.)));
    view.run_until_parked();
    let url = "https://example.invalid/demo.zip";
    view.update(|w, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(url.into()));
        w.refresh();
        let _ = w.draw(cx);
    });
    let paste = view.debug_bounds("add-paste-link").expect("paste button");
    view.simulate_click(paste.center(), Modifiers::default());
    view.run_until_parked();
    view.read(|cx| {
        let d = dialog.read(cx);
        assert_eq!(d.input.read(cx).value().as_ref(), url);
        assert!(d.can_submit(cx) && !d.submitting);
    });
    let position = view
        .debug_bounds("add-save-to-card")
        .expect("destination")
        .center();
    for file in ["bad.txt", "example.TORRENT"] {
        let paths = ExternalPaths(vec![PathBuf::from(file)].into());
        view.update(|w, cx| {
            w.dispatch_event(
                FileDropEvent::Entered { position, paths }.to_platform_input(),
                cx,
            );
            let _ = w.draw(cx);
            w.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
        });
        view.run_until_parked();
        view.read(|cx| {
            let d = dialog.read(cx);
            assert!(!d.submitting);
            if file == "bad.txt" {
                assert!(d.error.is_some());
                assert_eq!(d.input.read(cx).value().as_ref(), url);
            } else {
                assert!(matches!(d.detected, Some(DownloadSource::LocalTorrent(_))));
                assert_eq!(d.input.read(cx).value().as_ref(), file);
            }
        });
    }
}

#[gpui_kit::test]
fn compact_download_dialog_keeps_footer_visible(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
        .expect("window")
    });
    let mut view = VisualTestContext::from_window(handle, cx);
    view.simulate_resize(size(px(800.), px(540.)));
    view.update(|w, cx| open_add_download_dialog(Some(String::new()), w, cx));
    for _ in 0..2 {
        view.run_until_parked();
        view.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    }
    let submit = view.debug_bounds("add-download-submit").expect("submit");
    let close = view.debug_bounds("add-download-close").expect("close");
    let browse = view.debug_bounds("add-pick-torrent").expect("torrent");
    assert!(submit.bottom() <= px(540.) && submit.right() <= px(800.));
    assert!(browse.right() <= px(800.) && close.right() <= px(800.));
    view.simulate_click(close.center(), gpui_kit::Modifiers::default());
    view.run_until_parked();
    assert!(!view.update(|w, cx| w.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn torrent_routes_stay_available_across_preview_states(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;
    crate::ui_tests::setup(cx);
    let source = "demo.torrent".to_string();
    let (handle, dialog) = cx.update(|cx| {
        models(cx).settings.clone().update(cx, |settings, cx| {
            std::sync::Arc::make_mut(&mut settings.app)
                .web_downloads
                .bittorrent = true;
            cx.notify();
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AddDownloadDialog::new(Some(source.clone()), window, cx))
        })
        .expect("window")
    });
    let mut view = VisualTestContext::from_window(handle, cx);
    view.simulate_resize(size(px(640.), px(540.)));
    view.run_until_parked();
    let ready = TorrentPreview {
        name: "Demo".into(),
        info_hash: "a".repeat(40),
        total_bytes: 1024,
        files: vec![irori_services::TorrentFileEntry {
            index: 3,
            path: format!("demo/{}.zip", "x".repeat(180)),
            length: 1024,
        }],
        torrent_bytes: None,
    };
    for (state, control) in [
        (
            PreviewState::Loading {
                source: source.clone(),
                is_magnet: false,
            },
            "add-preview-cancel",
        ),
        (
            PreviewState::Error {
                source: source.clone(),
                message: "Preview unavailable".into(),
            },
            "add-preview-retry",
        ),
        (
            PreviewState::Ready {
                source: source.clone(),
                preview: ready,
                selected: BTreeSet::from([3]),
            },
            "add-files-none",
        ),
    ] {
        view.update(|w, cx| {
            dialog.update(cx, |d, cx| {
                d.preview_task = None;
                d.aria2_check_task = None;
                d.checking_aria2 = false;
                d.active_debrid = Some(DebridProvider::RealDebrid);
                d.selected_transport = WebDownloadTransport::Debrid(DebridProvider::RealDebrid);
                d.aria2_status = Some(Aria2Status::Ready {
                    path: "aria2c".into(),
                    on_host: false,
                    update_available: true,
                });
                d.preview = state;
                cx.notify();
            });
            w.refresh();
            let _ = w.draw(cx);
        });
        view.run_until_parked();
        let local = view.debug_bounds("add-route-local").expect("local method");
        let action = view.debug_bounds(control).expect("preview action");
        assert!(local.right() <= px(640.) && local.bottom() <= action.top());
        view.simulate_click(local.center(), Modifiers::default());
        view.run_until_parked();
        assert!(!view.read(|cx| dialog.read(cx).using_debrid()));
        assert!(view.debug_bounds("add-aria2-update").is_some());
        let cloud = view.debug_bounds("add-route-debrid").expect("cloud method");
        view.simulate_click(cloud.center(), Modifiers::default());
        view.run_until_parked();
        assert!(view.read(|cx| dialog.read(cx).using_debrid()));
        assert!(view.debug_bounds("add-aria2-update").is_none());
    }
    for (id, enabled) in [("add-files-none", false), ("add-files-all", true)] {
        let button = view.debug_bounds(id).expect("file selection");
        view.simulate_click(button.center(), Modifiers::default());
        view.run_until_parked();
        assert_eq!(view.read(|cx| dialog.read(cx).can_submit(cx)), enabled);
    }
}
