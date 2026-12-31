use gpui_kit::component::ThemeMode;

use super::*;

fn theme(mode: ThemeMode) -> ThemeConfig {
    let set: gpui_kit::component::ThemeSet =
        serde_json::from_str(include_str!("../../../../../assets/themes/irori.json")).unwrap();
    set.themes
        .into_iter()
        .find(|t| t.mode == mode)
        .expect("a theme of that mode")
}

#[test]
fn overrides_apply_per_mode_and_keep_the_rest() {
    let a = parse(
        r##"{
            "$schema": "x",
            "radius": 3,
            "colors": { "primary.background": "#112233", "border": null },
            "dark": { "colors": { "background": "#000000" } },
            "light": { "colors": { "background": "#ffffff" }, "shadow": false }
        }"##,
    )
    .unwrap();
    let dark = theme(ThemeMode::Dark);
    let over = a.over(&dark);
    assert_eq!(over.name, dark.name);
    assert_eq!(over.mode, ThemeMode::Dark);
    assert_eq!(over.radius, Some(3));
    assert_eq!(over.colors.primary.as_deref(), Some("#112233"));
    assert_eq!(over.colors.background.as_deref(), Some("#000000"));
    // `null` and untouched keys keep the theme's own.
    assert_eq!(over.colors.border, dark.colors.border);
    assert_eq!(over.colors.foreground, dark.colors.foreground);
    assert_eq!(over.shadow, dark.shadow);

    let light = theme(ThemeMode::Light);
    let over = a.over(&light);
    assert_eq!(over.colors.background.as_deref(), Some("#ffffff"));
    assert_eq!(over.shadow, Some(false));
}

#[test]
fn nothing_to_lay_over_is_the_theme_itself() {
    let dark = theme(ThemeMode::Dark);
    let over = parse("  \n").unwrap().over(&dark);
    assert_eq!(
        serde_json::to_value(&over).unwrap(),
        serde_json::to_value(&dark).unwrap()
    );
    // Only the light mode is overridden: dark stays as it was.
    let over = parse(r##"{"light": {"radius": 1}}"##).unwrap().over(&dark);
    assert_eq!(
        serde_json::to_value(&over).unwrap(),
        serde_json::to_value(&dark).unwrap()
    );
}

#[test]
fn mistakes_are_named() {
    let error = |text: &str| parse(text).unwrap_err();
    assert!(error("{ \"radius\": 3,").contains("line 1"));
    assert!(error("[1, 2]").contains("JSON object"));
    assert!(error(r#"{"radios": 3}"#).contains("“radios”"));
    assert!(
        error(r##"{"colors": {"primry.background": "#fff"}}"##)
            .contains("“colors.primry.background”")
    );
    assert!(
        error(r#"{"dark": {"colors": {"background": "nope"}}}"#)
            .contains("“dark.colors.background”")
    );
    assert!(error(r#"{"colors": {"background": 12}}"#).contains("not a colour"));
    assert!(error(r#"{"radius": "big"}"#).contains("invalid type"));
    assert!(error(r#"{"name": "Mine"}"#).contains("“name”"));
    assert!(error(r#"{"dark": {"mode": "light"}}"#).contains("“dark.mode”"));
    assert!(error(r#"{"dark": 1}"#).contains("“dark” must be an object"));
    assert!(error(r#"{"dark": {"light": {}}}"#).contains("top of the file"));
    assert!(error(r#"{"colors": "red"}"#).contains("must be an object"));
}

#[test]
fn reads_tell_missing_from_broken_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    assert_eq!(read(&file), Read::Missing);
    std::fs::write(&file, r##"{"colors": {"ring": "#ff0000"}}"##).unwrap();
    assert!(matches!(read(&file), Read::Found(_)));
    std::fs::write(&file, "{").unwrap();
    assert!(matches!(read(&file), Read::Invalid(_)));
    std::fs::write(&file, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
    assert!(matches!(read(&file), Read::Invalid(e) if e.contains("larger")));
}

#[test]
fn the_tracker_applies_changes_and_reports_each_mistake_once() {
    let a = parse(r##"{"radius": 2}"##).unwrap();
    let b = parse(r##"{"radius": 4}"##).unwrap();
    let mut t = Tracker::default();
    assert_eq!(t.next(Read::Missing), None);
    assert_eq!(t.next(Read::Found(a.clone())), Some(Step::Apply(a.clone())));
    // Saved again unchanged.
    assert_eq!(t.next(Read::Found(a.clone())), None);
    // A mistake keeps the look and is told once, until it changes.
    assert_eq!(
        t.next(Read::Invalid("x".into())),
        Some(Step::Report("x".into()))
    );
    assert_eq!(t.next(Read::Invalid("x".into())), None);
    assert_eq!(
        t.next(Read::Invalid("y".into())),
        Some(Step::Report("y".into()))
    );
    // Fixed back to what shows: nothing to redo.
    assert_eq!(t.next(Read::Found(a.clone())), None);
    assert_eq!(
        t.next(Read::Invalid("x".into())),
        Some(Step::Report("x".into()))
    );
    assert_eq!(t.next(Read::Found(b.clone())), Some(Step::Apply(b)));
    // Emptied or removed: the overrides go, once.
    assert_eq!(
        t.next(Read::Found(Appearance::default())),
        Some(Step::Clear)
    );
    assert_eq!(t.next(Read::Missing), None);
    assert_eq!(t.next(Read::Found(a.clone())), Some(Step::Apply(a)));
    assert_eq!(t.next(Read::Missing), Some(Step::Clear));
}

/// Runs the app until `done` holds, letting real time pass for the file
/// watch and the app's clock for the settling delay.
fn wait_for(cx: &mut gpui_kit::TestAppContext, mut done: impl FnMut(&mut App) -> bool) -> bool {
    for _ in 0..100 {
        cx.run_until_parked();
        if cx.update(&mut done) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
        cx.executor().advance_clock(Duration::from_millis(300));
    }
    false
}

#[gpui_kit::test]
fn saves_apply_live_and_a_broken_file_keeps_the_look(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let file = dir.join(FILE_NAME);
    let colors = |hex: &str| format!(r#"{{"colors": {{"background": "{hex}"}}}}"#);
    std::fs::write(&file, colors("#123456")).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        crate::theme::apply(&irori_settings_schema::UiPrefs::default(), None, cx);
        follow_file(file.clone(), cx);
    });
    // GPUI keeps colours as HSL, which can move a channel by one.
    let shows = |cx: &mut App, hex: u32| {
        let (shown, wanted) = (cx.theme().background.to_rgb(), gpui_kit::rgb(hex));
        [shown.r - wanted.r, shown.g - wanted.g, shown.b - wanted.b]
            .iter()
            .all(|d| d.abs() < 1.5 / 255.0)
    };
    assert!(cx.update(|cx| shows(cx, 0x123456)), "the first read");

    // Saved the way editors do: a new file renamed over the old one.
    let partial = dir.join("appearance.json.tmp");
    std::fs::write(&partial, colors("#654321")).unwrap();
    std::fs::rename(&partial, &file).unwrap();
    assert!(
        wait_for(cx, |cx| shows(cx, 0x654321)),
        "the save never applied"
    );

    // A mistake keeps the look as it is.
    std::fs::write(&file, r##"{"colors": {"background": "#zz"}}"##).unwrap();
    std::fs::write(&file, colors("not a colour")).unwrap();
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(50));
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.run_until_parked();
    }
    assert!(
        cx.update(|cx| shows(cx, 0x654321)),
        "a broken file changed the look"
    );

    // Removed: the theme's own colours return.
    std::fs::remove_file(&file).unwrap();
    assert!(
        wait_for(cx, |cx| !shows(cx, 0x654321)),
        "removing the file kept its colours"
    );
}

#[test]
fn every_bundled_theme_survives_the_round_trip() {
    let a = parse(r##"{"colors": {"ring": "#ff0000"}}"##).unwrap();
    for json in crate::theme::bundled() {
        let set: gpui_kit::component::ThemeSet = serde_json::from_str(json).unwrap();
        for t in set.themes {
            let over = a.over(&t);
            assert_eq!(over.colors.ring.as_deref(), Some("#ff0000"), "{}", t.name);
            let mut before = serde_json::to_value(&t).unwrap();
            let mut after = serde_json::to_value(&over).unwrap();
            before["colors"]["ring"] = Value::Null;
            after["colors"]["ring"] = Value::Null;
            assert_eq!(before, after, "{}", t.name);
        }
    }
}
