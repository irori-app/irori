use super::*;

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn no_overrides() -> HashMap<PathBuf, String> {
    HashMap::new()
}

#[test]
fn detects_amiga_whdload_lha_without_extracting() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let amiga_lha = roms.join("amiga/Sensible World of Soccer (Europe).lha");
    let loose_lha = roms.join("loose/Turrican II (Europe).lha");
    touch(&amiga_lha, b"\x20\x00-lh5-whdload-payload");
    touch(&loose_lha, b"\x20\x00-lh5-whdload-payload");

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let mut got: Vec<(&str, &str, PathBuf)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str(), e.path.clone()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("amiga", "Sensible World of Soccer", amiga_lha),
            ("amiga", "Turrican II", loose_lha),
        ]
    );
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn labeled_m3u_playlists_hide_referenced_disks() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(
        &roms.join("amiga/Beneath a Steel Sky.m3u"),
        b"#SAVEDISK:SaveDisk\n\
          Beneath a Steel Sky (Disk 1).adf|Disk 1\n\
          ./disks/Beneath a Steel Sky (Disk 2).adf | Disk 2\n",
    );
    touch(&roms.join("amiga/Beneath a Steel Sky (Disk 1).adf"), b"x");
    touch(
        &roms.join("amiga/disks/Beneath a Steel Sky (Disk 2).adf"),
        b"x",
    );
    touch(&roms.join("amiga/Lemmings.adf"), b"x");

    touch(
        &roms.join("atarist/Dungeon Master.m3u"),
        b"#BOOTA\nDungeon Master (Disk 1).st|Boot Disk\nDungeon Master (Disk 2).st|Data Disk\n",
    );
    touch(&roms.join("atarist/Dungeon Master (Disk 1).st"), b"x");
    touch(&roms.join("atarist/Dungeon Master (Disk 2).st"), b"x");

    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    let mut paths: Vec<PathBuf> = found
        .entries
        .iter()
        .map(|e| e.path.strip_prefix(&roms).unwrap().to_path_buf())
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            PathBuf::from("amiga/Beneath a Steel Sky.m3u"),
            PathBuf::from("amiga/Lemmings.adf"),
            PathBuf::from("atarist/Dungeon Master.m3u"),
        ]
    );
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn loose_multi_disk_amiga_set_groups_with_generated_m3u_and_gamecube_keeps_disc1() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let d1 = roms
        .join("amiga")
        .join("Secret of Monkey Island (Europe) (Disk 1 of 2).adf");
    let d2 = roms
        .join("amiga")
        .join("Secret of Monkey Island (Europe) (Disk 2 of 2).adf");
    touch(&d1, b"disk1");
    touch(&d2, b"disk2");

    let gc1 = roms
        .join("gamecube")
        .join("Tales of Symphonia (USA) (Disc 1).rvz");
    let gc2 = roms
        .join("gamecube")
        .join("Tales of Symphonia (USA) (Disc 2).rvz");
    touch(&gc1, b"RVZ\x01");
    touch(&gc2, b"RVZ\x01");

    let playlists = dir.path().join("playlists");
    let found = scan(
        std::slice::from_ref(&roms),
        &no_overrides(),
        &ScanCache::new(),
        &playlists,
        &|_| {},
    );
    assert_eq!(found.entries.len(), 2, "{:?}", found.entries);

    let amiga = found.entries.iter().find(|e| e.system == "amiga").unwrap();
    assert_eq!(amiga.title, "Secret of Monkey Island");
    assert_eq!(amiga.discs, vec![d1.clone(), d2.clone()]);
    assert_eq!(amiga.path.extension().and_then(|e| e.to_str()), Some("m3u"));
    let m3u = std::fs::read_to_string(&amiga.path).unwrap();
    assert_eq!(m3u, format!("{}\n{}\n", d1.display(), d2.display()));

    let gc = found
        .entries
        .iter()
        .find(|e| e.system == "gamecube")
        .unwrap();
    assert_eq!(gc.title, "Tales of Symphonia");
    assert_eq!(gc.discs, vec![gc1.clone(), gc2]);
    assert_eq!(gc.path, gc1);
}

#[test]
fn disambiguates_c64_tap_vs_zx_spectrum_tap_and_reclassifies_stale_cache() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let mut c64_bytes = b"C64-TAPE-RAW\x01\x00\x00\x00".to_vec();
    c64_bytes.resize(64, 0);
    let loose_c64 = roms.join("loose/Wizball.tap");
    let misplaced_c64 = roms.join("zxspectrum/Misplaced C64.tap");
    let zx_tap = roms.join("zxspectrum/Manic Miner.tap");
    touch(&loose_c64, &c64_bytes);
    touch(&misplaced_c64, &c64_bytes);
    touch(&zx_tap, b"\x13\x00\x00ManicMiner");

    let meta = std::fs::metadata(&loose_c64).unwrap();
    let mtime = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut stale = ScanCache::new();
    stale.insert(
        loose_c64.clone(),
        Seen {
            size: meta.len(),
            mtime,
            system: Some("zxspectrum".into()),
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
    let mut got: Vec<(&str, &str)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str()))
        .collect();
    got.sort();
    assert_eq!(got, [("c64", "Wizball"), ("zxspectrum", "Manic Miner")]);
    assert_eq!(found.cache[&loose_c64].system.as_deref(), Some("c64"));
    assert_eq!(found.cache[&loose_c64].rules, DETECTION_RULES);
    assert_eq!(found.cache[&misplaced_c64].system, None);
}

#[test]
fn disambiguates_atari800_cas_vs_msx_cas_and_reclassifies_stale_cache() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    let mut atari_cas = b"FUJI\x00\x00\x00\x00".to_vec();
    atari_cas.resize(64, 0);
    let mut msx_cas = vec![0x1f, 0xa6, 0xde, 0xba, 0xcc, 0x13, 0x7d, 0x74];
    msx_cas.resize(64, 0);

    let loose_atari = roms.join("loose/Boulder Dash.cas");
    let loose_msx = roms.join("loose/Penguin Adventure.cas");
    touch(&loose_atari, &atari_cas);
    touch(&loose_msx, &msx_cas);

    let meta = std::fs::metadata(&loose_atari).unwrap();
    let mtime = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut stale = ScanCache::new();
    stale.insert(
        loose_atari.clone(),
        Seen {
            size: meta.len(),
            mtime,
            system: Some("msx".into()),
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
    let mut got: Vec<(&str, &str)> = found
        .entries
        .iter()
        .map(|e| (e.system.as_str(), e.title.as_str()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [("atari800", "Boulder Dash"), ("msx", "Penguin Adventure")]
    );
    assert_eq!(
        found.cache[&loose_atari].system.as_deref(),
        Some("atari800")
    );
    assert_eq!(found.cache[&loose_atari].rules, DETECTION_RULES);
}

#[test]
fn scans_wave2_systems_from_es_de_folders_and_loose_pcfx_cue() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");

    touch(&roms.join("pcfx/Team Innocent (Japan).chd"), b"MComprHD");
    touch(&roms.join("intellivision/Astrosmash (World).int"), b"x");
    touch(&roms.join("intellivision/B-17 Bomber (USA).rom"), b"x");
    touch(&roms.join("odyssey2/KC Munchkin (USA).bin"), b"x");
    touch(&roms.join("videopac/Satellite Attack (Europe).bin"), b"x");
    touch(&roms.join("pokemini/Pokemon Party Mini (USA).min"), b"x");
    touch(&roms.join("atari800/Star Raiders (USA).atr"), b"x");
    touch(&roms.join("atarixe/Ballblazer (USA).xex"), b"x");
    touch(&roms.join("amiga/Shadow of the Beast (Europe).adf"), b"x");
    touch(&roms.join("amiga1200/Banshee (Europe).lha"), b"x");
    touch(&roms.join("c64/Last Ninja (USA).d64"), b"x");
    touch(&roms.join("atarist/Xenon 2 (Europe).st"), b"x");

    let mut pcfx_sec0 = vec![0u8; 2048];
    pcfx_sec0[..15].copy_from_slice(b"PC-FX:Hu_CD-ROM");
    touch(&roms.join("loose/Battle Heat (Japan).bin"), &pcfx_sec0);
    touch(
        &roms.join("loose/Battle Heat (Japan).cue"),
        b"FILE \"Battle Heat (Japan).bin\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n",
    );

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
            ("amiga", "Banshee"),
            ("amiga", "Shadow of the Beast"),
            ("atari800", "Ballblazer"),
            ("atari800", "Star Raiders"),
            ("atarist", "Xenon 2"),
            ("c64", "Last Ninja"),
            ("intellivision", "Astrosmash"),
            ("intellivision", "B-17 Bomber"),
            ("odyssey2", "KC Munchkin"),
            ("odyssey2", "Satellite Attack"),
            ("pcfx", "Battle Heat"),
            ("pcfx", "Team Innocent"),
            ("pokemini", "Pokemon Party Mini"),
        ]
    );
    assert_eq!(found.unrecognized, 0);
}

#[test]
fn scans_vsmile_game_and_watch_pc98_rpg_maker_and_model3() {
    let dir = tempfile::tempdir().unwrap();
    let roms = dir.path().join("roms");
    touch(&roms.join("vsmile/Alphabet Park Adventure (USA).bin"), b"x");
    touch(&roms.join("gameandwatch/Ball.mgw"), b"x");
    touch(&roms.join("pc98/Touhou Reiiden.hdi"), b"x");
    touch(&roms.join("rpgmaker/Yume Nikki/RPG_RT.ldb"), b"x");
    touch(&roms.join("rpgmaker/Yume Nikki/RPG_RT.exe"), b"x");
    touch(&roms.join("rpgmaker/Yume Nikki/Map0001.lmu"), b"x");
    touch(&roms.join("model3/scud.zip"), b"x");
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
    got.sort_unstable();
    assert_eq!(
        got,
        [
            ("gameandwatch", "Ball"),
            ("model3", "scud"),
            ("pc98", "Touhou Reiiden"),
            ("rpgmaker", "Yume Nikki"),
            ("vsmile", "Alphabet Park Adventure"),
        ]
    );
    let rpg = found.entries.iter().find(|e| e.system == "rpgmaker");
    assert!(rpg.is_some_and(|e| e.path.ends_with("RPG_RT.ldb")));
}
