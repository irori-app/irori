use std::path::Path;

use irori_core::{GameInfo, GameOverrides, Runner};

use super::*;

fn store() -> GameInfo {
    GameInfo {
        runner: Some(Runner::Gog),
        title: "Hades".into(),
        art_cover: Some("https://cdn/cover.jpg".into()),
        art_logo: Some("https://cdn/logo.png".into()),
        ..Default::default()
    }
}

#[test]
fn choosing_art_keeps_the_other_overrides() {
    let before = GameOverrides {
        title: Some("Hades (2018)".into()),
        art_square: Some("/sq.png".into()),
        ..Default::default()
    };
    let g = store();
    let next = with_art(
        &before,
        Some(&g),
        ArtSlot::Background,
        Some(" /bg.png ".into()),
    );
    assert_eq!(next.art_background.as_deref(), Some("/bg.png"));
    assert_eq!(next.title.as_deref(), Some("Hades (2018)"));
    assert_eq!(next.art_square.as_deref(), Some("/sq.png"));
    assert_eq!(source(&next, Some(&g), ArtSlot::Background), Source::File);
    assert_eq!(source(&next, Some(&g), ArtSlot::Cover), Source::Store);
    assert_eq!(source(&next, None, ArtSlot::Cover), Source::None);
}

#[test]
fn the_stores_own_art_is_no_override() {
    let g = store();
    let o = with_art(
        &GameOverrides::default(),
        Some(&g),
        ArtSlot::Logo,
        Some("https://cdn/logo.png".into()),
    );
    assert!(o.is_empty());
    let o = with_art(
        &GameOverrides::default(),
        Some(&g),
        ArtSlot::Cover,
        Some("https://cdn2.steamgriddb.com/grid/x.png".into()),
    );
    assert_eq!(source(&o, Some(&g), ArtSlot::Cover), Source::Web);
    // Resetting removes it again.
    assert!(with_art(&o, Some(&g), ArtSlot::Cover, None).is_empty());
}

#[test]
fn local_path_matches_sideload_file_url_without_creating_override() {
    let local_path = if cfg!(windows) {
        r"C:\art folder\cover.png"
    } else {
        "/art folder/cover.png"
    };
    let file_url = url::Url::from_file_path(local_path)
        .expect("absolute path converts to file URL")
        .to_string();
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        title: "Custom Game".into(),
        art_cover: Some(file_url),
        ..Default::default()
    };

    let o = with_art(
        &GameOverrides::default(),
        Some(&sideload),
        ArtSlot::Cover,
        Some(local_path.to_string()),
    );
    assert!(
        o.is_empty(),
        "picking the same local file as SideloadStore's file:// URL must not store a redundant override"
    );
    assert_eq!(source(&o, Some(&sideload), ArtSlot::Cover), Source::Store);
}

#[test]
fn cleared_sideload_cover_does_not_bleed_background_into_cover_slot() {
    // SideloadStore mirrors background_art into art_square when cover_art is
    // empty so library tiles still render an image. The Cover slot in Game
    // Settings must still report None rather than showing the background.
    let sideload = GameInfo {
        runner: Some(Runner::Sideload),
        title: "Custom Game".into(),
        art_cover: None,
        art_square: Some("https://cdn/bg.jpg".into()),
        art_background: Some("https://cdn/bg.jpg".into()),
        ..Default::default()
    };
    assert_eq!(store_art(&sideload, ArtSlot::Cover), None);
    assert_eq!(
        store_art(&sideload, ArtSlot::Background),
        Some("https://cdn/bg.jpg")
    );
    assert_eq!(
        source(&GameOverrides::default(), Some(&sideload), ArtSlot::Cover),
        Source::None
    );
    assert_eq!(
        source(
            &GameOverrides::default(),
            Some(&sideload),
            ArtSlot::Background
        ),
        Source::Store
    );

    // Non-sideload stores still fall back via cover_art() when only square art exists.
    let store_square_only = GameInfo {
        runner: Some(Runner::Gog),
        title: "Square Only".into(),
        art_cover: None,
        art_square: Some("https://cdn/square.jpg".into()),
        ..Default::default()
    };
    assert_eq!(
        store_art(&store_square_only, ArtSlot::Cover),
        Some("https://cdn/square.jpg")
    );
}

#[test]
fn only_images_are_accepted() {
    assert!(is_image(Path::new("/a/b/Cover.PNG")));
    assert!(is_image(Path::new("shot.webp")));
    assert!(is_image(Path::new("cover.gif")));
    assert!(is_image(Path::new("BANNER.GIF")));
    assert!(!is_image(Path::new("game.exe")));
    assert!(!is_image(Path::new("icon.ico")));
    assert!(!is_image(Path::new("noext")));

    assert!(is_icon_file(Path::new("icon.png")));
    assert!(is_icon_file(Path::new("icon.gif")));
    assert!(is_icon_file(Path::new("icon.ICO")));
    assert!(is_icon_file(Path::new("GTAIV.EXE")));
    assert!(!is_icon_file(Path::new("readme.txt")));
    assert!(is_exe(Path::new("GTAIV.exe")));
    assert!(!is_exe(Path::new("icon.ico")));
}

#[test]
fn icon_slot_reports_program_override_and_store_sources() {
    let g = GameInfo {
        runner: Some(Runner::Gog),
        title: "Hades".into(),
        art_icon: Some("https://cdn/store-icon.png".into()),
        ..Default::default()
    };
    let empty = GameOverrides::default();
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, true, true),
        Source::Program
    );
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, true, false),
        Source::Store
    );
    assert_eq!(
        source_with_exe(&empty, Some(&g), ArtSlot::Icon, false, true),
        Source::Store
    );

    let custom = with_art(
        &empty,
        Some(&g),
        ArtSlot::Icon,
        Some("https://cdn2.steamgriddb.com/icon/1.png".into()),
    );
    assert_eq!(
        source_with_exe(&custom, Some(&g), ArtSlot::Icon, true, true),
        Source::Web
    );
    assert!(with_art(&custom, Some(&g), ArtSlot::Icon, None).is_empty());
}

#[test]
fn screenshots_only_apply_to_cover_wide_and_background() {
    assert!(accepts_screenshot(ArtSlot::Cover));
    assert!(accepts_screenshot(ArtSlot::Wide));
    assert!(accepts_screenshot(ArtSlot::Background));
    assert!(!accepts_screenshot(ArtSlot::Logo));
    assert!(!accepts_screenshot(ArtSlot::Icon));
}

#[test]
fn local_runners_avoid_store_copy() {
    assert!(is_local_runner(Runner::Sideload));
    assert!(is_local_runner(Runner::Emulation));
    assert!(is_local_runner(Runner::Launchers));
    assert!(!is_local_runner(Runner::Gog));
    assert!(!is_local_runner(Runner::Steam));
    assert!(!is_local_runner(Runner::Legendary));
}

#[test]
fn clear_all_art_preserves_non_panel_overrides() {
    let before = GameOverrides {
        title: Some("Diablo IV".into()),
        art_cover: Some("https://cdn/cover.png".into()),
        art_square: Some("/keep-square.png".into()),
        art_wide: Some("https://cdn/wide.png".into()),
        art_background: Some("/bg.png".into()),
        art_logo: Some("https://cdn/logo.png".into()),
        art_icon: Some("/icon.png".into()),
        ..Default::default()
    };
    let cleared = clear_all_art(&before);
    assert_eq!(cleared.title.as_deref(), Some("Diablo IV"));
    assert_eq!(cleared.art_square.as_deref(), Some("/keep-square.png"));
    assert_eq!(cleared.art_cover, None);
    assert_eq!(cleared.art_wide, None);
    assert_eq!(cleared.art_background, None);
    assert_eq!(cleared.art_logo, None);
    assert_eq!(cleared.art_icon, None);
}

#[test]
fn custom_count_counts_only_file_and_web_overrides() {
    let g = store();
    let empty = GameOverrides::default();
    assert_eq!(custom_count(&empty, Some(&g), true, true), 0);

    let one = with_art(
        &empty,
        Some(&g),
        ArtSlot::Wide,
        Some("https://cdn2.steamgriddb.com/wide.png".into()),
    );
    assert_eq!(custom_count(&one, Some(&g), true, true), 1);

    let two = with_art(&one, Some(&g), ArtSlot::Background, Some("/bg.png".into()));
    assert_eq!(custom_count(&two, Some(&g), true, true), 2);
}

#[test]
fn auto_artwork_badge_and_cleared_tombstones_behave_cleanly() {
    use super::slots::source_with_auto;

    let g = store();
    let empty = GameOverrides::default();
    // Missing store slot with learned auto art shows Source::Auto.
    assert_eq!(
        source_with_auto(&empty, Some(&g), ArtSlot::Background, false, false, true),
        Source::Auto
    );
    // Clearing an auto slot writes a cleared_art tombstone and hides Source::Auto.
    let cleared = clear_auto_slot(&empty, ArtSlot::Background);
    assert!(cleared.is_art_cleared(irori_core::ArtSlotKind::Background));
    assert_eq!(
        source_with_auto(&cleared, Some(&g), ArtSlot::Background, false, false, true),
        Source::None
    );
    // Explicitly setting artwork removes the tombstone.
    let restored = with_art(
        &cleared,
        Some(&g),
        ArtSlot::Background,
        Some("https://cdn/custom-bg.jpg".into()),
    );
    assert!(!restored.is_art_cleared(irori_core::ArtSlotKind::Background));
    assert_eq!(
        source_with_auto(&restored, Some(&g), ArtSlot::Background, false, false, true),
        Source::Web
    );
    // Reset all removes all tombstones as well.
    let reset = clear_all_art(&cleared);
    assert!(reset.cleared_art.is_empty());
}

#[test]
fn physical_media_row_is_emulation_only_and_resets_cleanly() {
    assert!(show_physical_media_row(Runner::Emulation, true));
    assert!(!show_physical_media_row(Runner::Emulation, false));
    assert!(!show_physical_media_row(Runner::Steam, true));
    assert!(!show_physical_media_row(Runner::Sideload, true));

    assert!(is_physical_media_file(Path::new("cart.png")));
    assert!(is_physical_media_file(Path::new("disc.WEBP")));
    assert!(!is_physical_media_file(Path::new("scan.jpg")));

    let rom = GameInfo {
        runner: Some(Runner::Emulation),
        system: Some("snes".into()),
        art_media: vec!["https://images.launchbox-app.com/snes-cart.png".into()],
        ..Default::default()
    };
    let empty = GameOverrides::default();
    assert_eq!(
        effective_physical_media(&empty, Some(&rom)),
        ["https://images.launchbox-app.com/snes-cart.png"]
    );
    let custom = GameOverrides {
        art_media: Some("/custom/cart.png".into()),
        ..Default::default()
    };
    assert_eq!(
        effective_physical_media(&custom, Some(&rom)),
        ["/custom/cart.png"]
    );
    assert_eq!(custom_count(&custom, Some(&rom), false, false), 1);

    let hidden = GameOverrides {
        art_media: Some(String::new()),
        ..Default::default()
    };
    assert!(effective_physical_media(&hidden, Some(&rom)).is_empty());
    assert_eq!(custom_count(&hidden, Some(&rom), false, false), 1);

    let cleared = clear_all_art(&custom);
    assert_eq!(cleared.art_media, None);
    assert_eq!(custom_count(&cleared, Some(&rom), false, false), 0);

    // Console-aware labels resolve non-empty distinct strings for cartridge vs disc.
    assert_ne!(
        physical_media_label(Some("snes")),
        physical_media_label(Some("ps2"))
    );
    assert_ne!(
        physical_media_label(Some("ps2")),
        physical_media_label(None)
    );
}

#[gpui_kit::test]
fn physical_media_variant_strip_renders_and_switches_override_on_click(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use anyhow::{Result, bail};
    use gpui_kit::{AppContext as _, Bounds, Modifiers, WindowBounds, WindowOptions, px, size};
    use irori_core::{
        DynStore, ExtraInfo, GameId, InstallInfo, InstallInfoQuery, InstallPlatform,
        InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths,
        RemoveArgs, Store, UpdateRequest, UserInfo, async_trait,
    };
    use irori_services::Backend;

    struct SingleEmuStore(Arc<GameInfo>);

    #[async_trait]
    impl Store for SingleEmuStore {
        fn runner(&self) -> Runner {
            Runner::Emulation
        }
        async fn init(&self) -> Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> Result<UserInfo> {
            bail!("unsupported")
        }
        async fn logout(&self) -> Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            vec![self.0.clone()]
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            (self.0.app_name == app_name).then(|| self.0.clone())
        }
        async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> Result<InstallInfo> {
            bail!("unsupported")
        }
        async fn updatable_games(&self) -> Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
            bail!("unsupported")
        }
        async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
            bail!("unsupported")
        }
        async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
            bail!("unsupported")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
            bail!("unsupported")
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
            bail!("unsupported")
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
            bail!("unsupported")
        }
        async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
            bail!("unsupported")
        }
    }

    fn write_cutout_png(path: &Path, rgba: [u8; 4]) {
        let mut img = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 0]));
        for y in 6..26 {
            for x in 4..28 {
                img.put_pixel(x, y, image::Rgba(rgba));
            }
        }
        img.save(path).expect("save cutout png");
    }

    cx.executor().allow_parking();
    let root = tempfile::tempdir().expect("tempdir").keep();
    let _ = Paths::init(Paths::under(&root));
    let dir = Paths::get().cache.join("ui-media-variant-strip");
    std::fs::create_dir_all(&dir).unwrap();
    let cart_a = dir.join("cart-usa.png");
    let cart_b = dir.join("cart-fanart.png");
    write_cutout_png(&cart_a, [210, 40, 40, 255]);
    write_cutout_png(&cart_b, [40, 110, 220, 255]);
    let cart_a_str = cart_a.to_string_lossy().into_owned();
    let cart_b_str = cart_b.to_string_lossy().into_owned();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "snes/chrono".into(),
            title: "Chrono Trigger".into(),
            system: Some("snes".into()),
            is_installed: true,
            art_media: vec![cart_a_str, cart_b_str.clone()],
            ..Default::default()
        }
        .finalize(),
    );
    let id = GameId::new(Runner::Emulation, "snes/chrono");
    let backend =
        Backend::start_for_tests(move |_, _| vec![Arc::new(SingleEmuStore(game)) as DynStore])
            .expect("backend");
    backend
        .settings
        .update_app(|s| s.physical_media_logos = true);

    let deadline = Instant::now() + Duration::from_secs(5);
    while backend.game(&id).is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(backend.game(&id).is_some());

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });
    let panel_id = id.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1280.), px(960.)),
                ))),
                ..Default::default()
            },
            cx,
            move |window, cx| cx.new(|cx| ArtworkPanel::new(panel_id, window, cx)),
        )
        .expect("open artwork panel window")
    });

    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let wait_until = Instant::now() + Duration::from_secs(10);
    let (b0, b1) = loop {
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        if let (Some(b0), Some(b1)) = (
            vcx.debug_bounds("art-media-variant-0"),
            vcx.debug_bounds("art-media-variant-1"),
        ) {
            break (b0, b1);
        }
        assert!(
            Instant::now() < wait_until,
            "physical media variant thumbnails never decoded/rendered"
        );
        std::thread::sleep(Duration::from_millis(20));
    };

    // Clicking variant 1 sets overrides.art_media to the second candidate.
    vcx.simulate_click(b1.center(), Modifiers::default());
    vcx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let current = backend
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .and_then(|o| o.art_media.clone());
        if current.as_deref() == Some(cart_b_str.as_str()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "clicking variant 1 did not persist art_media override (got {current:?})"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // Clicking variant 0 clears the override back to the default LaunchBox pick.
    vcx.simulate_click(b0.center(), Modifiers::default());
    vcx.run_until_parked();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let current = backend
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .and_then(|o| o.art_media.clone());
        if current.is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "clicking variant 0 did not reset art_media override (got {current:?})"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn settings_artwork_panel_main_track_persists_and_clears_on_folder_change(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let paths_root =
        std::env::temp_dir().join(format!("irori-settings-art-{}", std::process::id()));
    let _ = irori_core::Paths::init(irori_core::Paths::under(&paths_root));
    let dir_a = tempfile::tempdir().expect("music dir a");
    let dir_b = tempfile::tempdir().expect("music dir b");
    std::fs::write(dir_a.path().join("01_title.mp3"), b"fake").unwrap();
    std::fs::write(dir_a.path().join("02_boss.mp3"), b"fake").unwrap();
    let path_a = dir_a.path().to_string_lossy().into_owned();
    let path_b = dir_b.path().to_string_lossy().into_owned();

    let id = irori_core::GameId::new(Runner::Gog, "hades-audio");
    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend.userdata.set_overrides(
        &id,
        GameOverrides {
            preview_audio: Some(path_a.clone()),
            ..Default::default()
        },
    );

    let (handle, panel) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        gpui_kit::open_window(
            gpui_kit::WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                    gpui_kit::Bounds::centered(
                        None,
                        gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(640.)),
                        cx,
                    ),
                )),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| ArtworkPanel::new(id.clone(), window, cx)),
        )
        .expect("open window")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let tracks = panel.read_with(&vcx, |p, _| p.media.audio.tracks.clone());
        if tracks.len() == 2 {
            assert_eq!(tracks, vec!["01_title.mp3", "02_boss.mp3"]);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out loading folder tracks (got {tracks:?})"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Select main track and verify it persists in GameOverrides.
    panel.update(&mut vcx, |p, cx| {
        p.set_main_track(Some("02_boss.mp3".into()), cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let saved = backend
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .and_then(|o| o.preview_audio_main_track.clone());
        if saved.as_deref() == Some("02_boss.mp3") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "main track did not persist (got {saved:?})"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Changing the folder clears preview_audio_main_track automatically.
    panel.update(&mut vcx, |p, cx| {
        p.set_media(media_io::MediaKind::Audio, Some(path_b.clone()), cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        let ov = backend
            .userdata
            .snapshot()
            .overrides
            .get(&id.key())
            .cloned()
            .unwrap_or_default();
        if ov.preview_audio.as_deref() == Some(path_b.as_str()) {
            assert_eq!(ov.preview_audio_main_track, None);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "folder change did not persist (got {ov:?})"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
