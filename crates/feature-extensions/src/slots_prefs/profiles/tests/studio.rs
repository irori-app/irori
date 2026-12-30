use super::*;

#[gpui_kit::test]
fn studio_preview_requires_install_and_profile_confirmation(cx: &mut TestAppContext) {
    if crate::slots_prefs::tests::isolated(
        module_path!(),
        "studio_preview_requires_install_and_profile_confirmation",
    ) {
        return;
    }
    let (b, mut v) = setup(cx);
    let before = b.settings.app().ui.clone();
    let count = b.packs.inventory().entries().len();
    let wait = |v: &mut VisualTestContext, tag: &'static str| {
        for _ in 0..400 {
            v.run_until_parked();
            v.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
            if v.debug_bounds(tag).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        panic!("missing {tag}");
    };
    v.update(crate::open_theme_studio);
    wait(&mut v, "studio-welcome-looks");
    click(&mut v, "studio-welcome-looks");
    wait(&mut v, "look-tile-0-1");
    click(&mut v, "look-tile-0-1");
    click(&mut v, "look-tile-1-1");
    click(&mut v, "studio-try");
    wait(&mut v, "look-install");
    assert_eq!(count, b.packs.inventory().entries().len());
    assert_eq!(before, b.settings.app().ui);
    click(&mut v, "look-layout");
    click(&mut v, "look-install");
    wait(&mut v, "mix-apply");
    assert_eq!(count + 1, b.packs.inventory().entries().len());
    assert_eq!(before, b.settings.app().ui);
    click(&mut v, "mix-apply");
    for _ in 0..400 {
        v.run_until_parked();
        if b.settings.app().ui.pack_slots != before.pack_slots {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    let app = b.settings.app();
    assert_ne!(before.pack_slots, app.ui.pack_slots);
    assert!(
        app.ui
            .scenes
            .get("desktop.game")
            .is_some_and(|c| c.layout && !c.motion)
    );
    assert_eq!(
        app.ui.scenes.get("screen.home"),
        before.scenes.get("screen.home")
    );
}
