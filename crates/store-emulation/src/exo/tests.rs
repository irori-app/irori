use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{EventBus, Store as _};
use irori_settings_schema::AppSettings;

use crate::EmulationStore;
use crate::exo::media::{MediaIndex, media_key, resolve_manual};
use crate::exo::xml::{
    MAX_XML_BYTES, extract_language, extract_shortcode_and_lang, normalize_release_date,
    parse_reader,
};
use crate::exo::{ExoCollectionKind, is_exo_root, scan_root};
use crate::scan::{ScanCache, scan};

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn parses_launchbox_xml_with_entities_and_genres() {
    let xml = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Title>Doom &amp; Friends: Part &#39;1&#39;</Title>
    <Platform>MS-DOS</Platform>
    <Developer>id Software</Developer>
    <Publisher>id Software</Publisher>
    <ReleaseDate>1993-12-10T00:00:00+00:00</ReleaseDate>
    <Genre>Action; First-Person Shooter</Genre>
    <Notes>Classic &lt;FPS&gt; game.</Notes>
    <Series>Language: German</Series>
    <Region>Europe</Region>
    <ApplicationPath>eXo\eXoDOS\!dos\!german\doom\DOOM (1993).bat</ApplicationPath>
    <ManualPath>Manuals\MS-DOS\DOOM.pdf</ManualPath>
  </Game>
  <Game>
    <Title></Title>
    <Platform>MS-DOS</Platform>
  </Game>
</LaunchBox>"#;
    let games = parse_reader(xml.as_bytes()).unwrap();
    assert_eq!(games.len(), 1);
    let g = &games[0];
    assert_eq!(g.title, "Doom & Friends: Part '1'");
    assert_eq!(g.platform.as_deref(), Some("MS-DOS"));
    assert_eq!(g.developer.as_deref(), Some("id Software"));
    assert_eq!(g.release_date.as_deref(), Some("1993-12-10"));
    assert_eq!(g.genres, ["Action", "First-Person Shooter"]);
    assert_eq!(g.notes.as_deref(), Some("Classic <FPS> game."));
    assert_eq!(
        extract_shortcode_and_lang(g.application_path.as_deref().unwrap(), "!dos"),
        Some(("doom".into(), Some("!german".into())))
    );
    assert_eq!(
        extract_language(g.series.as_deref(), Some("!german")).as_deref(),
        Some("DE")
    );
    assert_eq!(normalize_release_date("1995"), Some("1995".into()));
    assert_eq!(normalize_release_date("unknown"), None);
}

#[test]
fn rejects_malformed_and_incomplete_xml() {
    const { assert!(MAX_XML_BYTES >= 64 * 1024 * 1024) };
    let bad = "<LaunchBox><Game><Title>Unclosed";
    assert!(parse_reader(bad.as_bytes()).is_ok()); // EOF without closing Game drops partial entry safely
    let malformed = "<LaunchBox><Game></Wrong></LaunchBox>";
    assert!(parse_reader(malformed.as_bytes()).is_err());
}

#[test]
fn resolves_local_media_and_rejects_manual_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(
        &root.join("Images/MS-DOS/Box - Front/Prince of Persia_ The Sands-01.jpg"),
        b"jpg",
    );
    touch(
        &root.join("Images/MS-DOS/Clear Logo/Prince of Persia_ The Sands-01.png"),
        b"png",
    );
    touch(
        &root.join("Images/MS-DOS/Fanart - Background/Prince of Persia_ The Sands-01.jpg"),
        b"bg",
    );
    touch(
        &root.join("Images/MS-DOS/Screenshot - Gameplay/Prince of Persia_ The Sands-01.png"),
        b"s1",
    );
    touch(
        &root.join("Images/MS-DOS/Screenshot - Game Title/Prince of Persia_ The Sands-02.png"),
        b"s2",
    );
    touch(&root.join("Manuals/MS-DOS/Prince.pdf"), b"%PDF");

    assert_eq!(
        media_key("Prince of Persia: The Sands"),
        media_key("Prince of Persia_ The Sands-01")
    );
    let idx = MediaIndex::load(root, "MS-DOS");
    let found = idx.lookup("Prince of Persia: The Sands");
    assert!(found.cover.is_some());
    assert!(found.logo.is_some());
    assert!(found.background.is_some());
    assert_eq!(found.screenshots.len(), 2);

    assert!(resolve_manual(root, Some(r"Manuals\MS-DOS\Prince.pdf")).is_some());
    assert!(resolve_manual(root, Some(r"..\..\etc\passwd")).is_none());
}

#[test]
fn scans_extracted_zipped_and_skips_lite_stubs() {
    let dir = tempfile::tempdir().unwrap();
    let exo = dir.path().join("eXoDOS");
    let xml = r#"<LaunchBox>
  <Game>
    <Title>DOOM</Title>
    <Platform>MS-DOS</Platform>
    <Developer>id Software</Developer>
    <Publisher>id Software</Publisher>
    <ReleaseDate>1993-12-10T00:00:00+00:00</ReleaseDate>
    <Genre>Action; Shooter</Genre>
    <Notes>Fight demons on Mars.</Notes>
    <ApplicationPath>eXo\eXoDOS\!dos\doom\DOOM (1993).bat</ApplicationPath>
  </Game>
  <Game>
    <Title>Quake</Title>
    <Platform>MS-DOS</Platform>
    <Developer>id Software</Developer>
    <ReleaseDate>1996-06-22T00:00:00+00:00</ReleaseDate>
    <ApplicationPath>eXo\eXoDOS\!dos\quake\Quake (1996).bat</ApplicationPath>
  </Game>
  <Game>
    <Title>Missing Lite Game</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\missing\Missing Lite Game (1995).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
    // Extracted game with dosbox.conf and native script.
    touch(&exo.join("eXo/eXoDOS/!dos/doom/dosbox.conf"), b"[autoexec]");
    if cfg!(windows) {
        touch(
            &exo.join("eXo/eXoDOS/!dos/doom/DOOM (1993).bat"),
            b"@echo off",
        );
    } else {
        touch(
            &exo.join("eXo/eXoDOS/!dos/doom/DOOM (1993).command"),
            b"#!/bin/sh",
        );
    }
    touch(&exo.join("eXo/eXoDOS/doom/DOOM.EXE"), b"MZ");
    touch(
        &exo.join("Images/MS-DOS/Box - Front/DOOM-01.png"),
        b"\x89PNG\r\n\x1a\n",
    );

    // Packed game (only .zip present on disk, not extracted yet).
    touch(
        &exo.join("eXo/eXoDOS/!dos/quake/dosbox.conf"),
        b"[autoexec]",
    );
    touch(&exo.join("eXo/eXoDOS/Quake (1996).zip"), b"PK\x05\x06");

    // Lite stub: only config folder exists, no extracted dir and no zip.
    touch(
        &exo.join("eXo/eXoDOS/!dos/missing/dosbox.conf"),
        b"[autoexec]",
    );

    // Win3x + ScummVM entries inside the same unified root.
    let win3x_xml = r#"<LaunchBox>
  <Game>
    <Title>SkiFree</Title>
    <Platform>Windows 3x</Platform>
    <ApplicationPath>eXo\eXoWin3x\!win3x\skifree\SkiFree (1991).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/Windows 3x.xml"),
        win3x_xml.as_bytes(),
    );
    touch(
        &exo.join("eXo/eXoWin3x/!win3x/skifree/dosbox.conf"),
        b"[autoexec]",
    );
    touch(&exo.join("eXo/eXoWin3x/skifree/SKI32.EXE"), b"MZ");

    let scumm_xml = r#"<LaunchBox>
  <Game>
    <Title>Day of the Tentacle</Title>
    <Platform>ScummVM</Platform>
    <ApplicationPath>eXo\eXoScummVM\!ScummVM\tentacle\Day of the Tentacle (1993).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/ScummVM.xml"),
        scumm_xml.as_bytes(),
    );
    touch(&exo.join("eXo/eXoScummVM/tentacle/TENTACLE.000"), b"data");

    assert!(is_exo_root(&exo));
    let found = scan_root(&exo, &exo);
    assert_eq!(found.len(), 4);

    let doom = found.iter().find(|e| e.title == "DOOM").unwrap();
    let doom_exo = doom.exo.as_ref().unwrap();
    assert_eq!(doom.system, "dos");
    assert_eq!(doom_exo.collection, ExoCollectionKind::ExoDos);
    assert!(doom_exo.installed);
    assert!(doom_exo.conf_path.is_some());
    assert!(doom_exo.script_path.is_some());
    assert!(doom_exo.local_cover.is_some());
    assert!(doom.tags.contains(&"eXoDOS".to_string()));

    let quake = found.iter().find(|e| e.title == "Quake").unwrap();
    let quake_exo = quake.exo.as_ref().unwrap();
    assert!(!quake_exo.installed);
    assert!(quake_exo.archive_path.is_some());

    let skifree = found.iter().find(|e| e.title == "SkiFree").unwrap();
    assert_eq!(skifree.system, "win3x");
    assert_eq!(
        skifree.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoWin3x
    );

    let tentacle = found
        .iter()
        .find(|e| e.title == "Day of the Tentacle")
        .unwrap();
    assert_eq!(tentacle.system, "scummvm");
    assert_eq!(
        tentacle.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoScummVm
    );

    // Also works when the parent folder is passed to scan() instead of the eXo root itself.
    let via_parent = scan(
        &[dir.path().to_path_buf()],
        &std::collections::HashMap::new(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    assert_eq!(via_parent.entries.len(), 4);
    assert_eq!(via_parent.unrecognized, 0);
}

#[tokio::test]
async fn emulation_store_publishes_exo_metadata_art_and_install_state() {
    let base = crate::tests::test_dir("store-exo-meta");
    let exo = base.join("eXoDOS");
    let xml = r#"<LaunchBox>
  <Game>
    <Title>Commander Keen</Title>
    <Platform>MS-DOS</Platform>
    <Developer>id Software</Developer>
    <Publisher>Apogee</Publisher>
    <ReleaseDate>1990-12-14T00:00:00+00:00</ReleaseDate>
    <Genre>Platform</Genre>
    <Notes>Billy Blaze saves the galaxy.</Notes>
    <ApplicationPath>eXo\eXoDOS\!dos\keen1\Commander Keen (1990).bat</ApplicationPath>
  </Game>
  <Game>
    <Title>Packed Game</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\packed\Packed Game (1992).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
    touch(
        &exo.join("eXo/eXoDOS/!dos/keen1/dosbox.conf"),
        b"[autoexec]",
    );
    touch(&exo.join("eXo/eXoDOS/keen1/KEEN1.EXE"), b"MZ");
    // Minimal 1x1 PNG (width=1, height=1 -> CoverSlot::Square)
    let png_1x1: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00,
    ];
    touch(
        &exo.join("Images/MS-DOS/Box - Front/Commander Keen-01.png"),
        png_1x1,
    );
    touch(
        &exo.join("Images/MS-DOS/Screenshot - Gameplay/Commander Keen-01.png"),
        png_1x1,
    );
    touch(
        &exo.join("eXo/eXoDOS/!dos/packed/dosbox.conf"),
        b"[autoexec]",
    );
    touch(
        &exo.join("eXo/eXoDOS/Packed Game (1992).zip"),
        b"PK\x05\x06",
    );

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

    let games = s.games();
    assert_eq!(games.len(), 2);

    let keen = games.iter().find(|g| g.title == "Commander Keen").unwrap();
    assert!(keen.is_installed);
    assert!(!keen.installable);
    assert_eq!(keen.exo_collection.as_deref(), Some("eXoDOS"));
    assert!(keen.store_tags.is_empty());
    assert!(keen.tags.iter().any(|t| t == "eXoDOS"));
    assert_eq!(keen.developer.as_deref(), Some("id Software"));
    assert_eq!(keen.publisher.as_deref(), Some("Apogee"));
    assert_eq!(keen.genres, ["Platform"]);
    assert_eq!(keen.release_date.as_deref(), Some("1990-12-14"));
    assert!(
        keen.art_cover
            .as_deref()
            .is_some_and(|u| u.starts_with("file://"))
    );

    let extra = s.extra_info(&keen.app_name).await.unwrap();
    assert_eq!(
        extra.description.as_deref(),
        Some("Billy Blaze saves the galaxy.")
    );
    assert_eq!(extra.screenshots.len(), 1);
    assert!(extra.screenshots[0].starts_with("file://"));
    assert_eq!(extra.details_from.as_deref(), Some("eXoDOS"));

    let packed = games.iter().find(|g| g.title == "Packed Game").unwrap();
    assert!(!packed.is_installed);
    assert!(packed.installable);
    assert!(packed.install.is_none());
    let _ = PathBuf::from(&packed.app_name);
}

#[test]
fn extracts_win9x_year_subdirs_without_clobbering_four_digit_shortcodes() {
    use crate::exo::xml::extract_game_path_parts;

    // eXoWin9x: 4-digit year folder followed by title directory is skipped into year_dir.
    let win9x = extract_game_path_parts(
        r"eXo\eXoWin9x\!win9x\1995\Connect4 (1995)\Connect4 (1995).bat",
        &["!win9x"],
        None,
        true,
    )
    .unwrap();
    assert_eq!(win9x.year_dir.as_deref(), Some("1995"));
    assert_eq!(win9x.shortcode, "Connect4 (1995)");
    assert_eq!(win9x.lang_dir, None);

    // Real 4-digit shortcode with no nested directory survives intact (e.g. eXoDOS `1939`).
    let dos_1939 = extract_game_path_parts(
        r"eXo\eXoDOS\!dos\1939\1939 (1994).bat",
        &["!dos"],
        None,
        true,
    )
    .unwrap();
    assert_eq!(dos_1939.year_dir, None);
    assert_eq!(dos_1939.shortcode, "1939");

    // Path traversal segments are rejected cleanly.
    assert!(
        extract_game_path_parts(
            r"eXo\eXoWin9x\!win9x\..\..\etc\passwd",
            &["!win9x"],
            None,
            true,
        )
        .is_none()
    );
}

#[test]
fn scans_all_five_remaining_exo_collections_and_parent_folder() {
    let dir = tempfile::tempdir().unwrap();
    let exo = dir.path().join("eXo");

    // 1. eXoWin9x: year subdirs, DOSBox-X (Play.conf) + 86Box (util/win9x.txt & play.cfg).
    let win9x_xml = r#"<LaunchBox>
  <Game>
    <Title>Connect4</Title>
    <Platform>Windows 9x</Platform>
    <ReleaseDate>1995-01-01T00:00:00+00:00</ReleaseDate>
    <ApplicationPath>eXo\eXoWin9x\!win9x\1995\Connect4 (1995)\Connect4 (1995).bat</ApplicationPath>
  </Game>
  <Game>
    <Title>Boso View Express</Title>
    <Platform>Windows 9x</Platform>
    <ReleaseDate>1996-01-01T00:00:00+00:00</ReleaseDate>
    <ApplicationPath>eXo\eXoWin9x\!win9x\1996\Boso View Express (1996)\Boso View Express (1996).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/Windows 9x.xml"),
        win9x_xml.as_bytes(),
    );
    touch(
        &exo.join("eXo/util/win9x.txt"),
        b"Connect4 (1995):x98.bat\nBoso View Express (1996):86Box.bat\n",
    );
    touch(
        &exo.join("eXo/eXoWin9x/!win9x/1995/Connect4 (1995)/Play.conf"),
        b"[autoexec]\nboot c:\n",
    );
    touch(
        &exo.join("eXo/eXoWin9x/1995/Connect4 (1995)/Connect4.vhd"),
        b"vhd",
    );
    touch(
        &exo.join("eXo/eXoWin9x/!win9x/1996/Boso View Express (1996)/play.cfg"),
        b"[Hard disks]\nhdd_01_fn = .\\eXoWin9x\\1996\\Boso View Express (1996)\\c.vhd\n",
    );
    touch(
        &exo.join("eXo/eXoWin9x/1996/Boso View Express (1996).zip"),
        b"PK\x05\x06",
    );

    // 2. eXoAppleIIGS: flat directory + !appleiigs/<dir>/config.txt.
    let iigs_xml = r#"<LaunchBox>
  <Game>
    <Title>Arkanoid</Title>
    <Platform>Apple IIGS</Platform>
    <ApplicationPath>eXo\eXoAppleIIGS\!appleiigs\Arkanoid (1988)\Arkanoid (1988).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/Apple IIGS.xml"),
        iigs_xml.as_bytes(),
    );
    touch(
        &exo.join("eXo/eXoAppleIIGS/!appleiigs/Arkanoid (1988)/config.txt"),
        b"s5d1 = game.po\n",
    );
    touch(
        &exo.join("eXo/eXoAppleIIGS/Arkanoid (1988)/Game.po"),
        b"disk",
    );

    // 3. eXoDREAMM: LucasArts game folder.
    let dreamm_xml = r#"<LaunchBox>
  <Game>
    <Title>The Secret of Monkey Island</Title>
    <Platform>DREAMM</Platform>
    <ApplicationPath>eXo\eXoDREAMM\!dreamm\monkey\Monkey Island.bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/DREAMM.xml"),
        dreamm_xml.as_bytes(),
    );
    touch(&exo.join("eXo/eXoDREAMM/monkey/MONKEY.000"), b"scumm");

    // 4. eXoIF: Interactive Fiction story file.
    let if_xml = r#"<LaunchBox>
  <Game>
    <Title>Zork I</Title>
    <Platform>Interactive Fiction</Platform>
    <ApplicationPath>eXo\eXoIF\!if\zork1\Zork I (1980).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/Interactive Fiction.xml"),
        if_xml.as_bytes(),
    );
    touch(&exo.join("eXo/eXoIF/zork1/zork1.z5"), b"zcode");

    // 5. Retro Learning Pack (RLP): DOS-based educational pack.
    let rlp_xml = r#"<LaunchBox>
  <Game>
    <Title>The Oregon Trail</Title>
    <Platform>Retro Learning Pack</Platform>
    <ApplicationPath>eXo\RLP\!rlp\oregon\The Oregon Trail (1990).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(
        &exo.join("Data/Platforms/Retro Learning Pack.xml"),
        rlp_xml.as_bytes(),
    );
    touch(
        &exo.join("eXo/RLP/!rlp/oregon/dosbox.conf"),
        b"[autoexec]\n",
    );
    touch(&exo.join("eXo/RLP/oregon/OREGON.EXE"), b"MZ");

    // Selecting the unified root, the inner `eXo/eXo` folder, or the parent dir all work.
    let found = scan_root(&exo, &exo);
    assert_eq!(found.len(), 6, "{found:#?}");

    let via_inner_exo = scan_root(&exo.join("eXo"), &exo.join("eXo"));
    assert_eq!(via_inner_exo.len(), 6);

    let via_parent = scan(
        &[dir.path().to_path_buf()],
        &std::collections::HashMap::new(),
        &ScanCache::new(),
        &dir.path().join("playlists"),
        &|_| {},
    );
    assert_eq!(via_parent.entries.len(), 6);

    let connect4 = found.iter().find(|e| e.title == "Connect4").unwrap();
    let c4_exo = connect4.exo.as_ref().unwrap();
    assert_eq!(connect4.system, "win9x");
    assert_eq!(c4_exo.collection, ExoCollectionKind::ExoWin9x);
    assert_eq!(c4_exo.year_dir.as_deref(), Some("1995"));
    assert_eq!(c4_exo.preferred_engine.as_deref(), Some("dosbox-x"));
    assert!(c4_exo.installed);

    let boso = found
        .iter()
        .find(|e| e.title == "Boso View Express")
        .unwrap();
    let boso_exo = boso.exo.as_ref().unwrap();
    assert_eq!(boso.system, "win9x");
    assert_eq!(boso_exo.year_dir.as_deref(), Some("1996"));
    assert_eq!(boso_exo.preferred_engine.as_deref(), Some("86box"));
    assert!(!boso_exo.installed);
    assert!(boso_exo.archive_path.is_some());

    let arkanoid = found.iter().find(|e| e.title == "Arkanoid").unwrap();
    assert_eq!(arkanoid.system, "apple2gs");
    assert_eq!(
        arkanoid.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoAppleIigs
    );

    let monkey = found
        .iter()
        .find(|e| e.title == "The Secret of Monkey Island")
        .unwrap();
    assert_eq!(monkey.system, "dreamm");
    assert_eq!(
        monkey.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoDreamm
    );

    let zork = found.iter().find(|e| e.title == "Zork I").unwrap();
    assert_eq!(zork.system, "if");
    assert_eq!(
        zork.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoIf
    );
    assert!(zork.path.ends_with("zork1.z5"));

    let oregon = found
        .iter()
        .find(|e| e.title == "The Oregon Trail")
        .unwrap();
    assert_eq!(oregon.system, "dos");
    assert_eq!(
        oregon.exo.as_ref().unwrap().collection,
        ExoCollectionKind::ExoRlp
    );
    assert!(oregon.tags.contains(&"RLP".to_string()));
}

#[test]
fn win9x_vhd_inspection_and_apple2gs_config_translation_work_offline() {
    use crate::exo::apple2gs::{find_rom, synthesize_gsplus_config, translate_gsplus_config};
    use crate::exo::interactive_fiction::{find_story_file, is_story_file};
    use crate::exo::win9x::{
        Win9xEngine, Win9xEngineMap, detect_engine, inspect_vhds, translate_86box_cfg,
        translate_dosbox_x_conf,
    };

    let dir = tempfile::tempdir().unwrap();
    let exo = dir.path().join("eXo");

    // Win9x VHD inspection + config translation.
    let w9x_game = exo.join("eXo/eXoWin9x/1995/Connect4 (1995)");
    touch(&w9x_game.join("Win98_Child.vhd"), b"c");
    touch(&w9x_game.join("Connect4_Game.vhd"), b"d");
    let vhds = inspect_vhds(&w9x_game);
    assert!(
        vhds.os_c_vhd
            .as_ref()
            .is_some_and(|p| p.ends_with("Win98_Child.vhd"))
    );
    assert!(
        vhds.game_d_vhd
            .as_ref()
            .is_some_and(|p| p.ends_with("Connect4_Game.vhd"))
    );

    let map =
        Win9xEngineMap::parse("Connect4 (1995):x98.bat\nWing Commander IV (1996):86BoxME.bat\n");
    let cfg_dir = exo.join("eXo/eXoWin9x/!win9x/1996/WC4");
    touch(&cfg_dir.join("Host.cfg"), b"[General]\n");
    assert_eq!(
        detect_engine(
            &cfg_dir,
            "Wing Commander IV (1996)",
            "Wing Commander IV",
            &map
        ),
        Win9xEngine::Box86
    );
    assert_eq!(
        detect_engine(&cfg_dir, "Unlisted", "Unlisted", &Win9xEngineMap::default()),
        Win9xEngine::Box86
    );

    touch(&exo.join("eXo/emulators/dosbox/win98Jap.vhd"), b"parent");
    let dbx_out = translate_dosbox_x_conf(
        "[sdl]\nfullscreen=true\n[autoexec]\nimgmount c .\\emulators\\dosbox\\Win98jap.vhd\n",
        &exo.join("eXo"),
        false,
    );
    assert!(dbx_out.contains("fullscreen = false\n"));
    assert!(
        dbx_out
            .to_ascii_lowercase()
            .contains("emulators/dosbox/win98jap.vhd")
    );

    let box_out = translate_86box_cfg(
        "[Hard disks]\nhdd_01_fn = .\\Win98_Child.vhd\nhdd_02_fn = .\\Connect4_Game.vhd\n",
        &exo.join("eXo"),
        &w9x_game,
    );
    assert!(box_out.contains("Win98_Child.vhd"));
    assert!(box_out.contains("Connect4_Game.vhd"));

    // Apple IIGS: ROM1/ROM3 resolution, case-insensitive disk lookup, missing disk omitted,
    // g_status_enable = 0 enforced.
    touch(&exo.join("eXo/emulators/GSPlus/ROM1"), b"rom1");
    touch(&exo.join("eXo/emulators/GSPlus/ROM3"), b"rom3");
    let iigs_game = exo.join("eXo/eXoAppleIIGS/Arkanoid (1988)");
    touch(&iigs_game.join("Game.po"), b"po");
    touch(&iigs_game.join("Data.2MG"), b"2mg");

    assert!(find_rom(&exo, Some("ROM1")).is_some_and(|p| p.ends_with("ROM1")));
    assert!(find_rom(&exo, Some("ROM3")).is_some_and(|p| p.ends_with("ROM3")));

    let raw_cfg = "g_cfg_rom_path = ..\\..\\..\\GSPlus\\ROM1\n\
                   g_status_enable = 1\n\
                   s5d1 = game.po\n\
                   s5d2 = data.2mg\n\
                   s7d1 = missing_disk.hdv\n";
    let gs_out = translate_gsplus_config(raw_cfg, &iigs_game, &exo.join("eXo"), &exo);
    assert!(gs_out.contains("g_status_enable = 0\n"), "{gs_out}");
    assert!(!gs_out.contains("g_status_enable = 1"), "{gs_out}");
    assert!(gs_out.contains("ROM1"), "{gs_out}");
    assert!(gs_out.contains("s5d1 = "), "{gs_out}");
    assert!(gs_out.contains("Game.po"), "{gs_out}");
    assert!(gs_out.contains("Data.2MG"), "{gs_out}");
    assert!(!gs_out.contains("missing_disk.hdv"), "{gs_out}");

    // Synthesized config for MAME-style Apple IIGS game with no config.txt.
    let synth_dir = exo.join("eXo/eXoAppleIIGS/HardDriveGame");
    touch(&synth_dir.join("Disk.hdv"), b"hdv");
    let synth = synthesize_gsplus_config(&synth_dir, &exo).unwrap();
    assert!(synth.contains("g_status_enable = 0\n"));
    assert!(synth.contains("ROM3"));
    assert!(synth.contains("s7d1 = "));

    // Interactive Fiction story extensions & preference ranking.
    for ext in [
        "z3", "z4", "z5", "z8", "ulx", "gblorb", "zblorb", "t3", "gam",
    ] {
        assert!(is_story_file(Path::new(&format!("story.{ext}"))), "{ext}");
    }
    assert!(!is_story_file(Path::new("readme.txt")));

    let if_dir = exo.join("eXo/eXoIF/photopia");
    touch(&if_dir.join("readme.txt"), b"hi");
    touch(&if_dir.join("photopia.z5"), b"z5");
    touch(&if_dir.join("photopia.gblorb"), b"gblorb");
    let picked = find_story_file(&if_dir, &exo.join("eXo/eXoIF/!if/photopia")).unwrap();
    assert!(picked.ends_with("photopia.gblorb"));
}

#[tokio::test]
async fn exo_extra_info_exposes_resolved_manual_path() {
    use irori_core::{EventBus, Store as _};

    let dir = tempfile::tempdir().unwrap();
    let exo = dir.path().join("eXoDOS");
    let xml = r#"<LaunchBox>
  <Game>
    <Title>DOOM</Title>
    <Platform>MS-DOS</Platform>
    <ApplicationPath>eXo\eXoDOS\!dos\doom\DOOM (1993).bat</ApplicationPath>
    <ManualPath>Manuals\MS-DOS\DOOM.pdf</ManualPath>
  </Game>
</LaunchBox>"#;
    touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
    touch(&exo.join("eXo/eXoDOS/!dos/doom/dosbox.conf"), b"[autoexec]");
    touch(&exo.join("eXo/eXoDOS/doom/DOOM.EXE"), b"MZ");
    let manual = exo.join("Manuals/MS-DOS/DOOM.pdf");
    touch(&manual, b"%PDF-1.4\n%%EOF");

    let entries = scan_root(&exo, &exo);
    assert_eq!(entries.len(), 1);
    let app_name = entries[0].app_name.clone();

    let cfg = dir.path().join("cfg");
    let cache = dir.path().join("cache");
    let exo_for_settings = exo.clone();
    let settings: irori_settings_schema::SettingsFn = std::sync::Arc::new(move || {
        std::sync::Arc::new(irori_settings_schema::AppSettings {
            rom_folders: vec![exo_for_settings.display().to_string()],
            ..Default::default()
        })
    });
    let store = crate::EmulationStore::with_dirs(EventBus::new(), settings, cfg, cache);
    store.refresh(false).await.unwrap();
    let extra = store.extra_info(&app_name).await.unwrap();
    assert_eq!(
        extra.manual_path.as_deref().map(Path::new),
        Some(manual.as_path())
    );
}
