use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use irori_core::{
    EventBus, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchEnvironment, Outcome,
    RemoveArgs, Store as _,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};
use serde_json::Value;

use crate::EmulationStore;
use crate::exo::conf::{
    LocalMidiAssets, prepare_dosbox_conf, rewrite_host_paths, strip_windows_verbatim,
    translate_conf,
};
use crate::exo::extract::extract_local_archive;
use crate::exo::scummvm::{detect_platform_code, inject_platform_arg, map_platform_code};
use crate::exo::{ExoCollectionKind, ExoEntryMeta};

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn rewrites_host_paths_preserving_dos_guest_backslashes() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("My eXo");
    touch(&base.join("eXoDOS/doom/DOOM.EXE"), b"MZ");
    touch(&base.join("eXoDOS/doom/cd/DISC.CUE"), b"FILE");

    let raw = "[sdl]\noutput=openglpp\nfullscreen=false\npixelshader=crt.fx\n\n\
[midi]\nmididevice=default\n\n\
[autoexec]\n@echo off\nmount c .\\eXoDOS\\DOOM\\\nimgmount d .\\eXoDOS\\doom\\cd\\disc.cue -t iso\n\
set PATH=C:\\;Z:\\\nc:\ncd \\DOOM\nDOOM.EXE\nexit\n";

    let midi = LocalMidiAssets {
        mt32_dir: None,
        soundfont: Some(base.join("soundfonts/gm.sf2")),
    };
    let out = translate_conf(raw, &base, &midi, true);

    assert!(out.contains("output = texture\n"));
    assert!(!out.contains("pixelshader"));
    assert!(out.contains("fullscreen = true\n"));
    // Guest paths kept verbatim with backslashes.
    assert!(out.contains("set PATH=C:\\;Z:\\\n"));
    assert!(out.contains("cd \\DOOM\n"));
    // Host mount paths quoted because `My eXo` has a space, and trailing slash stripped.
    // On case-sensitive filesystems (e.g. Linux), mismatched casing in Windows-authored
    // configs resolves to the exact on-disk casing (`doom`, `DISC.CUE`). On case-insensitive
    // filesystems (Windows NTFS, default macOS APFS), the direct path already exists and
    // is kept without extra directory scans.
    let case_sensitive = !base.join("eXoDOS/DOOM").exists();
    let expected_game = base
        .join(if case_sensitive {
            "eXoDOS/doom"
        } else {
            "eXoDOS/DOOM"
        })
        .to_string_lossy()
        .replace('\\', "/");
    assert!(
        out.contains(&format!("mount c \"{expected_game}\"\n")),
        "unexpected conf:\n{out}"
    );
    assert!(Path::new(&expected_game).is_dir());
    let expected_cue = base
        .join(if case_sensitive {
            "eXoDOS/doom/cd/DISC.CUE"
        } else {
            "eXoDOS/doom/cd/disc.cue"
        })
        .to_string_lossy()
        .replace('\\', "/");
    assert!(
        out.contains(&format!("imgmount d \"{expected_cue}\" -t iso\n")),
        "unexpected conf:\n{out}"
    );
    assert!(Path::new(&expected_cue).is_file());
    if !cfg!(windows) {
        assert!(out.contains("mididevice = fluidsynth\n"));
        assert!(out.contains("soundfont = "));
    }
    // Verify pure rewrite helper quotes mount args with spaces but never config values.
    let pure = rewrite_host_paths("romdir=.\\mt32\nmount c .\\game", &|_| "/a b/target".into());
    assert_eq!(pure, "romdir=/a b/target\nmount c \"/a b/target\"");
    assert_eq!(
        strip_windows_verbatim(Path::new(r"\\?\C:\eXo\game.bat")),
        Path::new(r"C:\eXo\game.bat")
    );
    assert_eq!(
        strip_windows_verbatim(Path::new(r"\\?\UNC\server\share\game.bat")),
        Path::new(r"\\?\UNC\server\share\game.bat")
    );
}

#[test]
fn maps_exoscummvm_platform_codes_and_injects_flag() {
    assert_eq!(map_platform_code("dos"), Some("pc"));
    assert_eq!(map_platform_code("SP48"), Some("zx"));
    assert_eq!(map_platform_code("apple2gs"), Some("2gs"));
    assert_eq!(map_platform_code("unknown_sys"), None);

    let dir = tempfile::tempdir().unwrap();
    touch(&dir.path().join("Platform.txt"), b"  AMIGA \n");
    assert_eq!(detect_platform_code(dir.path()), Some("amiga"));

    let mut spec =
        irori_core::cmd_spec::CommandSpec::new("scummvm").args(["--path=/g", "--auto-detect"]);
    inject_platform_arg(&mut spec, "amiga");
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--path=/g", "--platform=amiga", "--auto-detect"]);
}

#[test]
fn extracts_local_zip_strips_shortcode_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let exo_root = dir.path().join("eXoDOS");
    let zip_path = exo_root.join("eXo/eXoDOS/Quake (1996).zip");
    write_zip(
        &zip_path,
        &[
            ("quake/QUAKE.EXE", b"MZ1234"),
            ("quake/ID1/PAK0.PAK", b"PACK"),
        ],
    );
    let meta = ExoEntryMeta {
        collection: ExoCollectionKind::ExoDos,
        platform: "MS-DOS".into(),
        shortcode: "quake".into(),
        exo_root: exo_root.clone(),
        game_dir: exo_root.join("eXo/eXoDOS/quake"),
        config_dir: exo_root.join("eXo/eXoDOS/!dos/quake"),
        conf_path: None,
        year_dir: None,
        preferred_engine: None,
        archive_path: Some(zip_path),
        script_path: None,
        installed: false,
        language: None,
        developer: None,
        publisher: None,
        release_date: None,
        genres: Vec::new(),
        notes: None,
        manual_path: None,
        local_cover: None,
        local_logo: None,
        local_background: None,
        local_screenshots: Vec::new(),
    };
    let outcome = extract_local_archive(&meta, &OpContext::detached()).unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert!(meta.game_dir.join("QUAKE.EXE").is_file());
    assert!(meta.game_dir.join("ID1/PAK0.PAK").is_file());
    assert!(!meta.game_dir.join("quake").exists());

    // Zip with `../` traversal must fail cleanly without writing outside staging.
    let bad_zip = exo_root.join("eXo/eXoDOS/Bad.zip");
    write_zip(&bad_zip, &[("../escaped.txt", b"nope")]);
    let bad_meta = ExoEntryMeta {
        shortcode: "bad".into(),
        game_dir: exo_root.join("eXo/eXoDOS/bad"),
        archive_path: Some(bad_zip),
        ..meta
    };
    assert!(extract_local_archive(&bad_meta, &OpContext::detached()).is_err());
    assert!(!exo_root.join("eXo/eXoDOS/escaped.txt").exists());
}

#[tokio::test]
async fn installs_launches_and_uninstalls_exo_games_preserving_archive() {
    let base = crate::tests::test_dir("exo-launch-flow");
    let exo = base.join("eXoDOS");
    let xml = r#"<LaunchBox>
  <Game>
    <Title>Quake</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\quake\Quake (1996).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
    touch(
        &exo.join("eXo/eXoDOS/!dos/quake/dosbox.conf"),
        b"[autoexec]\nmount c .\\eXoDOS\\quake\nc:\nQUAKE.EXE\n",
    );
    if cfg!(windows) {
        touch(
            &exo.join("eXo/eXoDOS/!dos/quake/Quake (1996).bat"),
            b"@echo off\n",
        );
    } else {
        touch(
            &exo.join("eXo/eXoDOS/!dos/quake/Quake (1996).command"),
            b"#!/bin/bash\necho hi\n",
        );
    }
    write_zip(
        &exo.join("eXo/eXoDOS/Quake (1996).zip"),
        &[("quake/QUAKE.EXE", b"MZ9999")],
    );

    let dosbox = crate::tests::test_dosbox();

    let app = Arc::new(AppSettings {
        rom_folders: vec![exo.display().to_string()],
        ..Default::default()
    });
    let s = EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        base.join("config"),
        base.join("cache"),
    );
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();

    let quake = s.games().into_iter().find(|g| g.title == "Quake").unwrap();
    assert!(!quake.is_installed);
    assert!(quake.installable);

    // Install info reports 0 download bytes and real uncompressed disk bytes.
    let info = s
        .install_info(
            &quake.app_name,
            InstallPlatform::Linux,
            &InstallInfoQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(info.download_size, 0);
    assert_eq!(info.disk_size, 6);

    // Launching before install returns an actionable error.
    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: base.join("game.log"),
    };
    assert!(
        s.launch(&quake.app_name, &req, OpContext::detached())
            .await
            .is_err()
    );

    // Install extracts the local archive and flips the game to installed.
    let res = s
        .install(
            &quake.app_name,
            &InstallRequest::default(),
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(res, Outcome::Done);
    assert!(exo.join("eXo/eXoDOS/quake/QUAKE.EXE").is_file());
    let quake_now = s.game(&quake.app_name).unwrap();
    assert!(quake_now.is_installed);
    assert!(s.is_available(&quake.app_name).await);

    // Default launch uses DOSBox Staging with translated conf in cache dir.
    let plan = s
        .launch(&quake.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan.command.program, dosbox);
    assert_eq!(plan.command.cwd.as_deref(), Some(exo.join("eXo").as_path()));
    let conf_arg = plan
        .command
        .args
        .last()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(conf_arg.ends_with(".conf"));
    let generated = std::fs::read_to_string(&conf_arg).unwrap();
    assert!(generated.contains("eXo/eXoDOS/quake"));

    // Opt-in native script toggle runs eXo's own launch script instead.
    let mut script_req = req.clone();
    script_req.settings.exo_use_native_script = true;
    let script_plan = s
        .launch(&quake.app_name, &script_req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(
        script_plan.command.cwd.as_deref(),
        Some(exo.join("eXo/eXoDOS/!dos/quake").as_path())
    );
    assert_ne!(script_plan.command.program, dosbox);

    // Uninstalling with delete_files removes ONLY the extracted folder and keeps the .zip.
    s.uninstall(
        &quake.app_name,
        RemoveArgs {
            delete_files: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!exo.join("eXo/eXoDOS/quake").exists());
    assert!(exo.join("eXo/eXoDOS/Quake (1996).zip").is_file());
    let after = s.game(&quake.app_name).unwrap();
    assert!(!after.is_installed);
    assert!(after.installable);

    // Exercise prepare_dosbox_conf directly for coverage of option map.
    let mut opts = BTreeMap::new();
    opts.insert("fullscreen".to_string(), Value::Bool(false));
    let entry = s.entry(&quake.app_name).unwrap();
    let conf_path = prepare_dosbox_conf(
        entry.exo.as_ref().unwrap(),
        &base.join("tmpconf"),
        "q",
        &opts,
    )
    .unwrap();
    assert!(conf_path.is_file());
}

#[tokio::test]
async fn launches_all_five_new_exo_collections_and_native_script_fallback() {
    let base = crate::tests::test_dir("exo-new-collections-launch");
    let exo = base.join("eXoRoot");

    let dosbox = crate::tests::test_dosbox();
    let dosbox_x = crate::tests::test_dosbox_x();
    let box86 = crate::tests::test_86box();
    let gsplus = crate::tests::test_gsplus();
    let dreamm = crate::tests::test_dreamm();
    let gargoyle = crate::tests::test_gargoyle();

    // eXoWin9x (DOSBox-X + 86Box)
    touch(
        &exo.join("Data/Platforms/Windows 9x.xml"),
        br#"<LaunchBox>
  <Game>
    <Title>Connect4</Title>
    <Platform>Windows 9x</Platform>
    <ApplicationPath>eXo\eXoWin9x\!win9x\1995\Connect4 (1995)\Connect4 (1995).bat</ApplicationPath>
  </Game>
  <Game>
    <Title>Boso View Express</Title>
    <Platform>Windows 9x</Platform>
    <ApplicationPath>eXo\eXoWin9x\!win9x\1996\Boso View Express (1996)\Boso View Express (1996).bat</ApplicationPath>
  </Game>
</LaunchBox>"#,
    );
    touch(
        &exo.join("eXo/util/win9x.txt"),
        b"Connect4 (1995):x98.bat\nBoso View Express (1996):86Box.bat\n",
    );
    touch(
        &exo.join("eXo/eXoWin9x/!win9x/1995/Connect4 (1995)/Play.conf"),
        b"[autoexec]\nimgmount c .\\eXoWin9x\\1995\\Connect4 (1995)\\c.vhd\nboot c:\n",
    );
    touch(&exo.join("eXo/eXoWin9x/1995/Connect4 (1995)/c.vhd"), b"vhd");
    if cfg!(windows) {
        touch(
            &exo.join("eXo/eXoWin9x/!win9x/1995/Connect4 (1995)/Connect4 (1995).bat"),
            b"@echo off\n",
        );
    } else {
        touch(
            &exo.join("eXo/eXoWin9x/!win9x/1995/Connect4 (1995)/Connect4 (1995).command"),
            b"#!/bin/bash\n",
        );
    }

    touch(
        &exo.join("eXo/eXoWin9x/!win9x/1996/Boso View Express (1996)/play.cfg"),
        b"[Hard disks]\nhdd_01_fn = .\\boso.vhd\n",
    );
    touch(
        &exo.join("eXo/eXoWin9x/1996/Boso View Express (1996)/boso.vhd"),
        b"vhd",
    );
    std::fs::create_dir_all(exo.join("eXo/emulators/86Box/roms")).unwrap();

    // eXoAppleIIGS
    touch(
        &exo.join("Data/Platforms/Apple IIGS.xml"),
        br#"<LaunchBox>
  <Game>
    <Title>Arkanoid</Title>
    <Platform>Apple IIGS</Platform>
    <ApplicationPath>eXo\eXoAppleIIGS\!appleiigs\Arkanoid (1988)\Arkanoid (1988).bat</ApplicationPath>
  </Game>
</LaunchBox>"#,
    );
    touch(&exo.join("eXo/emulators/GSPlus/ROM3"), b"rom3");
    touch(
        &exo.join("eXo/eXoAppleIIGS/!appleiigs/Arkanoid (1988)/config.txt"),
        b"s5d1 = game.po\n",
    );
    touch(
        &exo.join("eXo/eXoAppleIIGS/Arkanoid (1988)/Game.po"),
        b"disk",
    );

    // eXoDREAMM (single nested folder unwrapped cleanly)
    touch(
        &exo.join("Data/Platforms/DREAMM.xml"),
        br#"<LaunchBox>
  <Game>
    <Title>Monkey Island</Title>
    <Platform>DREAMM</Platform>
    <ApplicationPath>eXo\eXoDREAMM\!dreamm\monkey\Monkey Island.bat</ApplicationPath>
  </Game>
</LaunchBox>"#,
    );
    touch(
        &exo.join("eXo/eXoDREAMM/monkey/MonkeyCD/MONKEY.000"),
        b"scumm",
    );

    // eXoIF
    touch(
        &exo.join("Data/Platforms/Interactive Fiction.xml"),
        br#"<LaunchBox>
  <Game>
    <Title>Zork I</Title>
    <Platform>Interactive Fiction</Platform>
    <ApplicationPath>eXo\eXoIF\!if\zork1\Zork I (1980).bat</ApplicationPath>
  </Game>
</LaunchBox>"#,
    );
    touch(&exo.join("eXo/eXoIF/zork1/zork1.z5"), b"z5");

    // RLP
    touch(
        &exo.join("Data/Platforms/Retro Learning Pack.xml"),
        br#"<LaunchBox>
  <Game>
    <Title>Oregon Trail</Title>
    <Platform>Retro Learning Pack</Platform>
    <ApplicationPath>eXo\RLP\!rlp\oregon\Oregon Trail (1990).bat</ApplicationPath>
  </Game>
</LaunchBox>"#,
    );
    touch(
        &exo.join("eXo/RLP/!rlp/oregon/dosbox.conf"),
        b"[autoexec]\nmount c .\\RLP\\oregon\nc:\nOREGON.EXE\n",
    );
    touch(&exo.join("eXo/RLP/oregon/OREGON.EXE"), b"MZ");

    let app = Arc::new(AppSettings {
        rom_folders: vec![exo.display().to_string()],
        ..Default::default()
    });
    let s = EmulationStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        base.join("config"),
        base.join("cache"),
    );
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    assert_eq!(s.games().len(), 6);

    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: base.join("game.log"),
    };

    // 1. eXoWin9x DOSBox-X uses `-conf` (single dash) + translated Play.conf.
    let c4 = s
        .games()
        .into_iter()
        .find(|g| g.title == "Connect4")
        .unwrap();
    let c4_plan = s
        .launch(&c4.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(c4_plan.command.program, dosbox_x);
    let c4_args: Vec<String> = c4_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(c4_args.iter().any(|a| a == "-conf"), "{c4_args:?}");
    let c4_conf = c4_args.last().unwrap();
    assert!(std::fs::read_to_string(c4_conf).unwrap().contains("c.vhd"));

    // Opt-in native script fallback works on eXoWin9x.
    let mut script_req = req.clone();
    script_req.settings.exo_use_native_script = true;
    let c4_script = s
        .launch(&c4.app_name, &script_req, OpContext::detached())
        .await
        .unwrap();
    assert_ne!(c4_script.command.program, dosbox_x);

    // 2. eXoWin9x 86Box auto-selects 86box and passes --config, --vmpath, --rompath.
    let boso = s
        .games()
        .into_iter()
        .find(|g| g.title == "Boso View Express")
        .unwrap();
    let boso_plan = s
        .launch(&boso.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(boso_plan.command.program, box86);
    let boso_args: Vec<String> = boso_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(boso_args.iter().any(|a| a == "--config"), "{boso_args:?}");
    assert!(boso_args.iter().any(|a| a == "--vmpath"), "{boso_args:?}");
    assert!(boso_args.iter().any(|a| a == "--rompath"), "{boso_args:?}");

    // 3. eXoAppleIIGS launches GSplus with `-cfg <derived>` containing `g_status_enable = 0`.
    let ark = s
        .games()
        .into_iter()
        .find(|g| g.title == "Arkanoid")
        .unwrap();
    let ark_plan = s
        .launch(&ark.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(ark_plan.command.program, gsplus);
    let ark_args: Vec<String> = ark_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(ark_args.iter().any(|a| a == "-cfg"), "{ark_args:?}");
    let gs_cfg = std::fs::read_to_string(ark_args.last().unwrap()).unwrap();
    assert!(gs_cfg.contains("g_status_enable = 0"), "{gs_cfg}");
    assert!(gs_cfg.contains("Game.po"), "{gs_cfg}");
    assert!(gs_cfg.contains("ROM3"), "{gs_cfg}");

    // 4. eXoDREAMM passes unwrapped game folder to DREAMM.
    let mi = s
        .games()
        .into_iter()
        .find(|g| g.title == "Monkey Island")
        .unwrap();
    let mi_plan = s
        .launch(&mi.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(mi_plan.command.program, dreamm);
    assert!(
        mi_plan
            .command
            .args
            .last()
            .unwrap()
            .to_string_lossy()
            .ends_with("MonkeyCD")
    );

    // 5. eXoIF passes story file to Gargoyle.
    let zork = s.games().into_iter().find(|g| g.title == "Zork I").unwrap();
    let zork_plan = s
        .launch(&zork.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(zork_plan.command.program, gargoyle);
    assert!(
        zork_plan
            .command
            .args
            .last()
            .unwrap()
            .to_string_lossy()
            .ends_with("zork1.z5")
    );

    // 6. RLP launches via DOSBox Staging with translated conf.
    let rlp = s
        .games()
        .into_iter()
        .find(|g| g.title == "Oregon Trail")
        .unwrap();
    let rlp_plan = s
        .launch(&rlp.app_name, &req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(rlp_plan.command.program, dosbox);
}
