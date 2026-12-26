use super::*;

fn screen(uuid: &str, x: f32, w: f32, h: f32) -> Screen {
    Screen {
        uuid: uuid.into(),
        visible: Rect { x, y: 0.0, w, h },
    }
}

fn saved(display: &str, origin: Option<(f32, f32)>) -> Saved {
    Saved {
        size: (1200.0, 800.0),
        origin,
        display: display.into(),
        maximized: false,
    }
}

#[test]
fn a_zoomed_window_keeps_the_size_it_goes_back_to() {
    let before = saved("a", Some((100.0, 80.0)));
    let zoomed = Saved {
        size: (1920.0, 1055.0),
        origin: Some((0.0, 25.0)),
        display: "a".into(),
        maximized: true,
    };
    let kept = remember(&before, zoomed.clone(), false);
    assert!(kept.maximized);
    assert_eq!(kept.size, before.size);
    assert_eq!(kept.origin, before.origin);
    // Where the system gives the restore bounds, they are saved as given.
    assert_eq!(remember(&before, zoomed.clone(), true), zoomed);
    // A window that isn't maximized is saved as it is.
    let moved = saved("a", Some((300.0, 200.0)));
    assert_eq!(remember(&before, moved.clone(), false), moved);
}

#[test]
fn the_saved_maximized_state_comes_back() {
    let screens = [screen("a", 0.0, 1920.0, 1080.0)];
    let mut s = saved("a", Some((100.0, 80.0)));
    s.maximized = true;
    assert!(place(&s, &screens, Some(0), true).maximized);
}

#[test]
fn the_window_comes_back_where_it_was_on_its_display() {
    let screens = [
        screen("a", 0.0, 1920.0, 1080.0),
        screen("b", 1920.0, 2560.0, 1440.0),
    ];
    let p = place(&saved("b", Some((2000.0, 100.0))), &screens, Some(0), true);
    assert_eq!(p.screen, Some(1));
    assert_eq!(
        p.rect,
        Rect {
            x: 2000.0,
            y: 100.0,
            w: 1200.0,
            h: 800.0
        }
    );
}

#[test]
fn a_missing_display_opens_centred_on_the_primary() {
    let screens = [screen("a", 0.0, 1920.0, 1080.0)];
    let p = place(
        &saved("gone", Some((3000.0, 100.0))),
        &screens,
        Some(0),
        true,
    );
    assert_eq!(p.screen, Some(0));
    assert_eq!((p.rect.x, p.rect.y), (360.0, 140.0));
}

#[test]
fn a_window_off_its_display_is_centred_and_a_large_one_fits() {
    let screens = [screen("tv", 0.0, 1280.0, 720.0)];
    // Saved on a bigger screen, partly off this one.
    let mut s = saved("tv", Some((500.0, 300.0)));
    s.size = (1600.0, 1000.0);
    let p = place(&s, &screens, Some(0), true);
    assert_eq!(
        p.rect,
        Rect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 720.0
        }
    );
}

#[test]
fn wayland_keeps_size_and_display_but_not_the_place() {
    let screens = [
        screen("a", 0.0, 1920.0, 1080.0),
        screen("b", 1920.0, 2560.0, 1440.0),
    ];
    let p = place(&saved("b", Some((2000.0, 100.0))), &screens, Some(0), false);
    assert_eq!(p.screen, Some(1));
    assert_eq!((p.rect.x, p.rect.y), (1920.0 + 680.0, 320.0));
}

#[test]
fn small_saved_sizes_grow_to_the_minimum_and_maximized_stays() {
    let mut s = saved("", None);
    s.size = (300.0, 200.0);
    s.maximized = true;
    let p = place(&s, &[], None, true);
    assert_eq!((p.rect.w, p.rect.h), MIN);
    assert!(p.maximized);
}

#[test]
fn settings_round_trip() {
    let s = saved("b", Some((10.0, 20.0)));
    let mut prefs = UiPrefs::default();
    store(&s, &mut prefs);
    assert_eq!(Saved::from_prefs(&prefs), s);
}

#[test]
fn wayland_windowed_launch_scales_below_compositor_auto_maximize_threshold() {
    // 3072x1920 at 200% scaling (logical 1536x960) with no primary display
    // reported by Wayland and default 1440x900 window size.
    let screens = [screen("dp1", 0.0, 1536.0, 960.0)];
    let default = Saved::from_prefs(&UiPrefs::default());
    let p = place(&default, &screens, None, false);
    assert_eq!(p.screen, Some(0));
    assert!(!p.maximized);
    let ratio = (p.rect.w * p.rect.h) / (1536.0 * 960.0);
    assert!(
        ratio <= WAYLAND_MAX_WINDOWED_AREA + 0.01,
        "windowed ratio {ratio:.3} should stay below Mutter auto-maximize threshold"
    );
    assert!(p.rect.w >= WINDOW_MIN.0 && p.rect.h >= WINDOW_MIN.1);

    // Smaller 1280x800 display (2560x1600 at 200% or handheld) also scales down.
    let small = [screen("edp1", 0.0, 1280.0, 800.0)];
    let p_small = place(&default, &small, None, false);
    let small_ratio = (p_small.rect.w * p_small.rect.h) / (1280.0 * 800.0);
    assert!(small_ratio <= WAYLAND_MAX_WINDOWED_AREA + 0.01);

    // 1920x1080 at 100% keeps default 1440x900 untouched (62.5% <= 68%).
    let fhd = [screen("hdmi1", 0.0, 1920.0, 1080.0)];
    let p_fhd = place(&default, &fhd, None, false);
    assert_eq!((p_fhd.rect.w, p_fhd.rect.h), (1440.0, 900.0));

    // Maximized launches are not shrunk.
    let mut max = default;
    max.maximized = true;
    let p_max = place(&max, &screens, None, false);
    assert!(p_max.maximized);
    assert_eq!((p_max.rect.w, p_max.rect.h), (1440.0, 900.0));
}

#[test]
fn first_launch_on_large_display_opens_larger_without_overriding_saved_size() {
    let ultrawide = [screen("dp1", 0.0, 3128.0, 1310.0)];
    let default = Saved::from_prefs(&UiPrefs::default());
    let p = place(&default, &ultrawide, None, false);
    assert_eq!((p.rect.w, p.rect.h), LARGE_DISPLAY_INITIAL);

    // Once the user has a saved display/size, honor their saved dimensions.
    let mut user_saved = default;
    user_saved.display = "dp1".into();
    let p_saved = place(&user_saved, &ultrawide, None, false);
    assert_eq!((p_saved.rect.w, p_saved.rect.h), DEFAULT_SIZE);
}

#[test]
fn matches_preferred_display_by_uuid_connector_gdi_device_or_index() {
    let wl_dp2 = wayland_connector_uuid("DP-2");
    let win_disp2 = windows_device_uuid(r"\\.\DISPLAY2");
    let screens = [
        screen("1111-aaaa", 0.0, 1920.0, 1080.0),
        screen(&wl_dp2, 1920.0, 2560.0, 1440.0),
        screen(&win_disp2, 4480.0, 3840.0, 2160.0),
    ];
    assert_eq!(match_preferred_screen("1111-AAAA", &screens), Some(0));
    assert_eq!(match_preferred_screen("DP-2", &screens), Some(1));
    assert_eq!(match_preferred_screen(r"\\.\DISPLAY2", &screens), Some(2));
    assert_eq!(match_preferred_screen("index:0", &screens), Some(0));
    assert_eq!(match_preferred_screen("index:2", &screens), Some(2));
    assert_eq!(match_preferred_screen("index:9", &screens), None);
    assert_eq!(match_preferred_screen("", &screens), None);
}
