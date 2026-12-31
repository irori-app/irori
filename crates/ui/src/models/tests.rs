use super::*;

fn accounts(users: &[(Runner, bool)]) -> AccountsModel {
    let local = || UserInfo {
        account_id: "local".into(),
        display_name: "Local".into(),
    };
    AccountsModel {
        users: users
            .iter()
            .map(|(runner, signed_in)| (runner.clone(), signed_in.then(local)))
            .collect(),
        accounts: BTreeMap::new(),
        expired: BTreeMap::new(),
        online: true,
    }
}

#[test]
fn stores_without_accounts_do_not_count_as_logged_in() {
    let fresh = accounts(&[
        (Runner::Legendary, false),
        (Runner::Gog, false),
        (Runner::Steam, true),
        (Runner::Sideload, true),
        (Runner::Emulation, true),
        (Runner::Launchers, true),
    ]);
    assert!(!fresh.any_logged_in());

    let signed_in = accounts(&[(Runner::Gog, true), (Runner::Emulation, true)]);
    assert!(signed_in.any_logged_in());
}

#[gpui_kit::test]
fn volatile_cache_clear_drops_local_art_and_restore_reloads_for_playing_track(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::OnceLock;

    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("tempdir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });

    cx.executor().allow_parking();
    let art_path = dir.path().join("cover.png");
    image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 80, 40, 255]))
        .save_with_format(&art_path, image::ImageFormat::Png)
        .expect("write local cover png");
    let art_url = format!("file://{}", art_path.display());

    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("test backend");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
        let np_entity = models(cx).now_playing.clone();
        np_entity.update(cx, |np, _| {
            np.state = irori_services::now_playing::NowPlayingState {
                players: vec![irori_services::now_playing::MediaPlayerInfo {
                    id: "test-player".into(),
                    identity: "Test Player".into(),
                    title: "Track".into(),
                    artist: String::new(),
                    album: String::new(),
                    art_url: Some(art_url.clone()),
                    art_rev: 1,
                    playing: true,
                    volume_percent: None,
                    duration_secs: 180,
                }],
                selected: Some("test-player".into()),
                ytm_rs_installed: false,
            };
        });
        sync_now_playing_local_art(&backend, &np_entity, cx);
    });
    for _ in 0..40 {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).now_playing.read(cx).local_art.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        cx.read(|cx| models(cx).now_playing.read(cx).local_art.is_some()),
        "initial local art should load"
    );

    // Tray-hide volatile clear must drop local_art and local_art_key.
    cx.update(clear_volatile_caches);
    cx.read(|cx| {
        let np = models(cx).now_playing.read(cx);
        assert!(np.local_art.is_none());
        assert!(np.local_art_key.is_none());
    });

    // Window reopen (`restore_volatile_caches`) must reload local_art immediately
    // for an already-playing track without waiting for a new MPRIS event.
    cx.update(restore_volatile_caches);
    for _ in 0..40 {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).now_playing.read(cx).local_art.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        cx.read(|cx| models(cx).now_playing.read(cx).local_art.is_some()),
        "restore_volatile_caches must reload local_art for an already-playing track"
    );
}

#[gpui_kit::test]
fn user_data_changed_updates_rating_without_bumping_extra_revision(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::OnceLock;

    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let _dir = ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("tempdir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });

    cx.executor().allow_parking();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("test backend");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
    });
    cx.run_until_parked();

    let id = GameId::new(Runner::Gog, "rating-model-test");
    let (initial_extra_rev, initial_snap_rev) = cx.read(|cx| {
        let lib = models(cx).library.read(cx);
        (lib.extra_revision(&id), lib.snapshot.revision)
    });

    backend.userdata.set_rating(&id, Some(4));
    for _ in 0..40 {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).library.read(cx).rating(&id) == Some(4)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.read(|cx| {
        let lib = models(cx).library.read(cx);
        assert_eq!(lib.rating(&id), Some(4));
        assert_eq!(
            lib.extra_revision(&id),
            initial_extra_rev,
            "rating change must not bump extra_revisions"
        );
        assert_eq!(
            lib.snapshot.revision, initial_snap_rev,
            "rating change must not trigger a library snapshot rebuild"
        );
    });

    backend.userdata.set_rating(&id, None);
    for _ in 0..40 {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).library.read(cx).rating(&id).is_none()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.read(|cx| {
        let lib = models(cx).library.read(cx);
        assert_eq!(lib.rating(&id), None);
        assert_eq!(lib.extra_revision(&id), initial_extra_rev);
        assert_eq!(lib.snapshot.revision, initial_snap_rev);
    });

    // Editing overrides still emits GameChanged and bumps extra_revision.
    backend.userdata.set_overrides(
        &id,
        irori_core::game::GameOverrides {
            title: Some("Renamed".into()),
            ..Default::default()
        },
    );
    for _ in 0..40 {
        cx.run_until_parked();
        if cx.read(|cx| models(cx).library.read(cx).extra_revision(&id) > initial_extra_rev) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        cx.read(|cx| models(cx).library.read(cx).extra_revision(&id) > initial_extra_rev),
        "override edits must still bump extra_revisions"
    );
}
