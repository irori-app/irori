use super::*;

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn no_overrides() -> HashMap<PathBuf, String> {
    HashMap::new()
}

#[test]
fn scans_dreamcast_vita_and_switch_games() {
    use irori_engines::sfo;
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    // A GD-ROM dump: the `.gdi` owns its tracks, quoted names included.
    let gdi = "3\n1 0 4 2352 track01.bin 0\n2 756 0 2352 \"track 02.raw\" 0\n\
               3 45000 4 2352 track03.bin 0\n";
    touch(
        &roms.join("dreamcast/Shenmue (USA)/Shenmue (USA).gdi"),
        gdi.as_bytes(),
    );
    for track in ["track01.bin", "track 02.raw", "track03.bin"] {
        touch(&roms.join("dreamcast/Shenmue (USA)").join(track), b"x");
    }
    touch(&roms.join("Sega Dreamcast/Ikaruga (Japan).cdi"), b"x");
    // Vita3K's own app folder: each game is its title id's folder.
    touch(&roms.join("ux0/app/PCSE00000/eboot.bin"), b"x");
    touch(
        &roms.join("ux0/app/PCSE00000/sce_sys/param.sfo"),
        &sfo::build(&[("TITLE", "Gravity Rush"), ("TITLE_ID", "PCSE00000")]),
    );
    touch(&roms.join("switch/Some Game [0100000000010000].nsp"), b"x");
    touch(&roms.join("loose/Other Game.xci"), b"x");

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let mut got: Vec<(&str, &str, String)> = found
        .entries
        .iter()
        .map(|e| {
            let file = e.path.file_name().unwrap().to_string_lossy().into_owned();
            (e.system.as_str(), e.title.as_str(), file)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("dreamcast", "Ikaruga", "Ikaruga (Japan).cdi".to_string()),
            ("dreamcast", "Shenmue", "Shenmue (USA).gdi".to_string()),
            ("psvita", "Gravity Rush", "eboot.bin".to_string()),
            ("switch", "Other Game", "Other Game.xci".to_string()),
            (
                "switch",
                "Some Game",
                "Some Game [0100000000010000].nsp".to_string()
            ),
        ]
    );
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn scans_systems_discs_and_folder_games() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(&roms.join("SNES/Chrono Trigger (USA).sfc"), b"x");
    touch(&roms.join("SNES/notes.txt"), b"x");
    touch(&roms.join("loose/Metroid Fusion (USA).gba"), b"x");
    // A disc game with its tracks, and a two-disc game.
    touch(
        &roms.join("PS1/Vagrant Story (USA).cue"),
        b"FILE \"Vagrant Story (USA).bin\" BINARY\n",
    );
    touch(&roms.join("PS1/Vagrant Story (USA).bin"), b"x");
    touch(&roms.join("PS1/Final Fantasy VII (USA) (Disc 1).chd"), b"x");
    touch(&roms.join("PS1/Final Fantasy VII (USA) (Disc 2).chd"), b"x");
    // DOS folders and a ScummVM folder.
    touch(&roms.join("DOS/Commander Keen/KEEN1.EXE"), b"MZ");
    touch(&roms.join("DOS/Commander Keen/SETUP.EXE"), b"MZ");
    touch(&roms.join("ScummVM/Monkey Island/MONKEY.000"), b"x");
    touch(
        &roms.join("PS3/Demon's Souls/PS3_GAME/USRDIR/EBOOT.BIN"),
        b"x",
    );
    touch(&roms.join("PS3/Empty Folder/readme.txt"), b"x");
    // PS5 dumps are named by title id; `param.json` names the game.
    touch(&roms.join("PS5/PPSA00000/eboot.bin"), b"\x7fELF");
    touch(
        &roms.join("PS5/PPSA00000/sce_sys/param.json"),
        br#"{"localizedParameters": {"en-US": {"titleName": "Zone of Test"}}}"#,
    );
    touch(&roms.join("MAME/pacman.zip"), b"PK");
    touch(&roms.join("PS1/unknown.zip"), b"PK");
    touch(&roms.join("other/mystery.iso"), &[0u8; 64]);

    let playlists = dir.path().join("playlists");
    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &playlists,
        &|_| {},
    );
    let titles: Vec<(&str, &str)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str()))
        .collect();
    assert_eq!(
        titles,
        [
            ("snes", "Chrono Trigger"),
            ("dos", "Commander Keen"),
            ("ps3", "Demon's Souls"),
            ("psx", "Final Fantasy VII"),
            ("gba", "Metroid Fusion"),
            ("scummvm", "Monkey Island"),
            ("arcade", "pacman"),
            ("psx", "unknown"),
            ("psx", "Vagrant Story"),
            ("ps5", "Zone of Test"),
        ]
    );
    let ff7 = &found.entries[3];
    assert_eq!(ff7.discs.len(), 2);
    assert_eq!(ff7.path.extension().unwrap(), "m3u");
    let playlist = std::fs::read_to_string(&ff7.path).unwrap();
    assert!(playlist.contains("(Disc 1).chd\n") && playlist.contains("(Disc 2).chd\n"));
    assert!(found.entries[1].path.ends_with("KEEN1.EXE"));
    assert_eq!(found.entries[0].tags, ["USA"]);
    assert_eq!(found.unrecognized, 1);

    // A rescan reuses detections and keeps ids stable.
    let again = scan(&[roms], &no_overrides(), &found.cache, &playlists, &|_| {});
    let ids = |s: &Scanned| {
        s.entries
            .iter()
            .map(|e| e.app_name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&again), ids(&found));
    assert_eq!(again.unrecognized, 1);
}

#[test]
fn names_playstation_folder_games_from_param_sfo() {
    use irori_engines::sfo;
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(&roms.join("PS3/BLUS30443/PS3_GAME/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("PS3/BLUS30443/PS3_GAME/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Demon's Souls™"), ("TITLE_ID", "BLUS30443")]),
    );
    touch(&roms.join("PS3/Flower (USA)/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("PS3/Flower (USA)/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Flower")]),
    );
    touch(
        &roms.join("PS3/Collection/BCES00001/PS3_GAME/USRDIR/EBOOT.BIN"),
        b"x",
    );
    touch(
        &roms.join("PS3/Collection/BCES00001/PS3_GAME/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Nested\nGame")]),
    );
    touch(&roms.join("PS3/PS3_GAME/USRDIR/EBOOT.BIN"), b"x");
    touch(&roms.join("PS4/CUSA00572/eboot.bin"), b"x");
    touch(
        &roms.join("PS4/CUSA00572/sce_sys/param.sfo"),
        &sfo::build(&[("TITLE", "Sample Quest")]),
    );
    touch(&roms.join("PS4/CUSA00001/eboot.bin"), b"x");
    touch(&roms.join("PS4/CUSA00001/sce_sys/param.sfo"), b"\0PSF");

    let playlists = dir.path().join("playlists");
    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &playlists,
        &|_| {},
    );
    let got: Vec<(&str, &str, &str)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str(), e.stem.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("ps4", "CUSA00001", "CUSA00001"),
            ("ps3", "Demon's Souls", "Demon's Souls"),
            ("ps3", "Flower", "Flower (USA)"),
            ("ps3", "Nested Game", "Nested Game"),
            ("ps3", "PS3 GAME", "PS3_GAME"),
            ("ps4", "Sample Quest", "Sample Quest"),
        ]
    );
    let flower = &found.entries[2];
    assert_eq!(flower.tags, ["USA"]);
    let nested = &found.entries[3];
    assert!(nested.path.ends_with("BCES00001/PS3_GAME/USRDIR/EBOOT.BIN"));

    let before = found.entries[0].app_name.clone();
    touch(
        &roms.join("PS4/CUSA00001/sce_sys/param.sfo"),
        &sfo::build(&[("TITLE", "Fixed Title")]),
    );
    let again = scan(&[roms], &no_overrides(), &found.cache, &playlists, &|_| {});
    let fixed = again.entries.iter().find(|e| e.app_name == before).unwrap();
    assert_eq!(fixed.title, "Fixed Title");
}

#[test]
fn names_es_de_playstation_folders_from_their_name() {
    use irori_engines::sfo;
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    // ES-DE names each game folder after its game, with the system's
    // extension; its PARAM.SFO title is often careless.
    let disgaea = roms
        .join("PS3")
        .join("Disgaea 3 - Absence of Justice (USA).ps3");
    touch(&disgaea.join("PS3_GAME/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &disgaea.join("PS3_GAME/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Disgaea3")]),
    );
    // No region in the name: the title is the whole name.
    touch(&roms.join("PS3/Flower.PS3/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("PS3/Flower.PS3/PARAM.SFO"),
        &sfo::build(&[("TITLE", "flOwer (TM)")]),
    );
    // A folder named by its title id keeps the PARAM.SFO title.
    touch(&roms.join("PS3/BLUS30443/PS3_GAME/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("PS3/BLUS30443/PS3_GAME/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Demon's Souls")]),
    );
    touch(&roms.join("PS4/Bloodborne (Europe).ps4/eboot.bin"), b"x");
    touch(
        &roms.join("PS4/Bloodborne (Europe).ps4/sce_sys/param.sfo"),
        &sfo::build(&[("TITLE", "BLOODBORNE")]),
    );

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let got: Vec<(&str, &str, &str, Vec<String>)> = found
        .entries
        .iter()
        .map(|e| {
            let tags = e.tags.clone();
            (e.system.as_str(), e.title.as_str(), e.stem.as_str(), tags)
        })
        .collect();
    let usa = vec!["USA".to_owned()];
    let europe = vec!["Europe".to_owned()];
    assert_eq!(
        got,
        [
            ("ps4", "Bloodborne", "Bloodborne (Europe)", europe),
            ("ps3", "Demon's Souls", "Demon's Souls", vec![]),
            (
                "ps3",
                "Disgaea 3 - Absence of Justice",
                "Disgaea 3 - Absence of Justice (USA)",
                usa
            ),
            ("ps3", "Flower", "Flower", vec![]),
        ]
    );
    // The id still comes from the folder's path, as before, so playtime,
    // favourites and custom titles stay with the game.
    assert_eq!(found.entries[2].app_name, app_name_of("ps3", &disgaea));
}

#[test]
fn finds_playstation_3_disc_images_and_dumps() {
    use irori_engines::{iso9660, sfo};
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let sfo_of = |title: &str| sfo::build(&[("TITLE", title), ("CATEGORY", "DG")]);
    let ps3_iso = |title: &str| {
        iso9660::build(&[
            ("PS3_DISC.SFB", b".SFB"),
            ("PS3_GAME/PARAM.SFO", &sfo_of(title)),
            ("PS3_GAME/USRDIR/EBOOT.BIN", b"SCE"),
        ])
    };
    touch(&roms.join("PS3/BLUS30443.iso"), &ps3_iso("Demon's Souls"));
    touch(&roms.join("PS3/Discs/Flower (USA).iso"), &ps3_iso("Flower"));
    touch(&roms.join("Mixed/BCES00001.iso"), &ps3_iso("Mixed Disc"));
    touch(
        &roms.join("Mixed/Patapon.iso"),
        &iso9660::build(&[("UMD_DATA.BIN", b"x"), ("PSP_GAME/PARAM.SFO", b"x")]),
    );
    touch(
        &roms.join("Mixed/ps2.iso"),
        &iso9660::build(&[("SYSTEM.CNF", b"BOOT2 = cdrom0:SLUS_200.62;1")]),
    );
    touch(&roms.join("Mixed/mystery.iso"), &[0u8; 64]);
    touch(&roms.join("Games/BLES00001/PS3_DISC.SFB"), b".SFB");
    touch(
        &roms.join("Games/BLES00001/PS3_GAME/USRDIR/EBOOT.BIN"),
        b"x",
    );
    touch(
        &roms.join("Games/BLES00001/PS3_GAME/PARAM.SFO"),
        &sfo_of("Extracted Disc"),
    );
    touch(&roms.join("dev_hdd0/game/NPUB30001/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("dev_hdd0/game/NPUB30001/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Installed Game"), ("CATEGORY", "HG")]),
    );
    touch(&roms.join("dev_hdd0/game/BLUS30443/USRDIR/EBOOT.BIN"), b"x");
    touch(
        &roms.join("dev_hdd0/game/BLUS30443/PARAM.SFO"),
        &sfo::build(&[("TITLE", "Demon's Souls"), ("CATEGORY", "GD")]),
    );

    let playlists = dir.path().join("playlists");
    let mut old = ScanCache::new();
    let mixed = roms.join("Mixed/BCES00001.iso");
    let meta = std::fs::metadata(&mixed).unwrap();
    old.insert(
        mixed.clone(),
        Seen {
            size: meta.len(),
            mtime: meta
                .modified()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            system: None,
            rules: 0,
            hint: None,
            reason: None,
        },
    );
    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &old,
        &playlists,
        &|_| {},
    );
    let got: Vec<(&str, &str, PathBuf)> = found
        .entries
        .iter()
        .map(|e| {
            let path = e.path.strip_prefix(&roms).unwrap().to_path_buf();
            (e.system.as_str(), e.title.as_str(), path)
        })
        .collect();
    let want: Vec<(&str, &str, PathBuf)> = [
        ("ps3", "Demon's Souls", "PS3/BLUS30443.iso"),
        (
            "ps3",
            "Extracted Disc",
            "Games/BLES00001/PS3_GAME/USRDIR/EBOOT.BIN",
        ),
        ("ps3", "Flower", "PS3/Discs/Flower (USA).iso"),
        (
            "ps3",
            "Installed Game",
            "dev_hdd0/game/NPUB30001/USRDIR/EBOOT.BIN",
        ),
        ("ps3", "Mixed Disc", "Mixed/BCES00001.iso"),
        ("psp", "Patapon", "Mixed/Patapon.iso"),
        ("ps2", "ps2", "Mixed/ps2.iso"),
    ]
    .iter()
    .map(|(s, t, p)| (*s, *t, p.split('/').collect::<PathBuf>()))
    .collect();
    assert_eq!(got, want);
    assert_eq!(found.entries[2].stem, "Flower (USA)");
    assert_eq!(found.entries[2].tags, ["USA"]);
    assert_eq!(found.unrecognized, 1);
    assert_eq!(
        found.cache[&mixed].system.as_deref(),
        Some("ps3"),
        "an old detection is redone"
    );
}

#[test]
fn scans_redump_no_intro_tree_reports_unrecognized_and_applies_folder_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("Rom/CHD");
    touch(
        &roms.join("Nintendo GameCube/USA/Samurai Jack (USA).rvz"),
        b"RVZ\x01",
    );
    touch(
        &roms.join("Sony Playstation/USA/Castlevania.chd"),
        b"MComprHD",
    );
    touch(&roms.join("Sony Playstation 2/Japan/ICO.chd"), b"MComprHD");
    touch(&roms.join("Sega Dreamcast/USA/Shenmue.chd"), b"MComprHD");
    touch(&roms.join("Sega CD/USA/Sonic CD.chd"), b"MComprHD");
    touch(
        &roms.join("Sega Saturn/Improvements/Nights.chd"),
        b"MComprHD",
    );
    touch(&roms.join("NEC TurboGrafx 16/USA/Rondo.chd"), b"MComprHD");
    touch(&roms.join("Panasonic 3DO/USA/Road Rash.chd"), b"MComprHD");
    touch(
        &roms.join("Philips CD-i/Europe/Burn Cycle.chd"),
        b"MComprHD",
    );
    touch(&roms.join("SNK NeoGeo CD/Metal Slug.chd"), b"MComprHD");
    touch(
        &roms.join("Nintendo - Super Nintendo Entertainment System/Chrono Trigger (USA).zip"),
        b"PK",
    );
    // Unrecognised folder with ambiguous `.rvz` and unhinted `.zip`.
    let custom_dir = roms.join("My Custom Set");
    touch(&custom_dir.join("Unknown Disc.rvz"), b"bad");
    touch(&custom_dir.join("Unknown Pack.zip"), b"PK");

    let playlists = dir.path().join("playlists");
    let first = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &playlists,
        &|_| {},
    );
    let systems_found: HashSet<&str> = first.entries.iter().map(|e| e.system.as_str()).collect();
    for expected in [
        "gamecube",
        "psx",
        "ps2",
        "dreamcast",
        "segacd",
        "saturn",
        "pcecd",
        "3do",
        "cdi",
        "neogeocd",
        "snes",
    ] {
        assert!(
            systems_found.contains(expected),
            "missing system {expected} in {systems_found:?}"
        );
    }
    assert_eq!(first.unrecognized, 2);
    let custom_report = first
        .folders
        .iter()
        .find(|f| f.path == custom_dir)
        .expect("custom subfolder reported");
    assert_eq!(custom_report.unrecognized_ambiguous, 1);
    assert_eq!(custom_report.unrecognized_no_folder_system, 1);

    // Applying a per-folder override invalidates cached `None` results for that folder.
    let mut overrides = HashMap::new();
    overrides.insert(custom_dir.clone(), "gamecube".to_string());
    let second = scan(
        std::slice::from_ref(&roms),
        &overrides,
        &first.cache,
        &playlists,
        &|_| {},
    );
    assert_eq!(second.unrecognized, 0);
    assert!(
        second
            .entries
            .iter()
            .any(|e| e.system == "gamecube" && e.title == "Unknown Disc")
    );
    let overridden_report = second
        .folders
        .iter()
        .find(|f| f.path == custom_dir)
        .expect("overridden folder stays visible in report");
    assert!(overridden_report.overridden);
    assert_eq!(
        overridden_report.resolved_system.as_deref(),
        Some("gamecube")
    );
}

#[test]
fn layout_folders_never_name_games() {
    let ps3 = systems::get("ps3").unwrap();
    let top = Path::new("/roms/PS3");
    let at = |p: &str| naming_folder(ps3, Path::new(p), top).to_path_buf();
    assert_eq!(at("/roms/PS3/BLUS30443"), Path::new("/roms/PS3/BLUS30443"));
    assert_eq!(
        at("/roms/PS3/Folklore/PS3_GAME"),
        Path::new("/roms/PS3/Folklore")
    );
    assert_eq!(
        at("/roms/PS3/Folklore/ps3_game/USRDIR"),
        Path::new("/roms/PS3/Folklore")
    );
    assert_eq!(at("/roms/PS3/PS3_GAME"), Path::new("/roms/PS3/PS3_GAME"));
}

#[test]
fn picks_dos_programs() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("Doom");
    touch(&game.join("INSTALL.EXE"), b"MZ");
    touch(&game.join("DOOM.EXE"), b"MZ");
    touch(&game.join("GO.BAT"), b"x");
    assert!(dos_program(&game).unwrap().ends_with("DOOM.EXE"));
    let conf = dir.path().join("Quake");
    touch(&conf.join("QUAKE.EXE"), b"MZ");
    touch(&conf.join("dosbox.conf"), b"[autoexec]");
    assert!(dos_program(&conf).unwrap().ends_with("dosbox.conf"));
    let nested = dir.path().join("Duke");
    touch(&nested.join("DUKE3D/DUKE3D.EXE"), b"MZ");
    assert!(dos_program(&nested).unwrap().ends_with("DUKE3D/DUKE3D.EXE"));
}

#[test]
fn skips_tar_archives_even_with_stale_cache_and_keeps_iso_gz() {
    let dir = tempfile::tempdir().unwrap();
    let downloads = dir.path().join("Downloads");
    let tarball = downloads.join("homelab-kit-fenix-latest.tar.gz");
    let iso_gz = downloads.join("Shadow of the Colossus (USA).iso.gz");
    touch(&tarball, b"\x1f\x8b\x08\x00tar");
    touch(&iso_gz, b"\x1f\x8b\x08\x00iso");

    let meta = std::fs::metadata(&tarball).unwrap();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let mut stale_cache = ScanCache::new();
    stale_cache.insert(
        tarball.clone(),
        Seen {
            size: meta.len(),
            mtime,
            system: Some("ps2".to_string()),
            rules: 5,
            hint: None,
            reason: None,
        },
    );

    let found = scan(
        std::slice::from_ref(&downloads),
        &no_overrides(),
        &stale_cache,
        &dir.path().join("playlists"),
        &|_| {},
    );
    assert_eq!(found.entries.len(), 1, "{:?}", found.entries);
    assert_eq!(found.entries[0].system, "ps2");
    assert_eq!(found.entries[0].path, iso_gz);
    assert_eq!(found.cache[&tarball].system, None);
    assert_eq!(found.cache[&tarball].rules, DETECTION_RULES);
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn playlists_own_discs_in_subfolders() {
    // ES-DE's layout for multi-disk games: the `.m3u` sits in the system
    // folder and lists disks kept in a subfolder.
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(
        &roms.join("x68000/Akumajou Dracula.m3u"),
        b"./dim/Akumajou Dracula (Disk 1 of 2).dim\ndim\\Akumajou Dracula (Disk 2 of 2).dim\n",
    );
    touch(
        &roms.join("x68000/dim/Akumajou Dracula (Disk 1 of 2).dim"),
        b"x",
    );
    touch(
        &roms.join("x68000/dim/Akumajou Dracula (Disk 2 of 2).dim"),
        b"x",
    );
    touch(&roms.join("x68000/dim/Cyber Core.dim"), b"x");
    // The same with the disks in a hidden folder, as in Amstrad CPC sets.
    touch(
        &roms.join("amstradcpc/3D Pool (1989).m3u"),
        b".3D Pool (1989)/3D Pool (1989)(Disk 1 of 2).dsk\n\
          .3D Pool (1989)/3D Pool (1989)(Disk 2 of 2).dsk\n",
    );
    for disk in ["Disk 1 of 2", "Disk 2 of 2"] {
        touch(
            &roms.join(format!(
                "amstradcpc/.3D Pool (1989)/3D Pool (1989)({disk}).dsk"
            )),
            b"MV - CPCEMU Disk-File",
        );
    }
    let playlists = dir.path().join("playlists");

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &playlists,
        &|_| {},
    );
    let mut paths: Vec<_> = found
        .entries
        .iter()
        .map(|e| e.path.strip_prefix(&roms).unwrap().to_path_buf())
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            PathBuf::from("amstradcpc/3D Pool (1989).m3u"),
            PathBuf::from("x68000/Akumajou Dracula.m3u"),
            PathBuf::from("x68000/dim/Cyber Core.dim"),
        ]
    );
    let pool = found.entries.iter().find(|e| e.system == "amstradcpc");
    assert_eq!(pool.unwrap().title, "3D Pool");
}

#[test]
fn stale_cache_reclassifies_amstrad_cpc_disks_under_new_detection_rules() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let disk = roms.join("Gryzor.dsk");
    let mut bytes = b"EXTENDED CPC DSK File\r\nDisk-Info\r\n".to_vec();
    bytes.resize(512, 0);
    touch(&disk, &bytes);
    let meta = std::fs::metadata(&disk).unwrap();
    let mtime = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut stale = ScanCache::new();
    stale.insert(
        disk.clone(),
        Seen {
            size: meta.len(),
            mtime,
            system: Some("apple2gs".into()),
            rules: DETECTION_RULES - 1,
            hint: None,
            reason: None,
        },
    );

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &stale,
        &dir.path().join("playlists"),
        &|_| {},
    );
    assert_eq!(found.entries.len(), 1);
    assert_eq!(found.entries[0].system, "amstradcpc");
    assert_eq!(found.cache[&disk].rules, DETECTION_RULES);
}

#[test]
fn scans_pce_hucards_and_supergrafx_roms_including_es_de_folder() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(&roms.join("pcengine/Bonk's Adventure (USA).pce"), b"x");
    touch(&roms.join("supergrafx/Ghouls'n Ghosts (Japan).sgx"), b"x");
    touch(&roms.join("supergrafx/Aldynes (Japan).zip"), b"PK");
    touch(&roms.join("loose/1941 - Counter Attack (Japan).sgx"), b"x");

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let mut got: Vec<(&str, &str)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("pce", "1941 - Counter Attack"),
            ("pce", "Aldynes"),
            ("pce", "Bonk's Adventure"),
            ("pce", "Ghouls'n Ghosts"),
        ]
    );
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn scans_nested_scummvm_version_folders_and_stops_at_game_data() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let indy = roms.join("scummvm/Indiana Jones and the Fate of Atlantis (Multi-Platform)");
    touch(&indy.join(".DS_Store"), b"hidden");
    touch(
        &indy.join("Indiana Jones and the Fate of Atlantis (DOS CD)/ATLANTIS.000"),
        b"dos",
    );
    touch(
        &indy.join("Indiana Jones and the Fate of Atlantis (DOS CD)/extras/manual.txt"),
        b"manual",
    );
    touch(
        &indy.join("Indiana Jones and the Fate of Atlantis (Amiga)/ATLANTIS.000"),
        b"amiga",
    );
    let iceman = roms.join("scummvm/Codename Iceman (Multi-Platform)/Codename Iceman (DOS)");
    touch(&iceman.join("RESOURCE.001"), b"dos");
    // Empty grouping folder produces no entry.
    std::fs::create_dir_all(roms.join("scummvm/Empty (Multi-Platform)/Empty Sub")).unwrap();

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let mut got: Vec<(&str, Vec<String>, String)> = found
        .entries
        .iter()
        .map(|e| {
            (
                e.title.as_str(),
                e.tags.clone(),
                e.path.file_name().unwrap().to_string_lossy().into_owned(),
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            (
                "Codename Iceman",
                vec!["DOS".to_string()],
                "Codename Iceman (DOS)".to_string(),
            ),
            (
                "Indiana Jones and the Fate of Atlantis",
                vec!["Amiga".to_string()],
                "Indiana Jones and the Fate of Atlantis (Amiga)".to_string(),
            ),
            (
                "Indiana Jones and the Fate of Atlantis",
                vec!["DOS CD".to_string()],
                "Indiana Jones and the Fate of Atlantis (DOS CD)".to_string(),
            ),
        ]
    );
    // `extras/` inside the DOS CD folder must not appear as a separate game.
    assert_eq!(found.entries.len(), 3);
}
