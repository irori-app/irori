use super::UninstallOptions;

fn recomp_opts(is_recomp: bool, remove_user_data: bool) -> UninstallOptions {
    UninstallOptions {
        id: irori_core::GameId::new(
            if is_recomp {
                irori_core::Runner::Recomp
            } else {
                irori_core::Runner::Gog
            },
            "shipwright",
        ),
        title: "Ship of Harkinian".into(),
        sideload: false,
        is_dlc: false,
        is_recomp,
        is_romm: false,
        is_flatpak: false,
        is_ms_store: false,
        uses_wine: false,
        install_path: Some("/games/Ship of Harkinian".into()),
        install_size: Some("30.6 MiB".into()),
        prefix: None,
        prefix_is_shared: false,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data,
    }
}

#[test]
fn recomp_uninstall_preserves_user_data_by_default() {
    assert!(!recomp_opts(true, false).args().remove_user_data);
    assert!(recomp_opts(true, true).args().remove_user_data);
    assert!(!recomp_opts(false, true).args().remove_user_data);
}

#[test]
fn romm_uninstall_never_uses_wine_and_deletes_local_copy() {
    let opts = UninstallOptions {
        id: irori_core::GameId::new(irori_core::Runner::Emulation, "romm:42"),
        title: "Chrono Trigger".into(),
        sideload: false,
        is_dlc: false,
        is_recomp: false,
        is_romm: true,
        is_flatpak: false,
        is_ms_store: false,
        uses_wine: false,
        install_path: Some("/roms/snes".into()),
        install_size: Some("4.0 MiB".into()),
        prefix: None,
        prefix_is_shared: false,
        sharing: Vec::new(),
        remove_prefix: true,
        delete_files: false,
        remove_settings: false,
        remove_user_data: true,
    };
    let args = opts.args();
    assert!(args.delete_files);
    assert!(!args.remove_prefix);
    assert!(!args.remove_user_data);
}

#[test]
fn flatpak_uninstall_never_deletes_files() {
    let opts = UninstallOptions {
        id: irori_core::GameId::new(irori_core::Runner::Sideload, "fp1"),
        title: "Prism Launcher".into(),
        sideload: true,
        is_dlc: false,
        is_recomp: false,
        is_romm: false,
        is_flatpak: true,
        is_ms_store: false,
        uses_wine: false,
        install_path: None,
        install_size: None,
        prefix: None,
        prefix_is_shared: false,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data: false,
    };
    let args = opts.args();
    assert!(!args.delete_files);
}

#[test]
fn ms_store_uninstall_never_deletes_files() {
    let opts = UninstallOptions {
        id: irori_core::GameId::new(irori_core::Runner::Sideload, "ms1"),
        title: "Minecraft".into(),
        sideload: true,
        is_dlc: false,
        is_recomp: false,
        is_romm: false,
        is_flatpak: false,
        is_ms_store: true,
        uses_wine: false,
        install_path: Some(r"C:\Program Files\WindowsApps\Minecraft".into()),
        install_size: None,
        prefix: None,
        prefix_is_shared: false,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data: false,
    };
    let args = opts.args();
    assert!(!args.delete_files);
}

#[gpui_kit::test]
fn recomp_uninstall_actions_stay_visible_and_cancel_preserves_choices(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{AppContext as _, Modifiers, VisualTestContext, WindowOptions, px, size};
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    crate::i18n::register();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
        .expect("window")
    });
    let mut view = VisualTestContext::from_window(handle, cx);
    view.simulate_resize(size(px(800.), px(540.)));
    let opts = view.update(|w, cx| {
        let options = cx.new(|_| recomp_opts(true, false));
        super::open_recomp_uninstall("Ship of Harkinian".into(), options.clone(), w, cx);
        options
    });
    for _ in 0..2 {
        view.run_until_parked();
        view.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    }
    for expected in [false, true] {
        let toggle = view
            .debug_bounds("uninstall-delete-files")
            .expect("port checkbox");
        view.simulate_click(toggle.center(), Modifiers::default());
        view.run_until_parked();
        view.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
            let args = opts.read(cx).args();
            assert_eq!(args.delete_files, expected);
            assert!(!args.remove_user_data);
        });
    }
    let confirm = view.debug_bounds("uninstall-confirm").expect("confirm");
    let cancel = view.debug_bounds("uninstall-cancel").expect("cancel");
    assert!(confirm.bottom() <= px(540.) && confirm.right() <= px(800.));
    assert!(cancel.right() <= confirm.left());
    view.simulate_click(cancel.center(), Modifiers::default());
    view.run_until_parked();
    view.update(|w, cx| {
        assert!(!w.has_active_dialog(cx));
        let args = opts.read(cx).args();
        assert!(args.delete_files);
        assert!(!args.remove_settings && !args.remove_user_data && !args.remove_prefix);
    });
    view.update(|w, cx| {
        super::open_recomp_uninstall("Ship of Harkinian".into(), opts.clone(), w, cx)
    });
    for _ in 0..2 {
        view.run_until_parked();
        view.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    }
    let close = view
        .debug_bounds("uninstall-close")
        .expect("round close button");
    assert!(close.right() <= px(800.) && close.top() >= px(0.));
    view.simulate_click(close.center(), Modifiers::default());
    view.run_until_parked();
    assert!(!view.update(|w, cx| w.has_active_dialog(cx)));
}
