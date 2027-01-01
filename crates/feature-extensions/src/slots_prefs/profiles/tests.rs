use super::*;
use irori_settings_schema::settings::PackSlotsPrefs;
#[test]
fn saved_looks_are_independent_and_changes_are_staged() {
    let ui = irori_settings_schema::settings::UiPrefs::default();
    let current = ThemeProfile::capture("Current".into(), &ui);
    let mut list = Presets {
        alternate: None,
        current: current.clone(),
        entries: vec![],
        selected: None,
        saved: vec![],
    };
    list.change("new", " Mesa ");
    assert_eq!(list.selected().name, "Mesa");
    assert!(!list.switches_look());
    list.change("new", "mesa");
    assert_eq!(list.entries.len(), 1);
    list.current.slots.icon_pack = Some(PackSlotsPrefs::BUILTIN.into());
    list.change("new", " TV ");
    assert_eq!(list.selected().slots, ui.pack_slots);
    assert!(list.switches_look());
    list.change("update", "");
    assert_ne!(list.selected().slots, ui.pack_slots);
    list.change("rename", "Sofá");
    assert_eq!(list.selected().name, "Sofá");
    list.change("delete", "");
    assert_eq!(list.entries.len(), 1);
    assert!(list.saved.is_empty());
    assert_eq!(list.entries[0].slots, ui.pack_slots);
    for i in 0..20 {
        list.change("new", &format!("Deck {i}"));
    }
    assert_eq!(list.entries.len(), MAX_THEME_PROFILES);
}
use crate::catalog::{CatalogBrowserView, tests::ensure_catalog_test_paths};
use gpui_kit::{
    Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    component::Root, px, size,
};

fn click(v: &mut VisualTestContext, selector: &'static str) {
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let pos = v
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
        .center();
    v.simulate_click(pos, Modifiers::default());
    v.run_until_parked();
}

fn setup(cx: &mut TestAppContext) -> (irori_services::Backend, VisualTestContext) {
    setup_size(cx, 1280., 800.)
}

fn setup_size(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (irori_services::Backend, VisualTestContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();

    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| CatalogBrowserView::default());
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    (b, VisualTestContext::from_window(handle, cx))
}

fn close(v: &mut VisualTestContext, action: &'static str) {
    click(v, action);
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|w, cx| w.has_active_dialog(cx)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{action} did not close the dialog");
}

#[gpui_kit::test]
fn profile_cancel_and_apply_have_distinct_effects(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "profile_cancel_and_apply_have_distinct_effects",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let slots = b.settings.app().ui.pack_slots.clone();

    let before = b.settings.app().ui.clone();
    for action in ["mix-cancel", "mix-apply"] {
        let view = v.update(|w, cx| {
            let view = open_profiles(PackChoices::new(), Offers::default(), w, cx);
            view.read(cx)
                .name
                .clone()
                .update(cx, |v, cx| v.set_value("Mesa 17", w, cx));
            view
        });
        click(&mut v, "mix-new");
        click(&mut v, "mix-autosave");
        assert_eq!(
            v.update(|_, cx| view.read(cx).list.selected().name.clone()),
            "Mesa 17"
        );
        assert_eq!(b.settings.app().ui, before);
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, before);
        }
    }
    let after = b.settings.app();
    assert_eq!(after.ui.pack_slots, slots);
    assert!(after.ui.profile_policy.autosave);
    assert_eq!(after.ui.profile_policy.active.as_deref(), Some("Mesa 17"));
    assert_eq!(
        after.ui.theme_profiles.len(),
        before.theme_profiles.len() + 1
    );
    assert_eq!(after.ui.theme_profiles.last().unwrap().name, "Mesa 17");
    b.settings.update_app(|a| a.ui = before);
}
use irori_packs::{
    InstalledPack,
    scenes::{Options, Preset},
    surfaces::Template,
};
use irori_settings_schema::settings::{Density, UiPrefs};

const GAME: &str = "desktop.game";
const PACK: &str = "community.orion-profiles";

fn pack(dir: &std::path::Path) -> InstalledPack {
    let mut scene = Preset::Compact.scene(Template::Game);
    scene.options = Options {
        cover_right: Some(false),
        density: Some(Density::Comfortable),
        intensity: Some(75),
        ..Default::default()
    };
    let bytes = serde_json::to_vec(&serde_json::json!({
        "manifest_version":2,"name":"Orion","id":PACK,"version":"1.0.0","targets":["desktop"],
        "desktop":{"card":{"radius":18}},
        "scenes":{"desktop.game":scene}
    }))
    .unwrap();
    let source = dir.join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("manifest.json"), &bytes).unwrap();
    let archive = dir.join("demo.irori-pack.zip");
    irori_packs::build_pack_archive(&source, &archive).unwrap();
    irori_packs::install_pack_archive(&archive, &dir.join("packs")).unwrap()
}

fn presets(ui: &mut UiPrefs) {
    ui.pack_slots.desktop_pack = Some(PACK.to_owned());
    ui.scenes = Default::default();
    ui.reduce_motion = true;
    ui.theme_profiles = ["Mesa", "Portátil", "Sofá"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let mut p = ThemeProfile::capture(name.to_string(), ui);
            p.scenes.update(GAME, |c| {
                c.layout = true;
                c.motion = i != 1;
                c.density = Some([Density::Comfortable, Density::Compact, Density::Spacious][i]);
                c.intensity = Some([35, 0, 100][i]);
            });
            p
        })
        .collect();
}

fn open_fixture(offers: &Offers, w: &mut Window, cx: &mut App) -> Entity<Dialog> {
    let packs = BTreeMap::from([(
        PACK.to_owned(),
        (
            "Orion".to_string(),
            PackAssetFlags {
                has_desktop_theme: true,
                ..Default::default()
            },
        ),
    )]);
    open_profiles(packs, offers.clone(), w, cx)
}

#[gpui_kit::test]
fn a_saved_cover_side_survives_a_pack_without_a_horizontal_split(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "a_saved_cover_side_survives_a_pack_without_a_horizontal_split",
    ) {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let mut installed = pack(root.path());
    let scene = &mut installed.manifest.extra.get_mut("scenes").unwrap()[GAME];
    let mut flat = Preset::Compact.scene(Template::Game);
    let column = &mut flat.composition.as_mut().unwrap().root;
    column.kind = irori_packs::scenes::Kind::Column;
    column.style.stack_below_rem = None;
    scene["composition"] = serde_json::to_value(&flat.composition).unwrap();
    let offers = Offers::read(&[installed]);
    let (b, mut v) = setup(cx);
    let original = b.settings.app().ui.clone();
    b.settings.update_app(|a| {
        presets(&mut a.ui);
        a.ui.theme_profiles[0]
            .scenes
            .update(GAME, |choice| choice.cover_right = Some(true));
    });
    let view = v.update(|w, cx| open_fixture(&offers, w, cx));
    click(&mut v, "mix-choice-1");
    click(&mut v, "mix-scene-desktop.game");
    assert!(
        v.debug_bounds("scene-desktop.game-addons.studio.density-0")
            .is_some()
    );
    assert!(
        v.debug_bounds("scene-desktop.game-addons.scene.block.library.edit.slot.cover-2")
            .is_none()
    );
    assert_eq!(
        v.update(|_, cx| view
            .read(cx)
            .list
            .selected()
            .scenes
            .get(GAME)
            .unwrap()
            .cover_right),
        Some(true)
    );
    close(&mut v, "mix-cancel");
    b.settings.update_app(|a| a.ui = original);
}

#[gpui_kit::test]
fn invalid_motion_never_exposes_inert_controls(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "invalid_motion_never_exposes_inert_controls",
    ) {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let mut installed = pack(root.path());
    installed.manifest.extra.get_mut("scenes").unwrap()[GAME]["motion"] =
        serde_json::json!({"version":90,"rules":[]});
    let offers = Offers::read(&[installed]);
    let (b, mut v) = setup(cx);
    let original = b.settings.app().ui.clone();
    b.settings.update_app(|a| presets(&mut a.ui));
    let _view = v.update(|w, cx| open_fixture(&offers, w, cx));
    click(&mut v, "mix-choice-2");
    click(&mut v, "mix-scene-desktop.game");
    assert!(
        v.debug_bounds("theme-desktop.game-addons.studio.flow")
            .is_some()
    );
    assert!(
        v.debug_bounds("theme-desktop.game-addons.scene.motion")
            .is_none()
    );
    assert!(
        !offers
            .support(&PackSlotsPrefs::default(), GAME)
            .show_control(None)
    );
    close(&mut v, "mix-cancel");
    b.settings.update_app(|a| a.ui = original);
}

#[gpui_kit::test]
fn three_profiles_preview_apply_restore_and_reopen_without_changing_the_pack(
    cx: &mut TestAppContext,
) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "three_profiles_preview_apply_restore_and_reopen_without_changing_the_pack",
    ) {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let installed = pack(root.path());
    let path = installed.dir.join("manifest.json");
    let manifest = std::fs::read(&path).unwrap();
    let offers = Offers::read(&[installed]);
    let (b, mut v) = setup(cx);
    let original = b.settings.app().ui.clone();
    b.settings.update_app(|a| presets(&mut a.ui));
    let initial = b.settings.app().ui.clone();
    let disk = || {
        serde_json::from_slice::<irori_settings_schema::AppSettings>(
            &std::fs::read(irori_core::Paths::get().settings_file()).unwrap(),
        )
        .unwrap()
        .ui
    };
    let review = |v: &mut VisualTestContext, idx| {
        let view = v.update(|w, cx| open_fixture(&offers, w, cx));
        click(v, ["mix-choice-1", "mix-choice-2", "mix-choice-3"][idx]);
        click(v, "mix-scene-desktop.game");
        view
    };
    const RIGHT: &str = "scene-desktop.game-addons.scene.block.library.edit.slot.cover-2";
    const DEFAULT: &str = "scene-desktop.game-addons.scene.block.library.edit.slot.cover-0";
    let view = review(&mut v, 0);
    click(&mut v, RIGHT);
    assert_eq!(
        v.update(|_, cx| view
            .read(cx)
            .list
            .selected()
            .scenes
            .get(GAME)
            .unwrap()
            .cover_right),
        Some(true)
    );
    click(&mut v, "mix-choice-2");
    assert_eq!(
        v.update(|_, cx| view.read(cx).list.selected().clone()),
        initial.theme_profiles[1]
    );
    close(&mut v, "mix-cancel");
    assert_eq!(initial, b.settings.app().ui);
    assert_eq!(initial, disk());

    for i in [0, 1, 2, 0] {
        review(&mut v, i);
        if i == 1 {
            click(&mut v, RIGHT);
            assert!(
                v.debug_bounds("scene-desktop.game-addons.scene.block.library.look.bg_strength-0")
                    .is_none()
            );
        }
        close(&mut v, "mix-apply");
        let saved = disk();
        assert_eq!(b.settings.app().ui, saved);
        assert!(saved.reduce_motion);
        assert_eq!(saved.scenes, saved.theme_profiles[i].scenes);
        assert_eq!(
            saved.scenes.get(GAME).unwrap().cover_right,
            (i == 1).then_some(true)
        );
        assert_eq!(saved.theme_profiles[0], initial.theme_profiles[0]);
        assert_eq!(saved.theme_profiles[2], initial.theme_profiles[2]);
    }
    review(&mut v, 1);
    click(&mut v, DEFAULT);
    close(&mut v, "mix-apply");
    assert_eq!(disk().theme_profiles, initial.theme_profiles);
    assert_eq!(disk().scenes, initial.theme_profiles[1].scenes);
    // An edit from a different window wins. A stale dialog must stay
    // open with its staged edits and must never overwrite that choice.
    let view = review(&mut v, 0);
    click(&mut v, RIGHT);
    b.settings
        .update_app(|a| a.ui.scenes.update(GAME, |p| p.intensity = Some(62)));
    let concurrent = b.settings.app().ui.clone();
    click(&mut v, "mix-apply");
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|_, cx| view.read(cx).busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(v.update(|w, cx| w.has_active_dialog(cx) && !view.read(cx).busy));
    assert_eq!(disk(), concurrent);
    assert_eq!(b.settings.app().ui, concurrent);
    close(&mut v, "mix-cancel");
    assert_eq!(std::fs::read(path).unwrap(), manifest);
    b.settings.update_app(|a| a.ui = original);
}

#[gpui_kit::test]
fn portable_profile_rule_follows_rename_and_is_atomic_with_delete(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "portable_profile_rule_follows_rename_and_is_atomic_with_delete",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let before = b.settings.app().ui.clone();
    for action in ["mix-cancel", "mix-apply"] {
        let view = v.update(|w, cx| open_profiles(PackChoices::new(), Offers::default(), w, cx));
        click(&mut v, "mix-mode-portable");
        click(&mut v, "mix-mode-portable");
        v.update(|w, cx| {
            view.read(cx)
                .name
                .clone()
                .update(cx, |n, cx| n.set_value("My handheld", w, cx))
        });
        click(&mut v, "mix-rename");
        v.update(|_, cx| {
            let d = view.read(cx);
            assert_eq!(d.list.selected().density, Density::Compact);
            assert_eq!(d.routes.get("portable").unwrap(), "My handheld");
        });
        assert_eq!(b.settings.app().ui, before);
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, before);
        }
    }
    assert_eq!(
        b.settings.app().ui.profile_policy.routes["portable"],
        "My handheld"
    );
    v.update(|w, cx| open_profiles(PackChoices::new(), Offers::default(), w, cx));
    click(&mut v, "mix-delete");
    close(&mut v, "mix-apply");
    let after = b.settings.app();
    assert!(after.ui.profile_policy.routes.is_empty());
    assert!(after.ui.profile_policy.active.is_none());
    assert_eq!(after.ui.density, Density::Compact);
    b.settings.update_app(|a| a.ui = before);
}

fn settle_preview(v: &mut VisualTestContext, view: &Entity<Dialog>) {
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|_, cx| view.read(cx).busy) {
            assert!(v.update(|_, cx| view.read(cx).review.is_some()));
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("review did not finish")
}

#[gpui_kit::test]
fn scroll_reaches_review_and_opening_an_offline_copy_only_stages_changes(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "scroll_reaches_review_and_opening_an_offline_copy_only_stages_changes",
    ) {
        return;
    }
    let (b, mut v) = setup_size(cx, 960., 600.);
    let previous = b.settings.app().ui.clone();
    let original = ThemeProfile::capture("Desk".into(), &previous);
    b.settings
        .update_app(|a| a.ui.theme_profiles.push(original.clone()));
    let before = b.settings.app().ui.clone();
    let mut other = original.clone();
    other.accent = "#a1b2c3".into();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("portable.irori-profile.json");
    irori_packs::share::profile::Review::export(&b.packs, &other, &[])
        .unwrap()
        .save_new(&path)
        .unwrap();
    for action in ["mix-cancel", "mix-apply"] {
        let view = v.update(|w, cx| open_profiles(PackChoices::new(), Offers::default(), w, cx));
        click(&mut v, "mix-choice-1");
        v.update(|w, cx| drop(w.draw(cx)));
        let footer = v.debug_bounds("mix-apply").unwrap();
        for _ in 0..3 {
            v.simulate_event(gpui_kit::ScrollWheelEvent {
                position: gpui_kit::point(px(480.), px(300.)),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-480.))),
                ..Default::default()
            });
            v.update(|w, cx| drop(w.draw(cx)));
            v.run_until_parked();
        }
        assert_eq!(v.debug_bounds("mix-apply"), Some(footer));
        assert!(v.debug_bounds("mix-export").unwrap().bottom() <= footer.top());
        click(&mut v, "mix-export");
        settle_preview(&mut v, &view);
        assert_eq!(b.settings.app().ui, before);
        click(&mut v, "mix-back");
        v.update(|w, cx| view.update(cx, |ed, cx| ed.inspect(Some(path.clone()), w, cx)));
        settle_preview(&mut v, &view);
        click(&mut v, "mix-accept");
        v.update(|_, cx| {
            let d = view.read(cx);
            assert_eq!(d.list.entries.len(), before.theme_profiles.len() + 1);
            assert_eq!(d.list.selected().accent, "#a1b2c3");
            assert_ne!(d.list.selected().name, "Desk");
        });
        assert_eq!(b.settings.app().ui, before);
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, before);
        }
    }
    let after = b.settings.app();
    assert_eq!(after.ui.accent_color, "#a1b2c3");
    assert_eq!(after.ui.theme_profiles[0], original);
    assert_eq!(after.ui.theme_profiles.len(), 2);
    assert!(!after.ui.profile_policy.autosave);
    for action in ["mix-cancel", "mix-apply"] {
        v.update(|w, cx| open_profiles(PackChoices::new(), Offers::default(), w, cx));
        click(&mut v, "mix-undo");
        assert_eq!(b.settings.app().ui, after.ui);
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, after.ui);
        }
    }
    assert_eq!(b.settings.app().ui.accent_color, before.accent_color);
    assert_eq!(b.settings.app().ui.theme_profiles, after.ui.theme_profiles);
    assert_eq!(
        b.settings.app().ui.previous_look.as_ref().unwrap().accent,
        "#a1b2c3"
    );
    b.settings.update_app(|a| a.ui = previous);
}

#[gpui_kit::test]
fn compare_profiles_uses_the_same_scene_and_back_restores_the_selection(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "compare_profiles_uses_the_same_scene_and_back_restores_the_selection",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    let entry = pack(root.path());
    let offers = Offers::read(&[entry]);
    let original = b.settings.app().ui.clone();
    assert!(b.packs.packs_root().starts_with(std::env::temp_dir()));
    let pack = b
        .packs
        .install_zip(&root.path().join("demo.irori-pack.zip"))
        .unwrap();
    b.settings.update_app(|a| {
        presets(&mut a.ui);
        a.ui.scenes.update(GAME, |c| {
            c.layout = true;
            c.cover_right = Some(false);
        });
        a.ui.theme_profiles[1]
            .scenes
            .update(GAME, |c| c.cover_right = Some(true));
    });
    struct MockCompareSheet;
    impl Render for MockCompareSheet {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::InteractiveElement as _;
            div().debug_selector(|| "mock-compare-sheet".into())
        }
    }
    v.update(|_, cx| {
        cx.set_global(irori_ui::hooks::studio::StudioHooks {
            open_studio: Some(|_, _| {}),
            compare_prepare: Some(std::sync::Arc::new(|_, _, _| {
                Box::new(|| Ok(Box::new(()) as Box<dyn std::any::Any + Send>))
            })),
            compare_mount: Some(std::sync::Arc::new(|_, _, cx| {
                cx.new(|_| MockCompareSheet).into()
            })),
            ..Default::default()
        });
    });
    let before = b.settings.app().ui.clone();
    let view = v.update(|w, cx| open_fixture(&offers, w, cx));
    click(&mut v, "mix-choice-2");
    click(&mut v, "mix-compare");
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|_, cx| view.read(cx).busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    v.update(|w, cx| {
        assert!(view.read(cx).comparing.is_some());
        w.refresh();
        drop(w.draw(cx));
    });
    v.run_until_parked();
    assert!(v.debug_bounds("mock-compare-sheet").is_some());
    assert_eq!(b.settings.app().ui, before);
    click(&mut v, "mix-return");
    assert_eq!(v.update(|_, cx| view.read(cx).list.selected), Some(1));
    close(&mut v, "mix-cancel");
    assert_eq!(b.settings.app().ui, before);
    b.settings.update_app(|a| a.ui = original);
    b.packs.uninstall(&pack.manifest.id).unwrap();
}

#[gpui_kit::test]
fn try_a_scene_only_pack_and_cancel_or_apply_without_an_existing_profile(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "try_a_scene_only_pack_and_cancel_or_apply_without_an_existing_profile",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    let mut entry = pack(root.path());
    entry.manifest.desktop = None;
    entry.manifest.seed = None;
    let flags = PackAssetFlags::from_manifest_and_assets(
        &entry.manifest,
        &irori_packs::DiscoveredAssets::default(),
    );
    assert!(flags.has_desktop_theme);
    assert!(!flags.has_bigpicture_theme);
    let offers = Offers::read(&[entry]);
    let before = b.settings.app().ui.clone();
    for action in ["mix-cancel", "mix-apply"] {
        let view = v.update(|w, cx| {
            let d = open_profiles(
                BTreeMap::from([(PACK.to_string(), ("Orion".into(), flags.clone()))]),
                offers.clone(),
                w,
                cx,
            );
            d.update(cx, |d, cx| {
                d.mix();
                cx.notify();
            });
            d
        });
        click(&mut v, "mix-part-all");
        assert_eq!(b.settings.app().ui, before);
        v.update(|_, cx| {
            let d = view.read(cx);
            assert_eq!(d.list.selected().slots.effective_desktop_pack(), Some(PACK));
            assert!(d.list.selected().scenes.get(GAME).is_none());
            assert!(d.list.entries.is_empty());
        });
        click(&mut v, "mix-scene-desktop.game");
        assert_eq!(v.update(|_, cx| view.read(cx).expanded), Some(GAME));
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, before);
        }
    }
    let stored = b.settings.app();
    assert!(stored.ui.theme_profiles.is_empty());
    assert_eq!(stored.ui.pack_slots.effective_desktop_pack(), Some(PACK));
    assert_eq!(
        stored.ui.previous_look.as_ref().unwrap().slots,
        before.pack_slots
    );
    b.settings.update_app(|a| a.ui = before);
}

#[gpui_kit::test]
fn mixer_selects_and_releases_desktop_parts_without_switching_the_palette(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "mixer_selects_and_releases_desktop_parts_without_switching_the_palette",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let before = b.settings.app().ui.clone();
    let mut packs = PackChoices::new();
    let installed = ["font", "wallpaper"].map(|name| {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../packs/examples/resources")
            .join(name);
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(format!("{name}.irori-pack.zip"));
        irori_packs::build_pack_archive(&source, &file).unwrap();
        let p = b.packs.install_zip(&file).unwrap();
        let flags = PackAssetFlags::from_manifest_and_assets(&p.manifest, &Default::default());
        packs.insert(p.manifest.id.clone(), (p.manifest.name.clone(), flags));
        p.manifest.id
    });
    for action in ["mix-cancel", "mix-apply"] {
        let view = v.update(|w, cx| {
            let d = open_profiles(packs.clone(), Offers::default(), w, cx);
            d.update(cx, |d, cx| {
                d.mix();
                cx.notify()
            });
            d
        });
        click(&mut v, "mix-source-community.caderno");
        click(&mut v, "mix-part-font");
        click(&mut v, "mix-source-community.lago");
        click(&mut v, "mix-part-artwork");
        v.update(|_, cx| {
            let selected = view.read(cx).list.selected();
            assert_eq!(
                PackSlotKind::Font.explicit(&selected.slots),
                Some("community.caderno")
            );
            assert_eq!(
                PackSlotKind::Artwork.explicit(&selected.slots),
                Some("community.lago")
            );
            assert_eq!(
                selected.slots.effective_desktop_pack(),
                before.pack_slots.effective_desktop_pack()
            );
        });
        click(&mut v, "mix-follow-artwork");
        v.update(|_, cx| {
            assert!(
                PackSlotKind::Artwork
                    .explicit(&view.read(cx).list.selected().slots)
                    .is_none()
            )
        });
        click(&mut v, "mix-part-artwork");
        assert_eq!(b.settings.app().ui, before);
        close(&mut v, action);
        if action == "mix-cancel" {
            assert_eq!(b.settings.app().ui, before);
        }
    }
    let stored = b.settings.app();
    assert_eq!(
        PackSlotKind::Font.explicit(&stored.ui.pack_slots),
        Some("community.caderno")
    );
    assert_eq!(
        PackSlotKind::Artwork.explicit(&stored.ui.pack_slots),
        Some("community.lago")
    );
    assert_eq!(
        stored.ui.previous_look.as_ref().unwrap().slots,
        before.pack_slots
    );
    b.settings.update_app(|s| s.ui = before);
    for id in installed {
        b.packs.uninstall(&id).unwrap();
    }
}
