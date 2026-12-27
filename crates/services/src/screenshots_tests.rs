use super::*;

fn session(game: &str, started: &str, seconds: u64) -> Session {
    Session {
        game: game.into(),
        started: started.into(),
        seconds,
        ..Default::default()
    }
}

fn local(text: &str) -> i64 {
    let t = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap();
    Local
        .from_local_datetime(&t)
        .earliest()
        .unwrap()
        .timestamp()
}

fn rfc3339(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .unwrap()
        .to_rfc3339()
}

fn touch(path: &Path, modified: Option<i64>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    if let Some(t) = modified {
        let t = UNIX_EPOCH + std::time::Duration::from_secs(t as u64);
        file.set_modified(t).unwrap();
    }
}

#[test]
fn a_games_captures_folder_is_where_most_of_them_are() {
    let shot = |path: &str, game: &str, taken: i64| Screenshot {
        path: PathBuf::from(path),
        taken,
        game: game.into(),
        video: false,
    };
    let index = ScreenshotIndex {
        // Newest first.
        shots: vec![
            shot("/pics/a.png", "steam:1", 50),
            shot("/clips/Hades/c.mp4", "gog:2", 40),
            shot("/steam/760/1/b.png", "steam:1", 30),
            shot("/steam/760/1/d.png", "steam:1", 20),
            shot("/pics/e.png", "gog:9", 10),
        ],
        folders: Vec::new(),
    };
    let keys = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        index.folder_of(&keys(&["steam:1"])),
        Some(PathBuf::from("/steam/760/1"))
    );
    // A tie goes to the folder of the newest capture; copies count
    // together.
    assert_eq!(
        index.folder_of(&keys(&["gog:2"])),
        Some(PathBuf::from("/clips/Hades"))
    );
    assert_eq!(
        index.folder_of(&keys(&["gog:2", "steam:1"])),
        Some(PathBuf::from("/steam/760/1"))
    );
    assert_eq!(index.folder_of(&keys(&["epic:3"])), None);
}

#[test]
fn reads_the_time_in_common_screenshot_names() {
    let at = |s: &str| time_in_name(s).map(|t| t.format("%F %T").to_string());
    let want = Some("2026-11-03 19:15:05".to_string());
    assert_eq!(at("Screenshot_20261103_191505"), want);
    assert_eq!(at("Screenshot From 2026-11-03 19-15-05"), want);
    assert_eq!(at("20261103191505_1"), want);
    assert_eq!(at("Cyberpunk 2077 2026-11-03 19-15-05"), want);
    assert_eq!(at("Screenshot 2026-11-03 at 19.15.05"), want);
    assert_eq!(at("gamescope_2026-11-03_19-15-05"), want);
    // A 12-hour clock or no time at all leaves the file's own time.
    assert_eq!(at("Screenshot 2026-11-03 at 7.15.05 PM"), None);
    assert_eq!(at("wallpaper"), None);
    assert_eq!(at("Screenshot_20261340_191505"), None);
}

#[test]
fn reads_spectacles_folder() {
    let plasma6 = "[General]\ndefaultSaveLocation=file:///old\n\n[ImageSave]\nimageSaveLocation=file:///home/u/Shots\ntranslatedScreenshotsFolder=Screenshots\n";
    assert_eq!(
        spectacle_folder(plasma6),
        Some(PathBuf::from("/home/u/Shots"))
    );
    let plasma5 = "[General]\ndefaultSaveLocation=file:///home/u/Old\n";
    assert_eq!(
        spectacle_folder(plasma5),
        Some(PathBuf::from("/home/u/Old"))
    );
    // The last file chosen with "Save as" is not the folder.
    let last = "[ImageSave]\nlastImageSaveLocation=file:///tmp/x.png\n";
    assert_eq!(spectacle_folder(last), None);
}

#[test]
fn finds_steam_app_folders_and_leaves_shortcuts_to_time() {
    let dir = tempfile::tempdir().unwrap();
    let remote = dir.path().join("userdata/1234/760/remote");
    std::fs::create_dir_all(remote.join("1245620/screenshots")).unwrap();
    std::fs::create_dir_all(remote.join("3228583970/screenshots")).unwrap();
    std::fs::create_dir_all(remote.join("7/no-screenshots-here")).unwrap();
    let found = steam_folders(dir.path());
    assert_eq!(
        found,
        vec![
            Folder {
                path: remote.join("1245620/screenshots"),
                game: Some("steam:1245620".into()),
                clips: false,
            },
            Folder {
                path: remote.join("3228583970/screenshots"),
                game: None,
                clips: false,
            },
        ]
    );
    assert!(is_steam_folder(&found[1].path));
    assert!(!is_steam_folder(&dir.path().join("Pictures/Screenshots")));
}

#[test]
fn matches_screenshots_to_the_session_they_were_taken_in() {
    let dir = tempfile::tempdir().unwrap();
    let shots = dir.path().join("Screenshots");
    let steam = dir.path().join("steam/screenshots");
    let start = local("2026-11-03 19:00:00");
    let sessions = vec![
        session("gog:hades", &rfc3339(start), 3600),
        // Started later and still overlapping: it is the one on screen.
        session("legendary:Fowl", &rfc3339(start + 1800), 600),
    ];
    touch(&shots.join("Screenshot_20261103_191505.png"), None);
    touch(&shots.join("Screenshot_20261103_193500.png"), None);
    // Thirty seconds after the end still counts; an hour later does not.
    touch(&shots.join("Screenshot_20261103_200020.jpg"), None);
    touch(&shots.join("Screenshot_20261103_210000.png"), None);
    // No time in the name: the file's own.
    touch(&shots.join("capture.webp"), Some(start + 60));
    // Not a picture, hidden, or a folder.
    touch(&shots.join("notes_20261103_191505.txt"), None);
    touch(&shots.join(".Screenshot_20261103_191505.png"), None);
    std::fs::create_dir_all(shots.join("Screenshot_20261103_191506.png")).unwrap();
    // Steam's folder names its game whenever the screenshot was taken.
    touch(&steam.join("20250101120000_1.jpg"), None);

    let folders = vec![
        Folder {
            path: shots.clone(),
            game: None,
            clips: false,
        },
        Folder {
            path: steam.clone(),
            game: Some("steam:1245620".into()),
            clips: false,
        },
        Folder {
            path: dir.path().join("missing"),
            game: None,
            clips: false,
        },
    ];
    let cache = dir.path().join("cache/screenshots.json");
    let index = build(&folders, &sessions, &cache);
    let got: Vec<(String, &str)> = index
        .shots
        .iter()
        .map(|s| {
            (
                s.path.file_name().unwrap().to_string_lossy().into_owned(),
                s.game.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("Screenshot_20261103_200020.jpg".into(), "gog:hades"),
            ("Screenshot_20261103_193500.png".into(), "legendary:Fowl"),
            ("Screenshot_20261103_191505.png".into(), "gog:hades"),
            ("capture.webp".into(), "gog:hades"),
            ("20250101120000_1.jpg".into(), "steam:1245620"),
        ]
    );
    assert_eq!(index.for_game("gog:hades").count(), 3);
    assert_eq!(
        index.folders,
        vec![shots.clone(), dir.path().join("missing")]
    );
    assert!(cache.is_file());
}

// Windows sets a folder's time only through a handle opened for backup.
#[cfg(unix)]
#[test]
fn reuses_the_listing_of_an_unchanged_folder() {
    let dir = tempfile::tempdir().unwrap();
    let shots = dir.path().join("Screenshots");
    let start = local("2026-11-03 19:00:00");
    let sessions = vec![session("gog:hades", &rfc3339(start), 3600)];
    touch(&shots.join("Screenshot_20261103_191505.png"), None);
    let old = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let set_dir_time = || {
        std::fs::File::open(&shots)
            .unwrap()
            .set_modified(old)
            .unwrap()
    };
    set_dir_time();
    let folders = vec![Folder {
        path: shots.clone(),
        game: None,
        clips: false,
    }];
    let cache = dir.path().join("screenshots.json");
    assert_eq!(build(&folders, &sessions, &cache).shots.len(), 1);

    // A file that appears without the folder's time changing is not seen:
    // the cached listing is used.
    touch(&shots.join("Screenshot_20261103_192000.png"), None);
    set_dir_time();
    assert_eq!(build(&folders, &sessions, &cache).shots.len(), 1);

    // Once the folder changes it is listed again.
    std::fs::File::open(&shots)
        .unwrap()
        .set_modified(old + std::time::Duration::from_secs(60))
        .unwrap();
    assert_eq!(build(&folders, &sessions, &cache).shots.len(), 2);
}

#[test]
fn a_screenshot_found_before_its_session_ends_is_matched_later() {
    let dir = tempfile::tempdir().unwrap();
    let shots = dir.path().join("Screenshots");
    touch(&shots.join("Screenshot_20261103_191505.png"), None);
    let folders = vec![Folder {
        path: shots,
        game: None,
        clips: false,
    }];
    let cache = dir.path().join("screenshots.json");
    assert!(build(&folders, &[], &cache).shots.is_empty());
    let start = local("2026-11-03 19:00:00");
    let sessions = vec![session("gog:hades", &rfc3339(start), 3600)];
    assert_eq!(build(&folders, &sessions, &cache).shots.len(), 1);
}

#[test]
fn clip_folders_name_their_game_and_hold_videos() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Irori");
    touch(&root.join("Hades/Hades 2026-11-03 19-15-05.mp4"), None);
    touch(&root.join("Gone/Gone 2026-11-03 19-20-00.mp4"), None);
    touch(&root.join("loose.mp4"), None);
    let folders = clip_folders(&root, |name| (name == "Hades").then(|| "gog:hades".into()));
    assert_eq!(
        folders,
        vec![
            Folder {
                path: root.join("Gone"),
                game: None,
                clips: true,
            },
            Folder {
                path: root.join("Hades"),
                game: Some("gog:hades".into()),
                clips: true,
            },
        ]
    );
    // The folder of a game no longer in the library goes by its sessions.
    let start = local("2026-11-03 19:00:00");
    let sessions = vec![session("legendary:Gone", &rfc3339(start), 3600)];
    let index = build(&folders, &sessions, &dir.path().join("screenshots.json"));
    let got: Vec<(&str, bool)> = index
        .shots
        .iter()
        .map(|s| (s.game.as_str(), s.video))
        .collect();
    assert_eq!(got, vec![("legendary:Gone", true), ("gog:hades", true)]);
    // Clip folders are not offered as places to save screenshots.
    assert!(index.folders.is_empty());
    assert!(clip_folders(&dir.path().join("missing"), |_| None).is_empty());
}

#[test]
fn a_long_session_is_found_behind_later_short_ones() {
    let start = 1_000_000;
    let sessions = vec![
        session("gog:long", &rfc3339(start), 10_000),
        session("gog:short", &rfc3339(start + 100), 10),
        session("gog:short", &rfc3339(start + 200), 10),
    ];
    let w = Played::new(&sessions);
    assert_eq!(w.game_at(start + 105), Some("gog:short"));
    assert_eq!(w.game_at(start + 5000), Some("gog:long"));
    assert_eq!(w.game_at(start - 4), Some("gog:long"));
    assert_eq!(w.game_at(start - 60), None);
    assert_eq!(w.game_at(start + 10_031), None);
}
