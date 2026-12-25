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
        is_flatpak: false,
        is_ms_store: false,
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
        is_flatpak: true,
        install_path: None,
        install_size: None,
        ..base_opts(irori_core::Runner::Sideload, "fp1", "Prism Launcher")
    };
    let args = opts.args();
    assert!(!args.delete_files);
}

#[test]
fn ms_store_uninstall_never_deletes_files() {
    let opts = UninstallOptions {
        is_ms_store: true,
        install_path: Some(r"C:\Program Files\WindowsApps\Minecraft".into()),
        install_size: None,
        ..base_opts(irori_core::Runner::Sideload, "ms1", "Minecraft")
    };
    let args = opts.args();
    assert!(!args.delete_files);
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
    flatpak.is_flatpak = true;
    flatpak.keep_in_library = true;
    assert!(!flatpak.can_keep_in_library());
    let fp_args = flatpak.args();
    assert!(!fp_args.keep_in_library);
    assert!(!fp_args.delete_files);

    let mut ms_store = base_opts(irori_core::Runner::Sideload, "ms2", "Minecraft");
    ms_store.is_ms_store = true;
    ms_store.keep_in_library = true;
    assert!(!ms_store.can_keep_in_library());
    let ms_args = ms_store.args();
    assert!(!ms_args.keep_in_library);
    assert!(!ms_args.delete_files);
}
