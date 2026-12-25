use super::*;

fn display(name: &str) -> Display {
    Display {
        connector: "DP-1".into(),
        name: Some(name.into()),
        enabled: true,
        primary: true,
        current: Some(DisplayMode {
            width: 2560,
            height: 1440,
            refresh_mhz: Some(164_958),
        }),
        ..Default::default()
    }
}

fn report(displays: Vec<Display>) -> DisplayReport {
    DisplayReport {
        displays,
        source: "test".into(),
        lists_modes: true,
    }
}

#[test]
fn hdr_hints_follow_the_displays() {
    let mut d = display("M32QC");
    d.hdr_on = Some(true);
    let (key, args) = hint("enableHDR", &report(vec![d.clone()])).unwrap();
    assert_eq!(key, "settings.display.hint_hdr_on");
    assert_eq!(args, [("display", "M32QC".to_string())]);

    d.hdr_on = Some(false);
    d.hdr_capable = Some(true);
    assert_eq!(
        hint("gamescope.enableHdr", &report(vec![d.clone()]))
            .unwrap()
            .0,
        "settings.display.hint_hdr_off"
    );
    d.hdr_on = None;
    assert_eq!(
        hint("enableHDR", &report(vec![d.clone()])).unwrap().0,
        "settings.display.hint_hdr_capable"
    );
    d.hdr_capable = Some(false);
    assert_eq!(
        hint("enableHDR", &report(vec![d.clone()])).unwrap().0,
        "settings.display.hint_hdr_unsupported"
    );
    // Unknown says nothing rather than guess.
    d.hdr_capable = None;
    assert!(hint("enableHDR", &report(vec![d])).is_none());
    assert!(hint("enableHDR", &report(vec![])).is_none());
}

#[test]
fn vrr_follows_what_is_known() {
    let mut d = display("M32QC");
    assert!(vrr(&d).is_none());
    d.vrr_capable = Some(true);
    assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_supported");
    d.vrr_range = Some((48, 144));
    let (key, args) = vrr(&d).unwrap();
    assert_eq!(key, "settings.display.vrr_range");
    assert_eq!(args[1], ("max", "144".to_string()));
    d.vrr_on = Some(false);
    assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_off");
    d.vrr_on = Some(true);
    assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_on");
    d.vrr_on = None;
    d.vrr_capable = Some(false);
    assert_eq!(vrr(&d).unwrap().0, "settings.display.vrr_unsupported");
}

#[test]
fn gamescope_hints_name_the_main_display() {
    let (key, args) = hint("gamescope.upscaleWidth", &report(vec![display("M32QC")])).unwrap();
    assert_eq!(key, "settings.display.hint_mode");
    assert_eq!(args[0], ("display", "M32QC".to_string()));
    assert!(hint("gamescope.fpsLimiter", &report(vec![display("M32QC")])).is_some());
    let mut unknown = display("M32QC");
    unknown.current = None;
    assert!(hint("gamescope.upscaleWidth", &report(vec![unknown])).is_none());
    assert!(hint("wineVersion", &report(vec![display("M32QC")])).is_none());
}
