use super::title_id::{
    STFS_HEADER_MIN_LEN, STFS_TITLE_ID_OFFSET, XEX2_EXECUTION_INFO_KEY, XEX2_HEADER_LEN, XEX2_MAGIC,
};
use super::*;

struct SynthAchievement<'a> {
    id: u32,
    image_id: u32,
    gamerscore: i32,
    flags: u32,
    unlock_time: u64,
    name: &'a str,
    unlocked_desc: &'a str,
    locked_desc: &'a str,
}

fn encode_utf16be_cstring(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for unit in s.encode_utf16() {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out.extend_from_slice(&0u16.to_be_bytes());
    out
}

fn encode_achievement_payload(a: &SynthAchievement<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(ACHIEVEMENT_HEADER_LEN as u32).to_be_bytes());
    out.extend_from_slice(&a.id.to_be_bytes());
    out.extend_from_slice(&a.image_id.to_be_bytes());
    out.extend_from_slice(&a.gamerscore.to_be_bytes());
    out.extend_from_slice(&a.flags.to_be_bytes());
    out.extend_from_slice(&a.unlock_time.to_be_bytes());
    out.extend_from_slice(&encode_utf16be_cstring(a.name));
    out.extend_from_slice(&encode_utf16be_cstring(a.unlocked_desc));
    out.extend_from_slice(&encode_utf16be_cstring(a.locked_desc));
    out
}

fn encode_title_played_payload(title_id: u32, title_name: &str) -> Vec<u8> {
    let mut out = vec![0u8; TITLE_PLAYED_HEADER_LEN];
    out[0..4].copy_from_slice(&title_id.to_be_bytes());
    out.extend_from_slice(&encode_utf16be_cstring(title_name));
    out
}

fn build_xdbf(entries: &[(u16, u64, Vec<u8>)]) -> Vec<u8> {
    let entry_table_len = (entries.len() + 2) as u32;
    let entry_count = entries.len() as u32;
    let free_table_len = 2u32;
    let free_count = 1u32;

    let mut buf = Vec::new();
    buf.extend_from_slice(XDBF_MAGIC);
    buf.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    buf.extend_from_slice(&entry_table_len.to_be_bytes());
    buf.extend_from_slice(&entry_count.to_be_bytes());
    buf.extend_from_slice(&free_table_len.to_be_bytes());
    buf.extend_from_slice(&free_count.to_be_bytes());

    let mut data = Vec::new();
    for (ns, id, payload) in entries {
        let offset = data.len() as u32;
        let len = payload.len() as u32;
        buf.extend_from_slice(&ns.to_be_bytes());
        buf.extend_from_slice(&id.to_be_bytes());
        buf.extend_from_slice(&offset.to_be_bytes());
        buf.extend_from_slice(&len.to_be_bytes());
        data.extend_from_slice(payload);
    }
    // Unused entry table slots.
    buf.resize(
        XDBF_HEADER_LEN + entry_table_len as usize * XDBF_ENTRY_LEN,
        0,
    );
    // Free table slots (1 active + 1 unused).
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.extend_from_slice(&0u64.to_be_bytes());

    buf.extend_from_slice(&data);
    buf
}

fn unix_to_filetime(unix_secs: u64) -> u64 {
    FILETIME_UNIX_EPOCH_TICKS + unix_secs * FILETIME_TICKS_PER_SEC
}

fn build_xex2(title_id: u32) -> Vec<u8> {
    let exec_offset = (XEX2_HEADER_LEN + 2 * 8) as u32;
    let mut buf = Vec::new();
    buf.extend_from_slice(XEX2_MAGIC);
    buf.extend_from_slice(&0u32.to_be_bytes()); // module flags
    buf.extend_from_slice(&0u32.to_be_bytes()); // pe data offset
    buf.extend_from_slice(&0u32.to_be_bytes()); // reserved
    buf.extend_from_slice(&0u32.to_be_bytes()); // security info offset
    buf.extend_from_slice(&2u32.to_be_bytes()); // 2 optional headers
    // Unrelated header + execution info header
    buf.extend_from_slice(&0x0001_0001u32.to_be_bytes());
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.extend_from_slice(&XEX2_EXECUTION_INFO_KEY.to_be_bytes());
    buf.extend_from_slice(&exec_offset.to_be_bytes());
    // 24-byte execution info struct; title_id at +0x0C
    let mut exec = [0u8; 24];
    exec[0x0C..0x10].copy_from_slice(&title_id.to_be_bytes());
    buf.extend_from_slice(&exec);
    buf
}

fn build_stfs(magic: &[u8; 4], title_id: u32) -> Vec<u8> {
    let mut buf = vec![0u8; STFS_HEADER_MIN_LEN + 16];
    buf[..4].copy_from_slice(magic);
    buf[STFS_TITLE_ID_OFFSET..STFS_TITLE_ID_OFFSET + 4].copy_from_slice(&title_id.to_be_bytes());
    buf
}

#[test]
fn parses_xdbf_gpd_achievements_gamerscore_visibility_and_filetime() {
    let unlock_unix = 1_710_527_400u64; // 2024-03-15T18:30:00Z
    let gpd_bytes = build_xdbf(&[
        // Real Xenia GPDs always include sync metadata entries; must be ignored.
        (NAMESPACE_ACHIEVEMENT, SYNC_LIST_ID, vec![0xAA; 16]),
        (NAMESPACE_ACHIEVEMENT, SYNC_DATA_ID, vec![0xBB; 16]),
        (
            NAMESPACE_STRING,
            TITLE_STRING_ID,
            encode_utf16be_cstring("Halo 3"),
        ),
        (
            NAMESPACE_ACHIEVEMENT,
            1,
            encode_achievement_payload(&SynthAchievement {
                id: 1,
                image_id: 100,
                gamerscore: 20,
                flags: FLAG_SHOW_UNACHIEVED | FLAG_EARNED,
                unlock_time: unix_to_filetime(unlock_unix),
                name: "Landfall",
                unlocked_desc: "Finished the first mission of the Campaign.",
                locked_desc: "Finish the first mission of the Campaign.",
            }),
        ),
        (
            NAMESPACE_ACHIEVEMENT,
            2,
            encode_achievement_payload(&SynthAchievement {
                id: 2,
                image_id: 101,
                gamerscore: 50,
                flags: 0, // Secret and locked
                unlock_time: 0,
                name: "Secret Skull",
                unlocked_desc: "Found the hidden skull.",
                locked_desc: "Find the hidden skull.",
            }),
        ),
        (
            NAMESPACE_ACHIEVEMENT,
            3,
            encode_achievement_payload(&SynthAchievement {
                id: 3,
                image_id: 102,
                gamerscore: 10,
                flags: FLAG_SHOW_UNACHIEVED | FLAG_EARNED_ONLINE,
                unlock_time: 0, // Unlocked without timestamp
                name: "Online Veteran",
                unlocked_desc: "",
                locked_desc: "Win an online match.",
            }),
        ),
    ]);

    let dir = tempfile::tempdir().unwrap();
    let gpd_path = dir.path().join("4D5307E6.gpd");
    std::fs::write(&gpd_path, &gpd_bytes).unwrap();

    let set = load_gpd_file(&gpd_path).unwrap();
    assert_eq!(set.title_id, "4D5307E6");
    assert_eq!(set.title_name, "Halo 3");
    assert_eq!(set.watch_files, vec![gpd_path]);
    assert_eq!(set.achievements.len(), 3);

    let a0 = &set.achievements[0];
    assert_eq!(a0.id, "1");
    assert_eq!(a0.name, "Landfall");
    assert_eq!(
        a0.description,
        "Finished the first mission of the Campaign."
    );
    assert_eq!(a0.points, 20);
    assert!(a0.visible);
    assert_eq!(
        a0.unlocked_at.as_deref(),
        irori_core::util::rfc3339_from_unix(unlock_unix as i64).as_deref()
    );
    assert_eq!(a0.source, Some(AchievementSource::Xbox));

    let a1 = &set.achievements[1];
    assert_eq!(a1.id, "2");
    assert_eq!(a1.name, "Secret Skull");
    assert_eq!(a1.description, "Find the hidden skull.");
    assert_eq!(a1.points, 50);
    assert!(!a1.visible);
    assert!(!a1.is_unlocked());
    assert_eq!(a1.source, Some(AchievementSource::Xbox));

    let a2 = &set.achievements[2];
    assert_eq!(a2.id, "3");
    assert!(a2.is_unlocked());
    assert_eq!(a2.unlocked_at.as_deref(), Some(""));
    assert_eq!(a2.description, "Win an online match.");
    assert_eq!(a2.points, 10);
}

#[test]
fn discovers_per_game_with_strict_isolation_via_xex2_stfs_path_and_title() {
    let dir = tempfile::tempdir().unwrap();
    let content = dir.path().join("xenia/content");
    let profile = content.join("E0000123456789AB/FFFE07D1/00010000/E0000123456789AB");
    std::fs::create_dir_all(&profile).unwrap();

    // Dashboard GPD maps 4D5307D5 -> "Gears of War" (omitted from 4D5307D5.gpd itself).
    let dashboard = build_xdbf(&[(
        NAMESPACE_TITLE,
        0x4D53_07D5,
        encode_title_played_payload(0x4D53_07D5, "Gears of War"),
    )]);
    std::fs::write(profile.join("FFFE07D1.gpd"), dashboard).unwrap();

    let halo_gpd = build_xdbf(&[
        (
            NAMESPACE_STRING,
            TITLE_STRING_ID,
            encode_utf16be_cstring("Halo 3"),
        ),
        (
            NAMESPACE_ACHIEVEMENT,
            10,
            encode_achievement_payload(&SynthAchievement {
                id: 10,
                image_id: 1,
                gamerscore: 25,
                flags: FLAG_SHOW_UNACHIEVED | FLAG_EARNED,
                unlock_time: unix_to_filetime(1_700_000_000),
                name: "Halo Achievement",
                unlocked_desc: "Spartan",
                locked_desc: "Become a Spartan",
            }),
        ),
    ]);
    let gears_gpd = build_xdbf(&[(
        NAMESPACE_ACHIEVEMENT,
        20,
        encode_achievement_payload(&SynthAchievement {
            id: 20,
            image_id: 2,
            gamerscore: 30,
            flags: FLAG_SHOW_UNACHIEVED,
            unlock_time: 0,
            name: "Gears Achievement",
            unlocked_desc: "Locust",
            locked_desc: "Defeat the Locust",
        }),
    )]);
    let halo_gpd_path = profile.join("4D5307E6.gpd");
    let gears_gpd_path = profile.join("4D5307D5.gpd");
    std::fs::write(&halo_gpd_path, halo_gpd).unwrap();
    std::fs::write(&gears_gpd_path, gears_gpd).unwrap();

    let roots = [content];

    // 1. XEX2 folder (`default.xex`) resolves exact Title ID even with unrelated library title.
    let xex_dir = dir.path().join("roms/xbox360/extracted_game");
    std::fs::create_dir_all(&xex_dir).unwrap();
    std::fs::write(xex_dir.join("default.xex"), build_xex2(0x4D53_07E6)).unwrap();
    let found_xex = discover(&xex_dir, "Unrelated Name", &roots).unwrap();
    assert_eq!(found_xex.title_id, "4D5307E6");
    assert_eq!(found_xex.achievements.len(), 1);
    assert_eq!(found_xex.achievements[0].name, "Halo Achievement");
    assert_eq!(found_xex.watch_files, vec![halo_gpd_path.clone()]);

    // 2. STFS/GOD container (`LIVE` magic) resolves exact Title ID.
    let stfs_path = dir.path().join("roms/xbox360/arcade_pkg");
    std::fs::write(&stfs_path, build_stfs(b"LIVE", 0x4D53_07D5)).unwrap();
    let found_stfs = discover(&stfs_path, "Other Name", &roots).unwrap();
    assert_eq!(found_stfs.title_id, "4D5307D5");
    assert_eq!(found_stfs.title_name, "Gears of War");
    assert_eq!(found_stfs.achievements.len(), 1);
    assert_eq!(found_stfs.achievements[0].name, "Gears Achievement");
    assert_eq!(found_stfs.watch_files, vec![gears_gpd_path.clone()]);

    // 3. Explicit `[TITLE_ID]` tag in ISO filename.
    let tagged_iso = dir.path().join("roms/xbox360/My Game [4D5307E6].iso");
    std::fs::write(&tagged_iso, b"iso").unwrap();
    let found_tag = discover(&tagged_iso, "My Game", &roots).unwrap();
    assert_eq!(found_tag.title_id, "4D5307E6");

    // 4. Plain ISO matched via normalized title against FFFE07D1.gpd dashboard table.
    let plain_iso = dir.path().join("roms/xbox360/Gears of War (USA).iso");
    std::fs::write(&plain_iso, b"iso").unwrap();
    let found_title = discover(&plain_iso, "Gears of War", &roots).unwrap();
    assert_eq!(found_title.title_id, "4D5307D5");
    assert_eq!(found_title.achievements[0].name, "Gears Achievement");

    // 5. Never-played game returns None (zero cross-game leakage), including when
    //    its XEX2 Title ID has no .gpd even if its display title matches another game.
    let unplayed_iso = dir.path().join("roms/xbox360/Forza Motorsport 4.iso");
    std::fs::write(&unplayed_iso, b"iso").unwrap();
    assert!(discover(&unplayed_iso, "Forza Motorsport 4", &roots).is_none());

    let unplayed_xex = dir.path().join("roms/xbox360/other.xex");
    std::fs::write(&unplayed_xex, build_xex2(0x4D53_0910)).unwrap();
    assert!(discover(&unplayed_xex, "Halo 3", &roots).is_none());
}

#[test]
fn rejects_missing_empty_truncated_and_corrupt_gpd_cleanly() {
    assert!(parse_gpd(&[]).is_err());
    assert!(parse_gpd(b"NOT_XDBF_HEADER_BYTES_123456").is_err());
    assert!(parse_gpd(b"XDBF\x00\x01\x00\x00").is_err());

    // Valid header claiming 1 entry whose offset lies past EOF.
    let mut truncated_entry = Vec::new();
    truncated_entry.extend_from_slice(XDBF_MAGIC);
    truncated_entry.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    truncated_entry.extend_from_slice(&1u32.to_be_bytes()); // entry_table_len
    truncated_entry.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    truncated_entry.extend_from_slice(&0u32.to_be_bytes()); // free_table_len
    truncated_entry.extend_from_slice(&0u32.to_be_bytes()); // free_count
    truncated_entry.extend_from_slice(&NAMESPACE_ACHIEVEMENT.to_be_bytes());
    truncated_entry.extend_from_slice(&1u64.to_be_bytes());
    truncated_entry.extend_from_slice(&100u32.to_be_bytes()); // out-of-bounds offset
    truncated_entry.extend_from_slice(&32u32.to_be_bytes());
    assert!(parse_gpd(&truncated_entry).is_err());

    // Achievement entry with invalid struct_size.
    let bad_struct = build_xdbf(&[(NAMESPACE_ACHIEVEMENT, 1, vec![0u8; 32])]);
    assert!(parse_gpd(&bad_struct).is_err());

    // Corrupt file on disk causes discover() to return None without panicking.
    let dir = tempfile::tempdir().unwrap();
    let content = dir.path().join("content");
    let profile = content.join("E0000123456789AB/FFFE07D1/00010000/E0000123456789AB");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("4D5307E6.gpd"), b"corrupt bytes").unwrap();
    let iso = dir.path().join("Halo 3 [4D5307E6].iso");
    std::fs::write(&iso, b"iso").unwrap();
    assert!(discover(&iso, "Halo 3", &[content]).is_none());
}

#[test]
fn resolves_xenia_config_content_root_and_portable_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let portable = dir.path().join("xenia-portable");
    std::fs::create_dir_all(&portable).unwrap();
    std::fs::write(portable.join("portable.txt"), b"").unwrap();
    let custom_content = dir.path().join("custom-xenia-content");
    std::fs::write(
        portable.join("xenia-canary.config.toml"),
        format!(
            "[General]\nfoo = 1\n[Storage]\ncontent_root = \"{}\"\n",
            custom_content.to_string_lossy().replace('\\', "\\\\")
        ),
    )
    .unwrap();

    let resolved = content_dirs_for_root(&portable, true);
    assert_eq!(resolved, vec![custom_content, portable.join("content")]);

    // Non-portable directory without portable.txt, content/, or config yields empty.
    let plain = dir.path().join("plain-bin-dir");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(content_dirs_for_root(&plain, true).is_empty());

    // Fallback to storage_root/content when content_root is empty.
    let storage_based = dir.path().join("storage-based");
    std::fs::create_dir_all(&storage_based).unwrap();
    std::fs::write(
        storage_based.join("xenia-edge.config.toml"),
        "[Storage]\ncontent_root = \"\"\nstorage_root = \"portable_data\"\n",
    )
    .unwrap();
    assert_eq!(
        content_dirs_for_root(&storage_based, true),
        vec![storage_based.join("portable_data/content")]
    );
}

#[test]
fn handles_god_folder_title_id_and_multi_profile_selection() {
    let dir = tempfile::tempdir().unwrap();
    let content = dir.path().join("content");
    let p1 = content.join("E000000000000001/FFFE07D1/00010000/E000000000000001");
    let p2 = content.join("E000000000000002/FFFE07D1/00010000/E000000000000002");
    std::fs::create_dir_all(&p1).unwrap();
    std::fs::create_dir_all(&p2).unwrap();

    // Profile 1 has 0 unlocked; Profile 2 has 1 unlocked.
    let locked_gpd = build_xdbf(&[(
        NAMESPACE_ACHIEVEMENT,
        1,
        encode_achievement_payload(&SynthAchievement {
            id: 1,
            image_id: 1,
            gamerscore: -5, // Negative gamerscore must clamp to 0
            flags: FLAG_SHOW_UNACHIEVED,
            unlock_time: 0,
            name: "Start",
            unlocked_desc: "Started",
            locked_desc: "Start the game",
        }),
    )]);
    let unlocked_gpd = build_xdbf(&[(
        NAMESPACE_ACHIEVEMENT,
        1,
        encode_achievement_payload(&SynthAchievement {
            id: 1,
            image_id: 1,
            gamerscore: 15,
            flags: FLAG_SHOW_UNACHIEVED | FLAG_EARNED,
            unlock_time: unix_to_filetime(1_720_000_000),
            name: "Start",
            unlocked_desc: "Started",
            locked_desc: "Start the game",
        }),
    )]);
    let p1_gpd = p1.join("5841095A.gpd");
    let p2_gpd = p2.join("5841095A.gpd");
    std::fs::write(&p1_gpd, &locked_gpd).unwrap();
    std::fs::write(&p2_gpd, &unlocked_gpd).unwrap();

    // GOD folder layout `<TITLE_ID>/00007000/<hash>` skips `00007000` content-type folder.
    let god_file = dir.path().join("roms/xbox360/5841095A/00007000/1234ABCD");
    std::fs::create_dir_all(god_file.parent().unwrap()).unwrap();
    std::fs::write(&god_file, b"plain").unwrap();
    assert_eq!(
        extract_game_title_id(&god_file).as_deref(),
        Some("5841095A")
    );

    let found = discover(&god_file, "Ignored", &[content]).unwrap();
    assert_eq!(found.title_id, "5841095A");
    assert!(found.achievements[0].is_unlocked());
    assert_eq!(found.achievements[0].points, 15);
    assert_eq!(found.watch_files, vec![p1_gpd, p2_gpd]);

    // Verify negative gamerscore clamped to 0 in parser.
    let parsed_locked = parse_gpd(&locked_gpd).unwrap();
    assert_eq!(parsed_locked.achievements[0].gamerscore, 0);
}
