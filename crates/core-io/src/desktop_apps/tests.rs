use super::host_scan::{parse_host_program_probe, parse_host_scan_output};
use super::icons::{XDG_ICON_PREFIX, resolve_icon_ref, resolve_xdg_icon_in};
use super::parse::{effective_program, parse_exec, unescape_desktop_string};
use super::*;

#[test]
fn desktop_exec_two_pass_unescaping_and_field_codes() {
    let (prog, args) = parse_exec(
        r#""/opt/My Games/game" --flag "two\\ words" --name=%c --file=%k %i %U %f %%done"#,
        "Super Game",
        Some("super-game"),
        Some(Path::new("/usr/share/applications/super.desktop")),
    )
    .expect("exec parsed");
    assert_eq!(prog, "/opt/My Games/game");
    assert_eq!(
        args,
        vec![
            "--flag",
            "two\\ words",
            "--name=Super Game",
            "--file=/usr/share/applications/super.desktop",
            "--icon",
            "super-game",
            "%done",
        ]
    );

    // Desktop string escapes (\s -> space, \\ -> \).
    assert_eq!(unescape_desktop_string(r"foo\sbar\\baz"), "foo bar\\baz");

    // Unclosed quote fails cleanly.
    assert!(parse_exec("\"/opt/broken", "X", None, None).is_none());
}

#[test]
fn effective_program_unwraps_env_wrapper() {
    let args: Vec<String> = vec![
        "-u".into(),
        "OLD".into(),
        "SDL_VIDEODRIVER=wayland".into(),
        "/usr/bin/supertuxkart".into(),
        "--fullscreen".into(),
    ];
    let (prog, rest) = effective_program("/usr/bin/env", &args);
    assert_eq!(prog, "/usr/bin/supertuxkart");
    assert_eq!(rest, &["--fullscreen".to_string()]);
}

#[test]
fn scan_dedupes_desktop_id_before_filtering_so_user_hidden_shadows_system() {
    let tmp = tempfile::tempdir().unwrap();
    let user_apps = tmp.path().join("user/applications");
    let sys_apps = tmp.path().join("sys/applications");
    std::fs::create_dir_all(user_apps.join("vendor")).unwrap();
    std::fs::create_dir_all(sys_apps.join("vendor")).unwrap();

    // User hides system game `vendor-foo.desktop`.
    std::fs::write(
        user_apps.join("vendor/foo.desktop"),
        "[Desktop Entry]\nType=Application\nName=Foo\nExec=foo\nHidden=true\nCategories=Game;\n",
    )
    .unwrap();
    std::fs::write(
        sys_apps.join("vendor/foo.desktop"),
        "[Desktop Entry]\nType=Application\nName=Foo\nExec=foo\nCategories=Game;\n",
    )
    .unwrap();

    // System-only game `bar.desktop` remains visible.
    std::fs::write(
        sys_apps.join("bar.desktop"),
        "[Desktop Entry]\nType=Application\nName=Bar Quest\nExec=bar\nCategories=Game;\n",
    )
    .unwrap();

    let lookup = |name: &str| match name {
        "foo" => Some(PathBuf::from("/usr/bin/foo")),
        "bar" => Some(PathBuf::from("/usr/bin/bar")),
        _ => None,
    };
    let apps = scan_applications_in(
        &[user_apps, sys_apps],
        &[],
        &[],
        &["GNOME".into()],
        None,
        &lookup,
    );
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].desktop_id, "bar.desktop");
    assert!(apps[0].is_game);
}

#[test]
fn scan_filters_flatpaks_irori_external_launchers_emulators_and_desktop_env() {
    let tmp = tempfile::tempdir().unwrap();
    let apps_dir = tmp.path().join("applications");
    let flatpak_exports = tmp.path().join("flatpak/exports/share");
    std::fs::create_dir_all(&apps_dir).unwrap();
    std::fs::create_dir_all(flatpak_exports.join("applications")).unwrap();

    let write = |dir: &Path, name: &str, body: &str| {
        std::fs::write(dir.join(name), body).unwrap();
    };
    write(
        &apps_dir,
        "good-game.desktop",
        "[Desktop Entry]\nType=Application\nName=SuperTuxKart\nComment=Kart racing\nExec=supertuxkart --fullscreen %U\nIcon=supertuxkart\nCategories=Game;ArcadeGame;\n",
    );
    write(
        &apps_dir,
        "terminal-roguelike.desktop",
        "[Desktop Entry]\nType=Application\nName=NetHack\nExec=nethack\nTerminal=true\nCategories=Game;RolePlaying;\n",
    );
    write(
        &apps_dir,
        "emulator.desktop",
        "[Desktop Entry]\nType=Application\nName=Dolphin\nExec=dolphin-emu\nCategories=Game;Emulator;\n",
    );
    write(
        &apps_dir,
        "utility.desktop",
        "[Desktop Entry]\nType=Application\nName=Calculator\nExec=calc\nCategories=Utility;\n",
    );
    write(
        &apps_dir,
        "no-display.desktop",
        "[Desktop Entry]\nType=Application\nName=Helper\nExec=calc\nNoDisplay=true\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "wrong-type.desktop",
        "[Desktop Entry]\nType=Link\nName=Website\nURL=https://example.com\n",
    );
    write(
        &apps_dir,
        "kde-only.desktop",
        "[Desktop Entry]\nType=Application\nName=KDE Game\nExec=calc\nOnlyShowIn=KDE;\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "not-gnome.desktop",
        "[Desktop Entry]\nType=Application\nName=Not Gnome\nExec=calc\nNotShowIn=GNOME;\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "missing-tryexec.desktop",
        "[Desktop Entry]\nType=Application\nName=Gone\nTryExec=gone-bin\nExec=calc\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "flatpak-key.desktop",
        "[Desktop Entry]\nType=Application\nName=FP App\nExec=calc\nX-Flatpak=org.example.App\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "flatpak-cmd.desktop",
        "[Desktop Entry]\nType=Application\nName=FP Cmd\nExec=flatpak run org.example.App\nCategories=Game;\n",
    );
    write(
        &flatpak_exports.join("applications"),
        "exported.desktop",
        "[Desktop Entry]\nType=Application\nName=Exported\nExec=calc\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "app.irori.Irori.desktop",
        "[Desktop Entry]\nType=Application\nName=Irori\nExec=calc\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "irori-game-1.desktop",
        "[Desktop Entry]\nType=Application\nName=Shortcut\nExec=calc\nX-Irori-Game=gog/123\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "steam-game.desktop",
        "[Desktop Entry]\nType=Application\nName=Portal\nExec=steam steam://rungameid/400\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "steam-applaunch.desktop",
        "[Desktop Entry]\nType=Application\nName=HL2\nExec=steam -applaunch 220\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "lutris-game.desktop",
        "[Desktop Entry]\nType=Application\nName=Lutris Game\nExec=env lutris lutris:rungameid/42\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "heroic-game.desktop",
        "[Desktop Entry]\nType=Application\nName=Heroic Game\nExec=xdg-open heroic://launch/abc\nCategories=Game;\n",
    );
    write(
        &apps_dir,
        "epic-game.desktop",
        "[Desktop Entry]\nType=Application\nName=Epic Game\nExec=xdg-open com.epicgames.launcher://apps/foo\nCategories=Game;\n",
    );

    let lookup = |name: &str| match name {
        "supertuxkart" | "nethack" | "dolphin-emu" | "calc" | "flatpak" | "steam" | "lutris"
        | "xdg-open" => Some(PathBuf::from(format!("/usr/bin/{name}"))),
        _ => None,
    };

    let apps = scan_applications_in(
        &[apps_dir, flatpak_exports.join("applications")],
        &[],
        &[flatpak_exports],
        &["GNOME".into()],
        None,
        &lookup,
    );
    let ids: Vec<&str> = apps.iter().map(|a| a.desktop_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "terminal-roguelike.desktop",
            "good-game.desktop",
            "utility.desktop",
            "emulator.desktop",
        ]
    );
    // Games (excluding Emulator) come first and have is_game == true.
    assert!(apps[0].is_game && apps[0].terminal);
    assert!(apps[1].is_game && !apps[1].terminal);
    assert_eq!(apps[1].icon_ref.as_deref(), Some("xdg-icon:supertuxkart"));
    // Utility and Emulator have is_game == false (visible only under "Show all apps").
    assert!(!apps[2].is_game && !apps[2].is_emulator);
    assert!(!apps[3].is_game && apps[3].is_emulator);
}

#[test]
fn nixos_resilience_preserves_bare_commands_and_xdg_icons() {
    let tmp = tempfile::tempdir().unwrap();
    let icon_root = tmp.path().join("icons");
    let png = icon_root.join("hicolor/256x256/apps/supertuxkart.png");
    std::fs::create_dir_all(png.parent().unwrap()).unwrap();
    std::fs::write(&png, b"png").unwrap();

    // Plain icon name -> xdg-icon:<name> + resolved path.
    let (iref, ipath) = resolve_icon_ref("supertuxkart", std::slice::from_ref(&icon_root));
    assert_eq!(iref.as_deref(), Some("xdg-icon:supertuxkart"));
    assert_eq!(ipath, Some(png.clone()));

    // `/nix/store/...` icon collapses to `xdg-icon:<stem>` when stem resolves in XDG dirs.
    let nix_icon =
        "/nix/store/aaaa1111-supertuxkart/share/icons/hicolor/256x256/apps/supertuxkart.png";
    let (iref2, ipath2) = resolve_icon_ref(nix_icon, std::slice::from_ref(&icon_root));
    assert_eq!(iref2.as_deref(), Some("xdg-icon:supertuxkart"));
    assert_eq!(ipath2, Some(png));

    // Bare command stays bare.
    assert_eq!(
        normalize_exec_program("supertuxkart", &|_| Some(PathBuf::from(
            "/usr/bin/supertuxkart"
        ))),
        "supertuxkart"
    );

    // `/nix/store/.../bin/<cmd>` collapses to `<cmd>` when `<cmd>` on PATH matches.
    let nix_bin = "/nix/store/xyz123-stk/bin/supertuxkart";
    assert_eq!(
        normalize_exec_program(nix_bin, &|cmd| {
            (cmd == "supertuxkart").then(|| PathBuf::from(nix_bin))
        }),
        "supertuxkart"
    );

    // Traversal icon names are rejected.
    assert!(resolve_xdg_icon_in("../etc/passwd", &[icon_root]).is_none());
    assert!(XDG_ICON_PREFIX == "xdg-icon:");
}

#[cfg(unix)]
#[test]
fn symlink_loop_does_not_hang_scanner() {
    let tmp = tempfile::tempdir().unwrap();
    let apps_dir = tmp.path().join("applications");
    std::fs::create_dir_all(&apps_dir).unwrap();
    std::os::unix::fs::symlink(&apps_dir, apps_dir.join("loop")).unwrap();
    std::fs::write(
        apps_dir.join("ok.desktop"),
        "[Desktop Entry]\nType=Application\nName=OK\nExec=okbin\nCategories=Game;\n",
    )
    .unwrap();
    let apps = scan_applications_in(&[apps_dir], &[], &[], &[], None, &|n| {
        (n == "okbin").then(|| PathBuf::from("/usr/bin/okbin"))
    });
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].desktop_id, "ok.desktop");
}

#[test]
fn parses_nul_framed_flatpak_host_scan_and_program_probe() {
    let scan_stdout = concat!(
        "H\0KDE:plasma\0pt_BR.UTF-8\0\n",
        "F\0game.desktop\0/usr/share/applications/game.desktop\0\n",
        "[Desktop Entry]\n",
        "Type=Application\n",
        "Name=Game\n",
        "Name[pt_BR]=Jogo\n",
        "Exec=mygame\n",
        "Categories=Game;\n",
        "\0END\0\n",
    );
    let bundle = parse_host_scan_output(scan_stdout);
    assert_eq!(bundle.current_desktops, vec!["KDE", "plasma"]);
    assert_eq!(bundle.locale.as_deref(), Some("pt_BR.UTF-8"));
    assert_eq!(bundle.files.len(), 1);
    assert_eq!(bundle.files[0].0, "game.desktop");
    assert!(bundle.files[0].2.contains("Name[pt_BR]=Jogo"));

    let probe_stdout = "P\0mygame\0/usr/bin/mygame\0\nP\0/opt/a/b\0/opt/a/b\0\n";
    let probed = parse_host_program_probe(probe_stdout);
    assert_eq!(
        probed.get("mygame"),
        Some(&PathBuf::from("/usr/bin/mygame"))
    );
    assert_eq!(probed.get("/opt/a/b"), Some(&PathBuf::from("/opt/a/b")));
}

#[test]
fn locale_matching_strips_at_modifier_for_sr_rs_latin() {
    let body = "[Desktop Entry]\nType=Application\nName=Default\nName[sr]=Srpski\nName[sr_RS]=Srpski RS\nExec=game\n";
    let exact = parse::parse_desktop_entry(body, Some("sr_RS@latin")).expect("parsed");
    assert_eq!(exact.name.as_deref(), Some("Srpski RS"));

    let with_codeset = parse::parse_desktop_entry(body, Some("sr_RS.UTF-8@latin")).expect("parsed");
    assert_eq!(with_codeset.name.as_deref(), Some("Srpski RS"));

    let lang_only_body =
        "[Desktop Entry]\nType=Application\nName=Default\nName[sr]=Srpski\nExec=game\n";
    let lang = parse::parse_desktop_entry(lang_only_body, Some("sr_RS@latin")).expect("parsed");
    assert_eq!(lang.name.as_deref(), Some("Srpski"));
}
