use super::*;

#[test]
fn art_store_names_stay_stable() {
    // Files already in users' caches carry these names.
    assert_eq!(
        art_digest("https://example.com/cover.jpg"),
        "f8ebf6e202ed59a990ae6254"
    );
    let paths = Paths::under(Path::new("/r"));
    assert_eq!(
        paths.art_original("https://example.com/cover.jpg"),
        Path::new("/r/cache/images/orig/f8ebf6e202ed59a990ae6254")
    );
}

#[test]
fn the_heroic_folder_used_last_wins() {
    use std::time::{Duration, SystemTime};
    let tmp = tempfile::tempdir().unwrap();
    let native = tmp.path().join("native");
    let flatpak = tmp.path().join("flatpak");
    let touch = |path: &Path, age_days: u64| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"{}").unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_days * 86_400);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    };
    let both = [native.clone(), flatpak.clone()];

    // Only the Flatpak folder is a Heroic folder.
    touch(&flatpak.join("config.json"), 1);
    assert_eq!(pick_heroic_dir(&both), Some(flatpak.clone()));

    // A stale native folder, left after the switch to the Flatpak.
    touch(&native.join("config.json"), 300);
    touch(&native.join("gog_store/installed.json"), 300);
    touch(&flatpak.join("gog_store/installed.json"), 1);
    assert_eq!(pick_heroic_dir(&both), Some(flatpak.clone()));

    // Back to the native one: its installs changed last.
    touch(&native.join("legendaryConfig/legendary/installed.json"), 0);
    assert_eq!(pick_heroic_dir(&both), Some(native.clone()));
    assert_eq!(pick_heroic_dir(&[]), None);
}

#[test]
fn sanitized_names_stay_in_their_folder() {
    for name in ["", ".", "..", "...", " .. ", "  "] {
        assert_eq!(sanitize(name), "_", "{name:?}");
    }
    assert_eq!(sanitize("../a"), ".._a");
    assert_eq!(sanitize("Game: The Sequel"), "Game_ The Sequel");
    assert_eq!(sanitize(".hidden"), ".hidden");
}

#[test]
fn portable_marker_keeps_everything_beside_the_executable() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("irori.exe");
    std::fs::write(&exe, b"").unwrap();
    assert_eq!(portable_root_of(&exe), None);

    std::fs::create_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();
    assert_eq!(portable_root_of(&exe), None, "a folder is not the marker");
    std::fs::remove_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();

    std::fs::write(tmp.path().join(PORTABLE_MARKER), b"").unwrap();
    let root = portable_root_of(&exe).unwrap();
    assert_eq!(root, tmp.path());
    let paths = Paths::under(&root);
    assert_eq!(paths.config, tmp.path().join("config"));
    assert_eq!(paths.data, tmp.path().join("data"));
    assert_eq!(paths.cache, tmp.path().join("cache"));
}

#[test]
fn expand_home_resolves_bare_tilde_and_subpaths() {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    assert_eq!(expand_home("~"), home);
    assert_eq!(expand_home("~/Games"), home.join("Games"));
    assert_eq!(expand_home("/opt/games"), PathBuf::from("/opt/games"));
}

#[test]
fn same_dir_normalizes_components() {
    assert!(same_dir(Path::new("/mnt/games/."), Path::new("/mnt/games")));
    assert!(same_dir(Path::new("/mnt/games/"), Path::new("/mnt/games")));
    assert!(!same_dir(Path::new("/mnt/games"), Path::new("/mnt/other")));
    #[cfg(windows)]
    assert!(same_dir(
        Path::new(r"d:\Games\PS4\"),
        Path::new(r"D:\games\ps4")
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn heroic_discovery_checks_host_dot_config_when_xdg_points_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let sandbox_xdg = home.join(".var/app/app.irori.Irori/config");
    let native_heroic = home.join(".config/heroic");
    std::fs::create_dir_all(&native_heroic).unwrap();
    std::fs::write(native_heroic.join("config.json"), b"{}").unwrap();

    assert_eq!(
        heroic_config_dir_from(home, Some(&sandbox_xdg)),
        Some(native_heroic)
    );
}

#[test]
fn heroic_custom_path_validates_heroic_markers_and_rejects_unrelated_config() {
    let tmp = tempfile::tempdir().unwrap();
    let playnite = tmp.path().join("playnite");
    std::fs::create_dir_all(&playnite).unwrap();
    std::fs::write(
        playnite.join("config.json"),
        br#"{"DatabasePath":"library"}"#,
    )
    .unwrap();
    assert_eq!(resolve_heroic_custom(&playnite), None);

    let custom = tmp.path().join("custom-heroic");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(
        custom.join("config.json"),
        br#"{"defaultSettings":{"language":"en"}}"#,
    )
    .unwrap();
    assert_eq!(resolve_heroic_custom(&custom), Some(custom.clone()));
    assert_eq!(
        resolve_heroic_custom(&custom.join("config.json")),
        Some(custom.clone())
    );
    assert_eq!(heroic_config_dir_with(Some(&custom)), Some(custom));
}

#[test]
fn appimage_portable_home_and_config_detection_and_xdg_isolation() {
    let tmp = tempfile::tempdir().unwrap();
    let appimage = tmp.path().join("Irori.AppImage");
    std::fs::write(&appimage, b"").unwrap();
    let p_home = tmp.path().join("Irori.AppImage.home");
    let p_config = tmp.path().join("Irori.AppImage.config");
    let other = tmp.path().join("real-home");
    std::fs::create_dir_all(&other).unwrap();

    assert_eq!(
        appimage_portable_home_from(Some(&appimage), Some(&other)),
        None
    );

    std::fs::create_dir_all(&p_home).unwrap();
    assert_eq!(
        appimage_portable_home_from(Some(&appimage), Some(&p_home)),
        Some(p_home.clone())
    );
    assert_eq!(
        appimage_portable_home_from(Some(&appimage), Some(&other)),
        None
    );

    std::fs::create_dir_all(&p_config).unwrap();
    assert_eq!(
        appimage_portable_config_from(Some(&appimage), Some(&p_config)),
        Some(p_config.clone())
    );
    assert_eq!(
        appimage_portable_config_from(Some(&appimage), Some(&other)),
        None
    );

    // Host XDG vars pointing outside `.home` must not leak out of `.home`.
    let host_cfg = other.join(".config");
    let host_data = other.join(".local/share");
    let host_cache = other.join(".cache");
    let resolved = resolve_appimage_portable_paths(
        &p_home,
        None,
        Some(&host_cfg),
        Some(&host_data),
        Some(&host_cache),
    );
    assert_eq!(resolved.config, p_home.join(".config/irori"));
    assert_eq!(resolved.data, p_home.join(".local/share/irori"));
    assert_eq!(resolved.cache, p_home.join(".cache/irori"));

    // Paired `.config` is respected while data and cache remain in `.home`.
    let paired = resolve_appimage_portable_paths(
        &p_home,
        Some(&p_config),
        Some(&host_cfg),
        Some(&host_data),
        Some(&host_cache),
    );
    assert_eq!(paired.config, p_config.join("irori"));
    assert_eq!(paired.data, p_home.join(".local/share/irori"));
    assert_eq!(paired.cache, p_home.join(".cache/irori"));
}

#[test]
fn battlenet_store_paths_use_runner_id() {
    let paths = Paths::under(Path::new("/r"));
    assert_eq!(
        paths.store_config_dir(Runner::BattleNet),
        Path::new("/r/config/stores/battlenet")
    );
    assert_eq!(
        paths.store_cache_dir(&Runner::BattleNet),
        Path::new("/r/cache/stores/battlenet")
    );
    assert_eq!(
        paths.store_window_dir(&Runner::BattleNet),
        Path::new("/r/data/store-window/battlenet")
    );
    assert_eq!(
        paths.account_config_dir(&Runner::BattleNet, "eu-alt"),
        Path::new("/r/config/stores/battlenet/accounts/eu-alt")
    );
    assert_eq!(
        paths.account_cache_dir(&Runner::BattleNet, "eu-alt"),
        Path::new("/r/cache/accounts/battlenet/eu-alt")
    );
}

#[test]
fn shorten_home_with_unix_windows_and_edge_cases() {
    let unix_home = Path::new("/home/edward");
    assert_eq!(
        shorten_home_with(Path::new("/home/edward/Games/Irori"), Some(unix_home)),
        "~/Games/Irori"
    );
    assert_eq!(shorten_home_with(unix_home, Some(unix_home)), "~");
    assert_eq!(
        shorten_home_with(Path::new("/home/edward/"), Some(unix_home)),
        "~"
    );
    assert_eq!(
        shorten_home_with(
            Path::new("/home/edward/Games"),
            Some(Path::new("/home/edward/"))
        ),
        "~/Games"
    );
    // Sibling prefix must never match.
    assert_eq!(
        shorten_home_with(Path::new("/home/edward2/Games"), Some(unix_home)),
        "/home/edward2/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new("/run/media/deck/SD"), Some(unix_home)),
        "/run/media/deck/SD"
    );

    // Windows paths (including case-insensitive drive/folder matching and mixed slashes).
    let win_home = Path::new(r"C:\Users\Alice");
    assert_eq!(
        shorten_home_with(Path::new(r"C:\Users\Alice\Games\Irori"), Some(win_home)),
        r"~/Games\Irori"
    );
    assert_eq!(
        shorten_home_with(Path::new(r"c:\users\alice\Games"), Some(win_home)),
        "~/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new("C:/Users/Alice/Games"), Some(win_home)),
        "~/Games"
    );
    assert_eq!(
        shorten_home_with(
            Path::new(r"C:\Users\Alice\Games"),
            Some(Path::new("C:/Users/Alice"))
        ),
        "~/Games"
    );
    assert_eq!(shorten_home_with(win_home, Some(win_home)), "~");
    assert_eq!(
        shorten_home_with(Path::new(r"C:\Users\Alice2\Games"), Some(win_home)),
        r"C:\Users\Alice2\Games"
    );

    // Multiple consecutive separators after home collapse cleanly.
    assert_eq!(
        shorten_home_with(Path::new("/home/edward///"), Some(unix_home)),
        "~"
    );
    assert_eq!(
        shorten_home_with(Path::new("/home/edward//Games"), Some(unix_home)),
        "~/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new(r"C:\Users\Alice\\Games"), Some(win_home)),
        "~/Games"
    );

    // UNC home paths match case-insensitively while bare UNC hosts are rejected.
    let unc_home = Path::new(r"\\server\users\alice");
    assert_eq!(
        shorten_home_with(Path::new(r"\\SERVER\Users\Alice\Games"), Some(unc_home)),
        "~/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new(r"\\server\Games"), Some(Path::new(r"\\server"))),
        r"\\server\Games"
    );

    // Root homes, empty home, and None must leave paths untouched.
    assert_eq!(
        shorten_home_with(Path::new("/Games/Irori"), Some(Path::new("/"))),
        "/Games/Irori"
    );
    assert_eq!(
        shorten_home_with(Path::new(r"C:\Games\Irori"), Some(Path::new(r"C:\"))),
        r"C:\Games\Irori"
    );
    assert_eq!(
        shorten_home_with(Path::new("/home/edward/Games"), Some(Path::new(""))),
        "/home/edward/Games"
    );
    assert_eq!(
        shorten_home_with(Path::new("/home/edward/Games"), None),
        "/home/edward/Games"
    );
}
