use std::io::Write as _;

use super::*;
use crate::chd::{SECTOR, TrackKind, builder};

#[test]
fn reads_ps5_titles_from_param_json() {
    let json = r#"{"titleId": "PPSA00000", "localizedParameters": {
        "defaultLanguage": "fr-FR",
        "en-US": {"titleName": "Sample Game"},
        "fr-FR": {"titleName": "Jeu d'exemple"}}}"#;
    assert_eq!(title_of_param_json(json).as_deref(), Some("Jeu d'exemple"));
    let no_default = r#"{"localizedParameters": {
        "de-DE": {"titleName": "Beispiel"}, "en-US": {"titleName": " Sample "}}}"#;
    assert_eq!(title_of_param_json(no_default).as_deref(), Some("Sample"));
    let first = r#"{"localizedParameters": {"ja-JP": {"titleName": "サンプル"}}}"#;
    assert_eq!(title_of_param_json(first).as_deref(), Some("サンプル"));
    assert!(title_of_param_json(r#"{"localizedParameters": {}}"#).is_none());
    assert!(title_of_param_json("not json").is_none());

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("sce_sys")).unwrap();
    std::fs::write(dir.path().join("sce_sys/param.json"), json).unwrap();
    let ps5 = get("ps5").unwrap();
    assert_eq!(
        folder_title(ps5, dir.path()).as_deref(),
        Some("Jeu d'exemple")
    );
    assert!(folder_title(get("ps4").unwrap(), dir.path()).is_none());
}

#[test]
fn folders_named_after_their_game_give_no_title_file_title() {
    let dir = tempfile::tempdir().unwrap();
    let ps3 = get("ps3").unwrap();
    assert_eq!(
        ps3.named_folder_stem("Disgaea 3 (USA).PS3"),
        Some("Disgaea 3 (USA)")
    );
    assert_eq!(ps3.named_folder_stem("Flower.ps3"), Some("Flower"));
    for name in [
        "BLUS30443",
        "Flower (USA)",
        "Bloodborne.ps4",
        ".ps3",
        " .ps3",
    ] {
        assert_eq!(ps3.named_folder_stem(name), None, "{name}");
    }
    assert_eq!(
        get("ps4").unwrap().named_folder_stem("Bloodborne.ps4"),
        Some("Bloodborne")
    );
    assert_eq!(get("ps5").unwrap().named_folder_stem("Astro.ps5"), None);

    let game = dir.path().join("Disgaea 3 (USA).ps3");
    std::fs::create_dir_all(game.join("PS3_GAME")).unwrap();
    std::fs::write(
        game.join("PS3_GAME/PARAM.SFO"),
        sfo::build(&[("TITLE", "Disgaea3")]),
    )
    .unwrap();
    assert!(folder_title(ps3, &game).is_none());
}

#[test]
fn reads_ps3_and_ps4_titles_from_param_sfo() {
    let dir = tempfile::tempdir().unwrap();
    let ps3 = get("ps3").unwrap();
    let ps4 = get("ps4").unwrap();

    // A disc dump keeps the file in `PS3_GAME`.
    let disc = dir.path().join("BLUS30443");
    std::fs::create_dir_all(disc.join("PS3_GAME")).unwrap();
    std::fs::write(
        disc.join("PS3_GAME/PARAM.SFO"),
        sfo::build(&[("TITLE", "Demon's Souls")]),
    )
    .unwrap();
    assert_eq!(folder_title(ps3, &disc).as_deref(), Some("Demon's Souls"));

    // A `PS3_GAME` folder or a PSN game has it at the top.
    let psn = dir.path().join("NPUB30001");
    std::fs::create_dir_all(&psn).unwrap();
    std::fs::write(psn.join("PARAM.SFO"), sfo::build(&[("TITLE", "Flower")])).unwrap();
    assert_eq!(folder_title(ps3, &psn).as_deref(), Some("Flower"));

    let ps4_game = dir.path().join("CUSA00572");
    std::fs::create_dir_all(ps4_game.join("sce_sys")).unwrap();
    std::fs::write(
        ps4_game.join("sce_sys/param.sfo"),
        sfo::build(&[("TITLE", "Sample Quest"), ("TITLE_ID", "CUSA00572")]),
    )
    .unwrap();
    assert_eq!(
        folder_title(ps4, &ps4_game).as_deref(),
        Some("Sample Quest")
    );
    assert!(folder_title(ps3, &ps4_game).is_none());

    // Damaged and oversized files name nothing.
    let broken = dir.path().join("CUSA00001");
    std::fs::create_dir_all(broken.join("sce_sys")).unwrap();
    std::fs::write(broken.join("sce_sys/param.sfo"), b"\0PSF garbage").unwrap();
    assert!(folder_title(ps4, &broken).is_none());
    let mut huge = sfo::build(&[("TITLE", "Too Big")]);
    huge.resize(TITLE_FILE_MAX as usize + 1, 0);
    std::fs::write(broken.join("sce_sys/param.sfo"), huge).unwrap();
    assert!(folder_title(ps4, &broken).is_none());

    assert!(ps3.is_layout_folder("ps3_game") && ps3.is_layout_folder("USRDIR"));
    assert!(ps4.is_layout_folder("sce_sys") && !ps4.is_layout_folder("CUSA00572"));
}

#[test]
fn catalog_is_consistent() {
    let ids: Vec<&str> = all().iter().map(|s| s.id.as_str()).collect();
    for (i, id) in ids.iter().enumerate() {
        assert!(!ids[..i].contains(id), "duplicate system {id}");
    }
    for s in all() {
        assert!(!s.engines.is_empty(), "{} has no engine", s.id);
        assert!(!s.extensions.is_empty(), "{} has no extensions", s.id);
        for ext in &s.extensions {
            assert_eq!(ext, &ext.to_ascii_lowercase());
        }
        for file in &s.bios.files {
            for md5 in &file.md5 {
                assert_eq!(md5.len(), 32, "{}: {}", s.id, file.name);
                assert_eq!(md5, &md5.to_ascii_lowercase());
            }
        }
        for rule in s.headers.iter().chain(&s.not_headers) {
            assert!(
                !rule.bytes().is_empty(),
                "{} has an empty header rule",
                s.id
            );
        }
    }
}

/// DOOM's standalone IWAD files detect as DOOM, PWAD mods are skipped, and
/// Wii channel `.wad` packages still detect as Wii (#207, #253).
#[test]
fn doom_wads_are_disambiguated_from_wii_packages() {
    let dir = tempfile::tempdir().unwrap();
    let wii = get("wii").unwrap();
    let doom = get("doom").unwrap();

    let iwad = dir.path().join("doom2.wad");
    std::fs::write(&iwad, b"IWAD\x40\0\0\0").unwrap();
    assert_eq!(detect(&iwad, None).map(|s| s.id.as_str()), Some("doom"));
    assert_eq!(
        detect(&iwad, Some(doom)).map(|s| s.id.as_str()),
        Some("doom")
    );
    assert!(detect(&iwad, Some(wii)).is_none(), "IWAD in a Wii folder");

    let pwad = dir.path().join("mod.wad");
    std::fs::write(&pwad, b"PWAD\x02\0\0\0").unwrap();
    assert!(detect(&pwad, None).is_none(), "PWAD globally");
    assert!(detect(&pwad, Some(doom)).is_none(), "PWAD in a DOOM folder");
    assert!(detect(&pwad, Some(wii)).is_none(), "PWAD in a Wii folder");

    let package = dir.path().join("channel.wad");
    std::fs::write(&package, b"\0\0\0\x20Is\0\0").unwrap();
    assert_eq!(detect(&package, None).map(|s| s.id.as_str()), Some("wii"));
    assert_eq!(
        detect(&package, Some(wii)).map(|s| s.id.as_str()),
        Some("wii")
    );
    assert!(
        detect(&package, Some(doom)).is_none(),
        "Wii WAD in a DOOM folder"
    );
}

#[test]
fn folder_only_systems_need_their_folder() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("pacman.zip");
    std::fs::write(&zip, b"PK").unwrap();
    assert!(detect(&zip, None).is_none());
    assert_eq!(detect(&zip, by_folder("MAME")).unwrap().id, "arcade");
    assert!(by_extension("zip").is_empty());
    let ps3 = get("ps3").unwrap();
    assert!(ps3.folder_games && !ps3.folder_main.is_empty());
}

#[test]
fn recognises_disc_images_by_their_marker_files() {
    let dir = tempfile::tempdir().unwrap();
    let ps3 = dir.path().join("BLUS30443.iso");
    let sfo = sfo::build(&[("TITLE", "Demon's Souls™")]);
    std::fs::write(
        &ps3,
        iso9660::build(&[("PS3_DISC.SFB", b".SFB"), ("PS3_GAME/PARAM.SFO", &sfo)]),
    )
    .unwrap();
    // Wherever it sits, also in another system's folder.
    assert_eq!(detect(&ps3, None).unwrap().id, "ps3");
    assert_eq!(detect(&ps3, by_folder("PS2")).unwrap().id, "ps3");
    let system = get("ps3").unwrap();
    assert_eq!(image_title(system, &ps3).as_deref(), Some("Demon's Souls"));

    let psp = dir.path().join("game.iso");
    std::fs::write(&psp, iso9660::build(&[("UMD_DATA.BIN", b"x")])).unwrap();
    assert_eq!(detect(&psp, None).unwrap().id, "psp");

    // PS2 ISO with `SYSTEM.CNF` naming `BOOT2 = ...` is recognised globally too.
    let ps2 = dir.path().join("ps2.iso");
    std::fs::write(
        &ps2,
        iso9660::build(&[("SYSTEM.CNF", b"BOOT2 = cdrom0:\\SLUS_200.01;1\n")]),
    )
    .unwrap();
    assert_eq!(detect(&ps2, None).unwrap().id, "ps2");
    assert_eq!(detect(&ps2, by_folder("PS2")).unwrap().id, "ps2");
    assert!(image_title(system, &ps2).is_none());

    // An ISO without any marker needs a folder hint.
    let plain = dir.path().join("plain.iso");
    std::fs::write(&plain, iso9660::build(&[("README.TXT", b"hi")])).unwrap();
    assert!(detect(&plain, None).is_none());
    assert_eq!(detect(&plain, by_folder("PS2")).unwrap().id, "ps2");
}

#[test]
fn new_systems_resolve_from_es_de_folders_and_extensions() {
    for (folder, system) in [
        ("zxspectrum", "zxspectrum"),
        ("atari5200", "atari5200"),
        ("vectrex", "vectrex"),
        ("x68000", "x68000"),
        ("naomi", "naomi"),
        ("naomi2", "naomi"),
        ("atomiswave", "naomi"),
        ("xbox360", "xbox360"),
        ("Microsoft - Xbox 360", "xbox360"),
    ] {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some(system),
            "folder {folder}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    for (file, system) in [
        ("Manic Miner.tzx", "zxspectrum"),
        ("Pac-Man.a52", "atari5200"),
        ("Mine Storm.vec", "vectrex"),
        ("Castlevania.dim", "x68000"),
    ] {
        let path = dir.path().join(file);
        std::fs::write(&path, [0u8; 64]).unwrap();
        assert_eq!(
            detect(&path, None).map(|s| s.id.as_str()),
            Some(system),
            "{file}"
        );
    }
    // Romset archives and discs claim nothing outside their own folder.
    let zip = dir.path().join("Ikaruga.zip");
    std::fs::write(&zip, [0u8; 64]).unwrap();
    assert_eq!(
        detect(&zip, by_folder("naomi")).map(|s| s.id.as_str()),
        Some("naomi")
    );
    let iso = dir.path().join("Halo 3.iso");
    std::fs::write(&iso, [0u8; 64]).unwrap();
    assert_eq!(
        detect(&iso, by_folder("xbox360")).map(|s| s.id.as_str()),
        Some("xbox360")
    );
    assert_ne!(detect(&iso, None).map(|s| s.id.as_str()), Some("xbox360"));
}

#[test]
fn amstrad_cpc_disks_are_told_from_apple_iigs_disks() {
    for folder in ["amstradcpc", "Amstrad - CPC", "gx4000"] {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some("amstradcpc"),
            "folder {folder}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        let mut data = bytes.to_vec();
        data.resize(512, 0);
        std::fs::write(&path, data).unwrap();
        path
    };
    let extended = file(
        "Gryzor (1987).dsk",
        b"EXTENDED CPC DSK File\r\nDisk-Info\r\n",
    );
    let standard = file(
        "Head over Heels.dsk",
        b"MV - CPCEMU Disk-File\r\nDisk-Info\r\n",
    );
    let tape = file("Batman.cdt", b"ZXTape!\x1a");
    let raw = file("Prince of Persia.dsk", &[0x01, 0x38, 0xb0]);
    let id = |path: &Path, hint| detect(path, hint).map(|s| s.id.as_str());
    assert_eq!(id(&extended, None), Some("amstradcpc"));
    assert_eq!(id(&standard, None), Some("amstradcpc"));
    assert_eq!(id(&tape, None), Some("amstradcpc"));
    // A headerless disk is Apple IIGS only in its own folder.
    assert_eq!(id(&raw, by_folder("apple2gs")), Some("apple2gs"));
    assert_eq!(id(&raw, None), None);
    // An Amstrad disk in an Apple IIGS folder is not an Apple IIGS game.
    assert_eq!(id(&extended, by_folder("apple2gs")), None);
}

#[test]
fn es_de_folder_names_name_their_systems() {
    for (folder, system) in [
        ("pcenginecd", "pcecd"),
        ("tg-cd", "pcecd"),
        ("supergrafx", "pce"),
        ("cdimono1", "cdi"),
        ("megadrivejp", "genesis"),
        ("megacdjp", "segacd"),
        ("saturnjp", "saturn"),
        ("neogeocdjp", "neogeocd"),
        ("sega32xjp", "32x"),
        ("sega32xna", "32x"),
        ("snesna", "snes"),
        ("mark3", "sms"),
        ("multivision", "sg1000"),
        ("wonderswancolor", "wonderswan"),
        ("cps", "arcade"),
    ] {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some(system),
            "ES-DE folder {folder}"
        );
    }
}

#[test]
fn folders_name_systems_including_redump_and_no_intro() {
    let cases = [
        ("SNES", "snes"),
        ("Mega_Drive", "genesis"),
        ("PlayStation 1", "psx"),
        ("Nintendo GameCube", "gamecube"),
        ("Nintendo - GameCube", "gamecube"),
        ("Sony Playstation", "psx"),
        ("Sony Playstation 2", "ps2"),
        ("Sony - PlayStation 2", "ps2"),
        ("Sega Dreamcast", "dreamcast"),
        ("Sega CD", "segacd"),
        ("Sega - Mega CD & Sega CD", "segacd"),
        ("Sega Saturn", "saturn"),
        ("NEC TurboGrafx 16", "pce"),
        ("NEC - PC Engine CD & TurboGrafx CD", "pcecd"),
        ("Panasonic 3DO", "3do"),
        ("Philips CD-i", "cdi"),
        ("SNK NeoGeo CD", "neogeocd"),
        ("Nintendo - Super Nintendo Entertainment System", "snes"),
        ("Nintendo - Game Boy Advance", "gba"),
        ("Nintendo - Nintendo 64", "n64"),
        ("Sega - Mega Drive - Genesis", "genesis"),
        ("Sega - 32X", "32x"),
        ("Sega - SG-1000", "sg1000"),
        ("Atari - 2600", "atari2600"),
        ("Atari - 7800", "atari7800"),
        ("Atari - Lynx", "lynx"),
        ("Atari - Jaguar", "jaguar"),
        ("Nintendo - Virtual Boy", "virtualboy"),
        ("Bandai - WonderSwan", "wonderswan"),
        ("SNK - Neo Geo Pocket", "ngp"),
        ("Microsoft - MSX", "msx"),
        ("Coleco - ColecoVision", "coleco"),
    ];
    for (folder, want) in cases {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some(want),
            "folder {folder}"
        );
    }
    for non_system in [
        "Music",
        "USA",
        "Japan",
        "Improvements",
        "Translations",
        "CD",
        "64",
    ] {
        assert!(
            by_folder(non_system).is_none(),
            "{non_system} must not match a system"
        );
    }
}

#[test]
fn detects_rvz_and_wia_headers_at_container_offsets() {
    let dir = tempfile::tempdir().unwrap();

    // Real RVZ layout: `RVZ\x01` at 0x00, disc_type at 0x48, disc header copy at 0x58.
    let mut gc_rvz = vec![0u8; 256];
    gc_rvz[0..4].copy_from_slice(b"RVZ\x01");
    gc_rvz[0x48..0x4c].copy_from_slice(&1u32.to_be_bytes());
    gc_rvz[0x58..0x5e].copy_from_slice(b"GJCE8P");
    gc_rvz[0x74..0x78].copy_from_slice(&[0xc2, 0x33, 0x9f, 0x3d]);
    let gc_path = dir.path().join("Samurai Jack.rvz");
    std::fs::write(&gc_path, &gc_rvz).unwrap();
    assert_eq!(detect(&gc_path, None).unwrap().id, "gamecube");

    let mut wii_rvz = vec![0u8; 256];
    wii_rvz[0..4].copy_from_slice(b"WIA\x01");
    wii_rvz[0x48..0x4c].copy_from_slice(&2u32.to_be_bytes());
    wii_rvz[0x70..0x74].copy_from_slice(&[0x5d, 0x1c, 0x9e, 0xa3]);
    let wii_path = dir.path().join("Mario Galaxy.wia");
    std::fs::write(&wii_path, &wii_rvz).unwrap();
    assert_eq!(detect(&wii_path, None).unwrap().id, "wii");
}

#[test]
fn detects_genesis_bin_without_misclassifying_other_bins_as_ps2() {
    let dir = tempfile::tempdir().unwrap();
    let mut genesis_rom = vec![0u8; 512];
    genesis_rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    let sonic = dir.path().join("Sonic.bin");
    std::fs::write(&sonic, &genesis_rom).unwrap();
    assert_eq!(detect(&sonic, None).unwrap().id, "genesis");

    let mut space_sega = vec![0u8; 512];
    space_sega[0x100..0x110].copy_from_slice(b" SEGA GENESIS   ");
    let streets = dir.path().join("Streets.bin");
    std::fs::write(&streets, &space_sega).unwrap();
    assert_eq!(detect(&streets, None).unwrap().id, "genesis");

    // Stray BIOS or random `.bin` outside a system folder must not become PS2.
    let bios = dir.path().join("scph5501.bin");
    std::fs::write(&bios, vec![0xaa; 512]).unwrap();
    assert!(detect(&bios, None).is_none());
    assert_eq!(detect(&bios, by_folder("PS2")).unwrap().id, "ps2");
}

#[test]
fn detects_single_rom_zips_without_false_positive_arcade_zips() {
    let dir = tempfile::tempdir().unwrap();
    let make_zip = |name: &str, entries: &[(&str, &[u8])]| {
        let path = dir.path().join(name);
        let file = std::fs::File::create(&path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (entry_name, bytes) in entries {
            zw.start_file(*entry_name, opts).unwrap();
            zw.write_all(bytes).unwrap();
        }
        zw.finish().unwrap();
        path
    };

    let snes_zip = make_zip(
        "Chrono Trigger (USA).zip",
        &[
            ("Chrono Trigger (USA).sfc", b"rom"),
            ("readme.txt", b"info"),
        ],
    );
    assert_eq!(detect(&snes_zip, None).unwrap().id, "snes");

    let mut md = vec![0u8; 512];
    md[0x100..0x104].copy_from_slice(b"SEGA");
    let md_zip = make_zip("Sonic (USA).zip", &[("Sonic (USA).bin", &md)]);
    assert_eq!(detect(&md_zip, None).unwrap().id, "genesis");

    // Multi-file zips outside an arcade folder stay unrecognized (no false positives on ordinary zips).
    let backup_zip = make_zip("backup.zip", &[("file1.dat", b"1"), ("file2.dat", b"2")]);
    assert!(detect(&backup_zip, None).is_none());
    assert_eq!(detect(&backup_zip, by_folder("MAME")).unwrap().id, "arcade");
}

#[test]
fn detects_chd_discs_by_content_when_folder_has_no_hint() {
    let dir = tempfile::tempdir().unwrap();
    let t1_m1 = b"TRACK:1 TYPE:MODE1_RAW SUBTYPE:NONE FRAMES:24 PAD:0 PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0";

    // Sega CD
    let mut scd = vec![[0u8; SECTOR]; 20];
    scd[0][..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    let scd_path = dir.path().join("sonic_cd.chd");
    std::fs::write(
        &scd_path,
        builder::build_cd_chd(&scd, TrackKind::Mode1Raw, *b"cdzl", &[(*b"CHT2", t1_m1)]),
    )
    .unwrap();
    assert_eq!(detect(&scd_path, None).unwrap().id, "segacd");

    // Sega Saturn
    let mut sat = vec![[0u8; SECTOR]; 20];
    sat[0][..16].copy_from_slice(b"SEGA SEGASATURN ");
    let sat_path = dir.path().join("nights.chd");
    std::fs::write(
        &sat_path,
        builder::build_cd_chd(&sat, TrackKind::Mode1Raw, *b"cdzl", &[(*b"CHT2", t1_m1)]),
    )
    .unwrap();
    assert_eq!(detect(&sat_path, None).unwrap().id, "saturn");

    // Dreamcast GD-ROM (`CHGD`)
    let dc_path = dir.path().join("shenmue.chd");
    std::fs::write(
        &dc_path,
        builder::build_cd_chd(
            &vec![[0u8; SECTOR]; 8],
            TrackKind::Mode1Raw,
            *b"cdzl",
            &[(*b"CHGD", t1_m1)],
        ),
    )
    .unwrap();
    assert_eq!(detect(&dc_path, None).unwrap().id, "dreamcast");

    // 3DO
    let mut tdo = vec![[0u8; SECTOR]; 20];
    tdo[0][..7].copy_from_slice(&[0x01, 0x5a, 0x5a, 0x5a, 0x5a, 0x5a, 0x01]);
    let tdo_path = dir.path().join("road_rash.chd");
    std::fs::write(
        &tdo_path,
        builder::build_cd_chd(&tdo, TrackKind::Mode1Raw, *b"cdzl", &[(*b"CHT2", t1_m1)]),
    )
    .unwrap();
    assert_eq!(detect(&tdo_path, None).unwrap().id, "3do");

    // Philips CD-i
    let mut cdi = vec![[0u8; SECTOR]; 20];
    cdi[16][0] = 1;
    cdi[16][1..6].copy_from_slice(b"CD-I ");
    let cdi_path = dir.path().join("zelda_cdi.chd");
    std::fs::write(
        &cdi_path,
        builder::build_cd_chd(&cdi, TrackKind::Mode2Raw, *b"cdzl", &[(*b"CHT2", b"TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:20 PAD:0 PREGAP:0 PGTYPE:MODE2 PGSUB:NONE POSTGAP:0\0")]),
    )
    .unwrap();
    assert_eq!(detect(&cdi_path, None).unwrap().id, "cdi");

    // PS1 vs PS2 vs PSP vs Neo Geo CD via ISO9660 inside CHD
    let to_sectors = |iso_bytes: &[u8]| -> Vec<[u8; SECTOR]> {
        iso_bytes
            .chunks(SECTOR)
            .map(|c| {
                let mut s = [0u8; SECTOR];
                s[..c.len()].copy_from_slice(c);
                s
            })
            .collect()
    };

    let ps1_iso = iso9660::build(&[("SYSTEM.CNF", b"BOOT = cdrom:\\SLUS_007.70;1\n")]);
    let ps1_path = dir.path().join("mgs.chd");
    std::fs::write(
        &ps1_path,
        builder::build_cd_chd(
            &to_sectors(&ps1_iso),
            TrackKind::Mode2Raw,
            *b"cdzl",
            &[(*b"CHT2", b"TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:32 PAD:0 PREGAP:0 PGTYPE:MODE2 PGSUB:NONE POSTGAP:0\0")],
        ),
    )
    .unwrap();
    assert_eq!(detect(&ps1_path, None).unwrap().id, "psx");

    let ps2_iso = iso9660::build(&[("SYSTEM.CNF", b"BOOT2 = cdrom0:\\SLUS_200.01;1\n")]);
    let ps2_path = dir.path().join("ffx.chd");
    std::fs::write(
        &ps2_path,
        builder::build_dvd_chd(&to_sectors(&ps2_iso), *b"zlib", &[(*b"DVD ", b"")]),
    )
    .unwrap();
    assert_eq!(detect(&ps2_path, None).unwrap().id, "ps2");

    let psp_iso = iso9660::build(&[("UMD_DATA.BIN", b"ULUS-10001")]);
    let psp_path = dir.path().join("lumines.chd");
    std::fs::write(
        &psp_path,
        builder::build_dvd_chd(&to_sectors(&psp_iso), *b"zstd", &[(*b"DVD ", b"")]),
    )
    .unwrap();
    assert_eq!(detect(&psp_path, None).unwrap().id, "psp");

    let ngcd_iso = iso9660::build(&[("IPL.TXT", b"GAME.PRG,0,0\r\n")]);
    let ngcd_path = dir.path().join("metal_slug.chd");
    std::fs::write(
        &ngcd_path,
        builder::build_cd_chd(
            &to_sectors(&ngcd_iso),
            TrackKind::Mode1Raw,
            *b"cdzl",
            &[(*b"CHT2", t1_m1)],
        ),
    )
    .unwrap();
    assert_eq!(detect(&ngcd_path, None).unwrap().id, "neogeocd");

    // PC Engine CD sitting inside `NEC TurboGrafx 16` folder resolves to `pcecd`.
    let mut pce_secs = vec![[0u8; SECTOR]; 8];
    pce_secs[1][0x20..0x37].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let pce_path = dir.path().join("rondo.chd");
    std::fs::write(
        &pce_path,
        builder::build_cd_chd(
            &pce_secs,
            TrackKind::Mode1Raw,
            *b"cdzl",
            &[(*b"CHT2", t1_m1)],
        ),
    )
    .unwrap();
    assert_eq!(detect(&pce_path, None).unwrap().id, "pcecd");
    assert_eq!(
        detect(&pce_path, by_folder("NEC TurboGrafx 16"))
            .unwrap()
            .id,
        "pcecd"
    );
}

#[test]
fn detects_by_extension_folder_and_header() {
    let dir = tempfile::tempdir().unwrap();
    let sfc = dir.path().join("Chrono.sfc");
    std::fs::write(&sfc, b"x").unwrap();
    assert_eq!(detect(&sfc, None).unwrap().id, "snes");

    // `.iso` is claimed by several systems; the GameCube magic decides.
    let mut gc = vec![0u8; 64];
    gc[28..32].copy_from_slice(&[0xc2, 0x33, 0x9f, 0x3d]);
    let iso = dir.path().join("game.iso");
    std::fs::write(&iso, &gc).unwrap();
    assert_eq!(detect(&iso, None).unwrap().id, "gamecube");

    // A folder hint wins for zips and its own extensions.
    let zip = dir.path().join("game.zip");
    std::fs::write(&zip, b"PK").unwrap();
    assert!(detect(&zip, None).is_none());
    assert_eq!(detect(&zip, by_folder("gba")).unwrap().id, "gba");
    let unknown_iso = dir.path().join("other.iso");
    std::fs::write(&unknown_iso, [0u8; 64]).unwrap();
    assert_eq!(detect(&unknown_iso, by_folder("psp")).unwrap().id, "psp");
    assert!(detect(&unknown_iso, None).is_none());
}

#[test]
fn excludes_compound_archives_and_requires_iso_gz_for_ps2() {
    let dir = tempfile::tempdir().unwrap();
    let ps2 = get("ps2").unwrap();

    // Compound tarballs are never detected as console ROMs, even inside a PS2 folder.
    for name in [
        "homelab-kit-fenix-latest.tar.gz",
        "HOMELAB-KIT-FENIX-LATEST.TAR.GZ",
        "archive.tar.xz",
        "backup.tar.bz2",
        "package.tar.zst",
        "bundle.tar.lzma",
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"\x1f\x8b\x08\x00").unwrap();
        assert!(is_compound_archive(name), "{name} is a compound archive");
        assert!(detect(&path, None).is_none(), "{name} globally");
        assert!(detect(&path, Some(ps2)).is_none(), "{name} in PS2 folder");
    }

    // Plain `.gz` files that are not `.iso.gz` are not PS2 games.
    for name in ["server.log.gz", "dump.sql.gz", "notes.gz"] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"\x1f\x8b\x08\x00").unwrap();
        assert!(detect(&path, None).is_none(), "{name} globally");
        assert!(detect(&path, Some(ps2)).is_none(), "{name} in PS2 folder");
    }

    // Legitimate gzipped PS2 disc images (`.iso.gz`) still match PS2.
    for name in [
        "Shadow of the Colossus (USA).iso.gz",
        "Gran Turismo 4 (USA).ISO.GZ",
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"\x1f\x8b\x08\x00").unwrap();
        assert!(!is_compound_archive(name), "{name} is not a tar archive");
        assert_eq!(
            detect(&path, None).map(|s| s.id.as_str()),
            Some("ps2"),
            "{name} globally"
        );
        assert_eq!(
            detect(&path, Some(ps2)).map(|s| s.id.as_str()),
            Some("ps2"),
            "{name} in PS2 folder"
        );
    }
}

#[test]
fn pce_supports_hucards_supergrafx_and_defaults_to_mednafen_pce() {
    for folder in [
        "supergrafx",
        "PC Engine SuperGrafx",
        "NEC - PC Engine SuperGrafx",
        "pcengine",
    ] {
        assert_eq!(
            by_folder(folder).map(|s| s.id.as_str()),
            Some("pce"),
            "folder {folder}"
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let pce_rom = dir.path().join("Bonk's Adventure (USA).pce");
    let sgx_rom = dir.path().join("Ghouls'n Ghosts (Japan).sgx");
    let sgx_zip = dir.path().join("Aldynes (Japan).zip");
    std::fs::write(&pce_rom, b"x").unwrap();
    std::fs::write(&sgx_rom, b"x").unwrap();
    std::fs::write(&sgx_zip, b"PK").unwrap();

    assert_eq!(detect(&pce_rom, None).map(|s| s.id.as_str()), Some("pce"));
    assert_eq!(detect(&sgx_rom, None).map(|s| s.id.as_str()), Some("pce"));
    assert_eq!(
        detect(&sgx_rom, by_folder("supergrafx")).map(|s| s.id.as_str()),
        Some("pce")
    );
    assert_eq!(
        detect(&sgx_zip, by_folder("supergrafx")).map(|s| s.id.as_str()),
        Some("pce")
    );

    let pce = get("pce").unwrap();
    assert_eq!(
        pce.engines,
        [
            "retroarch:mednafen_pce",
            "retroarch:mednafen_pce_fast",
            "ares"
        ]
    );

    let _ = crate::test_root("pce-sgx");
    let choices: Vec<String> = crate::choices_for("pce")
        .iter()
        .map(|r| r.to_string())
        .collect();
    assert_eq!(
        choices,
        [
            "retroarch:mednafen_pce",
            "retroarch:mednafen_pce_fast",
            "ares"
        ]
    );
    assert_eq!(
        crate::default_choice("pce", None, |_| true)
            .map(|c| c.to_string())
            .as_deref(),
        Some("retroarch:mednafen_pce")
    );

    let ra = crate::engine("retroarch").unwrap();
    let core_ids: Vec<&str> = ra.cores_for("pce").iter().map(|c| c.id.as_str()).collect();
    assert_eq!(core_ids, ["mednafen_pce", "mednafen_pce_fast"]);
}

#[test]
fn detect_picked_path_handles_missing_non_rom_and_dos_folder() {
    let dir = tempfile::tempdir().unwrap();
    assert!(detect_picked_path(&dir.path().join("missing.sfc"), |_| false).is_none());

    let exe = dir.path().join("game.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    assert!(detect_picked_path(&exe, |_| false).is_none());

    let rom = dir.path().join("ChronoTrigger.sfc");
    std::fs::write(&rom, b"rom").unwrap();
    assert_eq!(detect_picked_path(&rom, |_| false).unwrap().id, "snes");

    let dos_dir = dir.path().join("doom");
    std::fs::create_dir(&dos_dir).unwrap();
    assert!(detect_picked_path(&dos_dir, |_| false).is_none());
    assert_eq!(detect_picked_path(&dos_dir, |_| true).unwrap().id, "dos");

    // Parent folder hint lets generic disc images inside console folders detect immediately.
    let ps2_dir = dir.path().join("PS2");
    std::fs::create_dir(&ps2_dir).unwrap();
    let iso = ps2_dir.join("Okami (USA).iso");
    std::fs::write(&iso, b"disc").unwrap();
    assert_eq!(detect_picked_path(&iso, |_| false).unwrap().id, "ps2");
}

#[test]
fn console_disc_extension_distinguishes_discs_from_pc_programs() {
    for disc in [
        "game.iso", "game.chd", "game.cue", "game.rvz", "game.cso", "game.m3u", "GAME.ISO",
    ] {
        assert!(
            is_console_disc_extension(Path::new(disc)),
            "{disc} should be recognized as console disc"
        );
    }
    for non_disc in ["game.exe", "run.sh", "bundle.zip", "app.AppImage", "readme"] {
        assert!(
            !is_console_disc_extension(Path::new(non_disc)),
            "{non_disc} must not be treated as console disc"
        );
    }
}
