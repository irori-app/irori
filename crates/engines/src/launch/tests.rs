use super::*;

#[test]
fn engines_without_a_build_here_say_where_they_run() {
    let _root = crate::test_root("no-build");
    let anyps5 = crate::engine("anyps5").unwrap();
    let mac = Host {
        os: Os::Macos,
        arch: "aarch64",
    };
    let e = EngineUnavailable::no_build(&anyps5, mac).unwrap();
    assert_eq!(
        e.reason,
        Unavailable::NoBuild {
            hosts: vec!["linux-x86_64".into(), "windows-x86_64".into()]
        }
    );
    assert!(e.to_string().contains("runs on linux-x86_64"));
    let linux = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    assert!(EngineUnavailable::no_build(&anyps5, linux).is_none());
    // MAME is only detected: Irori downloads it nowhere.
    let mame = crate::engine("mame").unwrap();
    let e = EngineUnavailable::no_build(&mame, linux).unwrap();
    assert_eq!(e.reason, Unavailable::NoBuild { hosts: Vec::new() });
}

fn installation(engine: &str, origin: Origin, program: &Path) -> Installation {
    Installation {
        engine: engine.into(),
        origin,
        version: (origin == Origin::Managed).then(|| "1.0".to_string()),
        program: program.to_path_buf(),
        flatpak: (origin == Origin::Flatpak).then(|| format!("org.example.{engine}")),
        dir: None,
        size: 0,
    }
}

#[test]
fn resolves_pins_defaults_and_reports_missing_versions() {
    let _ = crate::test_root("resolve");
    let m = crate::engine("duckstation").unwrap();
    let a = installation("duckstation", Origin::Managed, Path::new("/a"));
    let b = installation("duckstation", Origin::System, Path::new("/b"));
    let installs = vec![a, b];
    assert_eq!(
        resolve(&m, &installs, None, None).unwrap().id(),
        "managed:1.0"
    );
    assert_eq!(
        resolve(&m, &installs, None, Some("system")).unwrap().id(),
        "system"
    );
    assert_eq!(
        resolve(&m, &installs, Some("system"), Some("managed:1.0"))
            .unwrap()
            .id(),
        "system"
    );
    let e = resolve(&m, &installs, Some("managed:0.9"), None).unwrap_err();
    assert_eq!(e.pinned.as_deref(), Some("0.9"));
    assert!(e.to_string().contains("DuckStation 0.9"));
    assert!(resolve(&m, &[], None, None).is_err());
}

#[test]
fn standalone_command_follows_the_template() {
    let root = crate::test_root("launch-standalone");
    let rom = root.join("psx/Game (USA).cue");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"FILE").unwrap();
    let m = crate::engine("duckstation").unwrap();
    let program = root.join("duckstation");
    let inst = installation("duckstation", Origin::System, &program);
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: rom.clone(),
            system: "psx".into(),
        },
        core: None,
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: false,
    })
    .unwrap();
    assert_eq!(spec.program, program);
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["-batch", "-fullscreen", "--", rom.to_str().unwrap()]);
    assert_eq!(spec.cwd.as_deref(), rom.parent());

    let mut off = values.clone();
    off.insert("fullscreen".into(), Value::Bool(false));
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: rom.clone(),
            system: "psx".into(),
        },
        core: None,
        values: &off,
        bios: &BiosIndex::default(),
        own_settings: false,
    })
    .unwrap();
    assert!(!spec.args.iter().any(|a| a == "-fullscreen"));
}

#[test]
fn retroarch_needs_its_core_and_flatpaks_see_the_rom_folder() {
    let root = crate::test_root("launch-retroarch");
    let rom = root.join("roms/snes/Game.sfc");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"x").unwrap();
    let m = crate::engine("retroarch").unwrap();
    let inst = installation("retroarch", Origin::Flatpak, Path::new("flatpak"));
    let values = m.option_values(&BTreeMap::new());
    let game = GameFile {
        path: rom.clone(),
        system: "snes".into(),
    };
    let input = LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &game,
        core: Some("snes9x"),
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: false,
    };
    let err = command(&input).unwrap_err();
    let missing = EngineMissing::of(&err).expect("typed");
    assert_eq!(missing.core.as_deref(), Some("snes9x"));

    let Some(file) = crate::retroarch::core_file("snes9x") else {
        return;
    };
    let cores = crate::retroarch::cores_dir();
    std::fs::create_dir_all(&cores).unwrap();
    std::fs::write(cores.join(file), b"core").unwrap();
    let spec = command(&input).unwrap();
    assert_eq!(spec.program, PathBuf::from("flatpak"));
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args[0], "run");
    assert!(args.contains(&format!("--filesystem={}", rom.parent().unwrap().display())));
    let id = args
        .iter()
        .position(|a| a == "org.example.retroarch")
        .unwrap();
    assert_eq!(args[id + 1], "--config");
    assert!(args.contains(&"-L".to_string()));
    assert!(args.contains(&"--fullscreen".to_string()));
    assert_eq!(args.last().unwrap(), rom.to_str().unwrap());
    let cfg = std::fs::read_to_string(crate::retroarch::home().join("retroarch.cfg")).unwrap();
    assert!(cfg.contains("system_directory = "));
}

#[test]
fn dosbox_runs_the_program_and_scummvm_detects_the_folder() {
    let root = crate::test_root("launch-folders");
    let game = root.join("dos/KEEN");
    std::fs::create_dir_all(&game).unwrap();
    let exe = game.join("KEEN1.EXE");
    std::fs::write(&exe, b"MZ").unwrap();
    let m = crate::engine("dosbox-staging").unwrap();
    let inst = installation(
        "dosbox-staging",
        Origin::System,
        Path::new("/usr/bin/dosbox"),
    );
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: exe.clone(),
            system: "dos".into(),
        },
        core: None,
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: false,
    })
    .unwrap();
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--fullscreen", exe.to_str().unwrap(), "-exit"]);

    let m = crate::engine("scummvm").unwrap();
    let inst = installation("scummvm", Origin::System, Path::new("/usr/bin/scummvm"));
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: game.clone(),
            system: "scummvm".into(),
        },
        core: None,
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: false,
    })
    .unwrap();
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args.last().unwrap(), "--auto-detect");
    assert_eq!(args[args.len() - 2], format!("--path={}", game.display()));
    assert_eq!(spec.cwd.as_deref(), Some(game.as_path()));
}

#[test]
fn doom_source_ports_pass_iwad_and_fullscreen_cvar() {
    let wad = Path::new("/roms/doom/DOOM2.WAD");
    for engine in ["uzdoom", "gzdoom"] {
        assert_eq!(
            args_of(engine, "doom", wad, &[]),
            ["+fullscreen", "1", "-iwad", "/roms/doom/DOOM2.WAD"]
        );
        assert_eq!(
            args_of(engine, "doom", wad, &[("fullscreen", Value::Bool(false))]),
            ["+fullscreen", "0", "-iwad", "/roms/doom/DOOM2.WAD"]
        );
    }
}

/// The arguments `engine` gets for `rom` with the options in `set`.
fn args_of(engine: &str, system: &str, rom: &Path, set: &[(&str, Value)]) -> Vec<String> {
    let m = crate::engine(engine).unwrap();
    let inst = installation(engine, Origin::System, Path::new("/usr/bin/emu"));
    let set: BTreeMap<String, Value> = set
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    let values = m.option_values(&set);
    command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: rom.to_path_buf(),
            system: system.into(),
        },
        core: None,
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: false,
    })
    .unwrap()
    .args
    .iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect()
}

#[test]
fn dreamcast_vita_and_switch_engines_follow_their_templates() {
    let root = crate::test_root("launch-dc-vita-switch");
    let gdi = root.join("dreamcast/Shenmue (USA)/Shenmue.gdi");
    let vita = root.join("ux0/app/PCSE00000/eboot.bin");
    let nsp = root.join("switch/Game [0100000000010000].nsp");
    for file in [&gdi, &vita, &nsp] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"x").unwrap();
    }
    assert_eq!(
        args_of("flycast", "dreamcast", &gdi, &[]),
        ["-config", "window:fullscreen=yes", gdi.to_str().unwrap()]
    );
    // Vita3K runs an installed game by its title id, the folder's name;
    // the game is never passed as a path, which would install it again.
    assert_eq!(
        args_of(
            "vita3k",
            "psvita",
            &vita,
            &[("fullscreen", Value::Bool(false))]
        ),
        ["--installed-path", "PCSE00000"]
    );
    assert_eq!(
        args_of("ryujinx", "switch", &nsp, &[]),
        ["--fullscreen", nsp.to_str().unwrap()]
    );
}

#[test]
fn n64_ds_and_ps1_engines_follow_their_templates() {
    let root = crate::test_root("launch-more-engines");
    let n64 = root.join("n64/Game (USA).z64");
    let nds = root.join("nds/Game.nds");
    let psx = root.join("psx/Game.cue");
    for rom in [&n64, &nds, &psx] {
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(rom, b"x").unwrap();
    }
    let n64s = n64.to_str().unwrap();

    assert_eq!(
        args_of("gopher64", "n64", &n64, &[]),
        ["--fullscreen", n64s]
    );
    assert_eq!(
        args_of(
            "gopher64",
            "n64",
            &n64,
            &[
                ("fullscreen", Value::Bool(false)),
                ("widescreen", Value::Bool(true))
            ]
        ),
        ["--widescreen", n64s]
    );

    assert_eq!(
        args_of("mupen64plus", "n64", &n64, &[]),
        ["--fullscreen", "--noosd", n64s]
    );
    assert_eq!(
        args_of(
            "mupen64plus",
            "n64",
            &n64,
            &[
                ("fullscreen", Value::Bool(false)),
                ("onscreen_messages", Value::Bool(true))
            ]
        ),
        ["--windowed", "--osd", n64s]
    );

    assert_eq!(args_of("m64py", "n64", &n64, &[]), [n64s]);

    assert_eq!(
        args_of("epsxe", "psx", &psx, &[]),
        ["-nogui", "-loadbin", psx.to_str().unwrap()]
    );
    assert_eq!(
        args_of("epsxe", "psx", &psx, &[("boot_logo", Value::Bool(true))]),
        ["-nogui", "-slowboot", "-loadbin", psx.to_str().unwrap()]
    );
}

#[test]
fn options_of_other_hosts_add_nothing() {
    let root = crate::test_root("launch-host-options");
    let nds = root.join("nds/Game.nds");
    std::fs::create_dir_all(nds.parent().unwrap()).unwrap();
    std::fs::write(&nds, b"x").unwrap();
    let ndss = nds.to_str().unwrap().to_string();
    // DeSmuME's full-screen flag exists only in its Windows build; the
    // Linux build refuses flags it doesn't know.
    let expected: Vec<String> = if Os::current() == Os::Windows {
        vec!["--windowed-fullscreen".into(), ndss]
    } else {
        vec![ndss]
    };
    assert_eq!(args_of("desmume", "nds", &nds, &[]), expected);

    // Neither branch of a condition on an option that doesn't apply.
    let template: Vec<Arg> = serde_json::from_str(
        r#"[{"if": "x", "args": ["--on"]}, {"unless": "x", "args": ["--off"]}, "{rom}"]"#,
    )
    .unwrap();
    let vars = Vars {
        rom: "r".into(),
        rom_dir: String::new(),
        rom_dir_name: String::new(),
        home: String::new(),
        engine_home: String::new(),
        engine_dir: String::new(),
        xdg_data: String::new(),
    };
    let mut out = Vec::new();
    expand_args(&template, &BTreeMap::new(), &vars, &mut out);
    assert_eq!(out, [OsString::from("r")]);
}
