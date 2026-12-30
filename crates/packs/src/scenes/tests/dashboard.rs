#[test]
fn dashboard_order_and_spacing_revert_when_layout_is_off() {
    use crate::{
        scenes::{Dashboard, Facts, Preset, motion::Safety},
        surfaces::Template,
    };
    let facts = Facts::viewport(1280., 800., 16.);
    for id in ["desktop.stats", "desktop.downloads"] {
        let scene = Preset::Showcase
            .scene(Template::Dashboard)
            .prepare(id)
            .unwrap();
        let other = Preset::Compact
            .scene(Template::Dashboard)
            .prepare(id)
            .unwrap();
        let choice = irori_settings_schema::settings::SceneChoice {
            layout: true,
            motion: true,
            ..Default::default()
        };
        let resolve = |scene, choice| {
            Dashboard::resolve(Some((scene, choice)), facts, Safety::default(), false, 1.25)
        };
        let big = resolve(&scene, &choice);
        assert!(big.rows.is_some() && big.summary.is_some());
        assert_eq!((big.rows_first, big.gap), (true, 1.));
        let small = resolve(&other, &choice);
        assert_eq!((small.rows_first, small.gap), (false, 0.25));
        let off = irori_settings_schema::settings::SceneChoice::default();
        let native = resolve(&scene, &off);
        assert_eq!((native.rows_first, native.gap), (false, 1.25));
        let stock = Dashboard::resolve(None, facts, Safety::default(), true, 1.);
        assert!(stock.rows.is_none() && stock.summary.is_none());
        assert_eq!((stock.rows_first, stock.gap), (true, 1.));
    }
}

#[test]
fn responsive_panel_switch_keeps_native_roles_and_motion() {
    use crate::{
        scenes::{Dashboard, Edit, Facts, Kind, Preset, motion::Safety},
        surfaces::Template,
    };
    let choice = irori_settings_schema::settings::SceneChoice {
        layout: true,
        motion: true,
        ..Default::default()
    };
    for id in [
        "desktop.stats",
        "desktop.downloads",
        "desktop.wine-prefix",
        "desktop.emulators",
    ] {
        let base = Preset::Showcase.scene(Template::Dashboard);
        let (row, sel) = base.edited(id, "root", Edit::Direction(Kind::Row)).unwrap();
        assert_eq!(sel, "root");
        assert_eq!(row.motion, base.motion);
        let doc = row.prepare(id).unwrap();
        let plan = |width: f32| {
            Dashboard::resolve(
                Some((&doc, &choice)),
                Facts::viewport(width, 800., 16.),
                Safety::default(),
                false,
                1.,
            )
        };
        assert_eq!(plan(1280.).split, Some(false));
        assert_eq!(plan(1920.).split, Some(true));
        assert!(plan(1920.).rows_first);
        assert!(row.edited(id, "rows", Edit::Direction(Kind::Row)).is_err());
        let (back, _) = row
            .edited(id, "root", Edit::Direction(Kind::Column))
            .unwrap();
        assert_eq!(back, base);
        assert_eq!(
            Dashboard::resolve(None, Facts::default(), Safety::default(), false, 1.).split,
            None
        );
    }
}
