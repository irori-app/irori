use super::*;

fn game() -> FoundGame {
    FoundGame {
        title: "Celeste".into(),
        executable: "/games/Celeste/Celeste.exe".into(),
        platform: SideloadPlatform::Windows,
        args: String::new(),
        install_folder: Some("/games/Celeste".into()),
        icon: None,
        kind: FoundKind::Program,
        others: vec![
            (
                "/games/Celeste/Launcher.exe".into(),
                SideloadPlatform::Windows,
            ),
            ("/games/Celeste/celeste.sh".into(), SideloadPlatform::Linux),
        ],
    }
}

#[test]
fn a_rename_keeps_the_old_title_when_left_empty() {
    let mut g = game();
    rename(&mut g, "  Celeste Classic ");
    assert_eq!(g.title, "Celeste Classic");
    rename(&mut g, "   ");
    assert_eq!(g.title, "Celeste Classic");
}

#[test]
fn choosing_another_program_swaps_it_with_the_chosen_one() {
    let mut g = game();
    assert_eq!(programs_of(&g).len(), 3);
    assert!(choose_program(
        &mut g,
        Path::new("/games/Celeste/celeste.sh")
    ));
    assert_eq!(g.executable, PathBuf::from("/games/Celeste/celeste.sh"));
    assert_eq!(g.platform, SideloadPlatform::Linux);
    assert_eq!(
        programs_of(&g),
        [
            PathBuf::from("/games/Celeste/celeste.sh"),
            PathBuf::from("/games/Celeste/Celeste.exe"),
            PathBuf::from("/games/Celeste/Launcher.exe"),
        ]
    );
    // The program it has, or one from elsewhere, changes nothing.
    assert!(choose_program(
        &mut g,
        Path::new("/games/Celeste/celeste.sh")
    ));
    assert!(!choose_program(&mut g, Path::new("/bin/sh")));
    assert_eq!(g.others.len(), 2);
    // Nothing to choose between: no menu.
    g.others.clear();
    assert!(programs_of(&g).is_empty());
}

#[gpui_kit::test]
fn folder_dialog_offers_unchecked_launchbox_opt_in_only_for_roms_when_missing(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Bounds, Modifiers, WindowBounds, WindowOptions, point};
    use irori_core::{Paths, Store as _};
    use irori_extras::launchbox::{IndexState, table_key};

    let backend = crate::ui_tests::start(cx);
    cx.update(crate::init);

    let root = Paths::get().cache.join("ui-folder-launchbox-opt-in");
    let rom_dir = root.join("roms");
    let rom_path = rom_dir.join("Super Mario World (USA).sfc");
    std::fs::create_dir_all(&rom_dir).unwrap();
    std::fs::write(&rom_path, b"SNES").unwrap();

    let settings = backend.settings.clone();
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        root.join("config"),
        root.join("cache"),
    );
    assert_eq!(
        emu_store.launchbox_status(),
        irori_emulation::LaunchBoxStatus::Missing
    );
    cx.update(|cx| {
        crate::install_emulation_store(crate::test_ports::emulation_port(emu_store.clone()), cx)
    });

    let rom = RomEntry {
        app_name: "snes/smw".into(),
        system: "snes".into(),
        title: "Super Mario World".into(),
        tags: vec!["USA".into()],
        path: rom_path,
        discs: Vec::new(),
        size: 4,
        stem: "Super Mario World (USA)".into(),
        root: rom_dir.clone(),
    };

    let open_dialog = |cx: &mut gpui_kit::TestAppContext,
                       pcs: Vec<FoundGame>,
                       roms: Vec<(RomEntry, Option<String>)>| {
        let dir = rom_dir.clone();
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(800.), px(700.)),
                    ))),
                    ..Default::default()
                },
                cx,
                move |_, cx| {
                    cx.new(|cx| AddFolderDialog::new(dir, pcs, roms, 0, HashMap::new(), false, cx))
                },
            )
            .expect("open folder dialog window")
        })
    };

    // 1. ROMs present + LaunchBox missing -> checkbox shown, unchecked by default, clickable.
    let (win, view) = open_dialog(cx, Vec::new(), vec![(rom.clone(), None)]);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            assert!(view.read(cx).offer_launchbox);
            assert!(!view.read(cx).download_launchbox);
        });
        let cb = vcx
            .debug_bounds("folder-download-launchbox")
            .expect("LaunchBox opt-in checkbox rendered for ROM folder");
        vcx.simulate_click(
            point(cb.origin.x + px(8.), cb.center().y),
            Modifiers::default(),
        );
        vcx.run_until_parked();
        vcx.read(|cx| assert!(view.read(cx).download_launchbox));
        vcx.simulate_click(
            point(cb.origin.x + px(8.), cb.center().y),
            Modifiers::default(),
        );
        vcx.run_until_parked();
        vcx.read(|cx| assert!(!view.read(cx).download_launchbox));
    }

    // 2. PC-only folder -> LaunchBox checkbox is not offered.
    let (pc_win, pc_view) = open_dialog(cx, vec![game()], Vec::new());
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(pc_win, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| assert!(!pc_view.read(cx).offer_launchbox));
        assert!(vcx.debug_bounds("folder-download-launchbox").is_none());
    }

    // 3. Once LaunchBox index is Ready -> ROM folder does not re-offer the download checkbox.
    irori_core_io::json_store::write(
        &root.join("cache/launchbox/state.json"),
        &IndexState {
            updated_at: irori_extras::launchbox::now(),
            systems: vec!["snes".into()],
            table: table_key(&irori_emulation::launchbox::platforms()),
            physical_media: true,
            ..Default::default()
        },
    )
    .unwrap();
    backend.runtime().block_on(emu_store.init()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while emu_store.launchbox_status() != irori_emulation::LaunchBoxStatus::Ready
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        emu_store.launchbox_status(),
        irori_emulation::LaunchBoxStatus::Ready
    );
    let (ready_win, ready_view) = open_dialog(cx, Vec::new(), vec![(rom, None)]);
    {
        let mut vcx = gpui_kit::VisualTestContext::from_window(ready_win, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| assert!(!ready_view.read(cx).offer_launchbox));
        assert!(vcx.debug_bounds("folder-download-launchbox").is_none());
    }
}

#[gpui_kit::test]
fn folder_dialog_watches_roms_by_default_and_rescans_when_console_picked(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions};
    use irori_core::{Paths, Store as _};

    let backend = crate::ui_tests::start(cx);
    cx.update(crate::init);

    let root = Paths::get().cache.join("ui-folder-console-picker");
    let disc_dir = root.join("My Discs");
    std::fs::create_dir_all(&disc_dir).unwrap();
    std::fs::write(disc_dir.join("Ico (USA).iso"), b"disc").unwrap();
    std::fs::write(disc_dir.join("Okami (USA).iso"), b"disc").unwrap();

    let settings = backend.settings.clone();
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        std::sync::Arc::new(move || settings.app()),
        root.join("config"),
        root.join("cache"),
    );
    backend.runtime().block_on(emu_store.init()).unwrap();
    cx.update(|cx| {
        crate::install_emulation_store(crate::test_ports::emulation_port(emu_store.clone()), cx)
    });

    // Initial scan without a console-named folder yields 0 rows + 2 unrecognized discs.
    let (win, view) = cx.update(|cx| {
        let dir = disc_dir.clone();
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(800.), px(700.)),
                ))),
                ..Default::default()
            },
            cx,
            move |_, cx| {
                cx.new(|cx| {
                    AddFolderDialog::new(dir, Vec::new(), Vec::new(), 2, HashMap::new(), false, cx)
                })
            },
        )
        .expect("open folder dialog window")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("folder-console-picker-banner").is_some(),
        "unrecognized disc images must show inline console picker banner"
    );

    // Picking PS2 rescans asynchronously, populates both games, and defaults watch_roms on.
    vcx.update(|w, cx| {
        view.update(cx, |this, cx| this.rescan_with_system("ps2".into(), w, cx));
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let done = vcx.read(|cx| {
            let d = view.read(cx);
            !d.rescanning && d.rows.len() == 2
        });
        if done || std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    vcx.read(|cx| {
        let d = view.read(cx);
        assert_eq!(d.rows.len(), 2);
        assert_eq!(d.unrecognized_roms, 0);
        assert!(d.can_watch_roms);
        assert!(d.watch_roms, "ROM folders should default to watched");
        assert_eq!(d.forced_system.as_deref(), Some("ps2"));
    });

    // Unchecking a single ROM disables watch_roms so deselected ROMs are not re-added.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.rows[0].picked = false;
            if this.has_unchecked_rom() {
                this.watch_roms = false;
            }
            cx.notify();
        });
    });
    vcx.read(|cx| assert!(!view.read(cx).watch_roms));

    // Re-enabling watch_roms re-selects all addable ROM rows.
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| this.set_watch_roms(true, cx));
    });
    vcx.read(|cx| {
        let d = view.read(cx);
        assert!(d.watch_roms);
        assert!(d.rows.iter().all(|r| r.picked));
    });
}
