use super::*;

#[test]
fn bool_and_percent_and_str_specs_round_trip() {
    let mut g = GameSettings::default();
    for spec in BOOL_ROW_SPECS {
        let before = (spec.get)(&g);
        (spec.toggle)(&mut g);
        assert_ne!((spec.get)(&g), before, "bool spec {:?} toggled", spec.id);
    }
    for spec in PERCENT_ROW_SPECS {
        (spec.set)(&mut g, 50);
        assert_eq!((spec.get)(&g), 50, "percent spec {:?}", spec.id);
    }
    for spec in STR_CHOICE_SPECS {
        let opt = spec.options[spec.options.len() - 1];
        (spec.set)(&mut g, opt);
        assert_eq!((spec.get)(&g), opt, "str choice spec {:?}", spec.id);
    }
}

#[test]
fn hud_metric_specs_toggle_and_mark_custom() {
    for spec in HUD_METRIC_ROW_SPECS {
        let mut p = MangoHudProfile::default();
        let before = (spec.get)(&p);
        (spec.toggle)(&mut p);
        assert_ne!((spec.get)(&p), before, "hud metric {:?}", spec.id);
    }
}
