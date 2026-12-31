use super::UninstallOptions;

fn base_opts(runner: irori_core::Runner, app: &str, title: &str) -> UninstallOptions {
    UninstallOptions {
        id: irori_core::GameId::new(runner.clone(), app),
        title: title.into(),
        sideload: runner == irori_core::Runner::Sideload,
        is_installed: true,
        is_browser: false,
        is_dlc: false,
        is_recomp: runner == irori_core::Runner::Recomp,
        is_romm: false,
        kept_note: None,
        uses_wine: false,
        install_path: Some(format!("/games/{title}")),
        install_size: Some("30.6 MiB".into()),
        prefix: None,
        prefix_is_shared: false,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data: false,
        keep_in_library: false,
    }
}

fn recomp_opts(is_recomp: bool, remove_user_data: bool) -> UninstallOptions {
    let runner = if is_recomp {
        irori_core::Runner::Recomp
    } else {
        irori_core::Runner::Gog
    };
    UninstallOptions {
        remove_user_data,
        ..base_opts(runner, "shipwright", "Ship of Harkinian")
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
        is_romm: true,
        install_path: Some("/roms/snes".into()),
        install_size: Some("4.0 MiB".into()),
        remove_prefix: true,
        delete_files: false,
        remove_user_data: true,
        ..base_opts(irori_core::Runner::Emulation, "romm:42", "Chrono Trigger")
    };
    let args = opts.args();
    assert!(args.delete_files);
    assert!(!args.remove_prefix);
    assert!(!args.remove_user_data);
}

#[test]
fn flatpak_uninstall_never_deletes_files() {
    let opts = UninstallOptions {
        kept_note: Some("flatpak".into()),
        install_path: None,
        install_size: None,
        ..base_opts(irori_core::Runner::Sideload, "fp1", "Prism Launcher")
    };
    let args = opts.args();
    assert!(!args.delete_files);
}

#[test]
fn ms_store_and_desktop_app_uninstall_never_deletes_files() {
    let opts = UninstallOptions {
        kept_note: Some("ms_store".into()),
        install_path: Some(r"C:\Program Files\WindowsApps\Minecraft".into()),
        install_size: None,
        ..base_opts(irori_core::Runner::Sideload, "ms1", "Minecraft")
    };
    assert!(!opts.args().delete_files);

    let desktop = UninstallOptions {
        kept_note: Some("desktop_app".into()),
        install_path: Some("/usr/share/supertuxkart".into()),
        install_size: None,
        ..base_opts(irori_core::Runner::Sideload, "desk1", "SuperTuxKart")
    };
    assert!(!desktop.args().delete_files);
    assert!(!desktop.can_keep_in_library());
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

#[test]
fn keep_in_library_applies_only_to_installed_non_browser_sideload_and_recomp() {
    let mut sideload = base_opts(irori_core::Runner::Sideload, "man1", "Manual");
    sideload.keep_in_library = true;
    assert!(sideload.can_keep_in_library());
    assert!(sideload.args().keep_in_library);
    assert!(sideload.args().delete_files);

    // Browser sideload apps cannot be kept as uninstalled.
    let mut browser = base_opts(irori_core::Runner::Sideload, "web1", "Web");
    browser.is_browser = true;
    browser.keep_in_library = true;
    assert!(!browser.can_keep_in_library());
    assert!(!browser.args().keep_in_library);

    // Installed Recomp ports can be kept in library as uninstalled.
    let mut recomp = base_opts(irori_core::Runner::Recomp, "soh", "Ocarina");
    recomp.keep_in_library = true;
    assert!(recomp.can_keep_in_library());
    assert!(recomp.args().keep_in_library);
    assert!(recomp.args().delete_files);

    // Already-uninstalled sideload or Recomp entries remove permanently and never delete files.
    let mut unlinked_sideload = base_opts(irori_core::Runner::Sideload, "man2", "Tracked");
    unlinked_sideload.is_installed = false;
    unlinked_sideload.keep_in_library = true;
    assert!(!unlinked_sideload.can_keep_in_library());
    assert!(!unlinked_sideload.args().keep_in_library);
    assert!(!unlinked_sideload.args().delete_files);

    let mut unlinked_recomp = base_opts(irori_core::Runner::Recomp, "soh2", "Majora");
    unlinked_recomp.is_installed = false;
    unlinked_recomp.keep_in_library = true;
    assert!(!unlinked_recomp.can_keep_in_library());
    assert!(!unlinked_recomp.args().keep_in_library);
    assert!(!unlinked_recomp.args().delete_files);

    // Regular store games (GOG) do not expose keep_in_library.
    let mut gog = base_opts(irori_core::Runner::Gog, "gog1", "Witcher");
    gog.keep_in_library = true;
    assert!(!gog.can_keep_in_library());
    assert!(!gog.args().keep_in_library);
}

#[test]
fn flatpak_and_ms_store_cannot_keep_in_library() {
    let mut flatpak = base_opts(irori_core::Runner::Sideload, "fp2", "Prism Launcher");
    flatpak.kept_note = Some("flatpak".into());
    flatpak.keep_in_library = true;
    assert!(!flatpak.can_keep_in_library());
    let fp_args = flatpak.args();
    assert!(!fp_args.keep_in_library);
    assert!(!fp_args.delete_files);

    let mut ms_store = base_opts(irori_core::Runner::Sideload, "ms2", "Minecraft");
    ms_store.kept_note = Some("ms_store".into());
    ms_store.keep_in_library = true;
    assert!(!ms_store.can_keep_in_library());
    let ms_args = ms_store.args();
    assert!(!ms_args.keep_in_library);
    assert!(!ms_args.delete_files);
}
