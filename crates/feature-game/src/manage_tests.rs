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
