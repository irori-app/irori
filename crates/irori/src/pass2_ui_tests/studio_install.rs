use super::*;

fn click(v: &mut VisualTestContext, selector: &'static str) {
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        drop(w.draw(cx));
    });
    let pos = v
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
        .center();
    v.simulate_click(pos, Modifiers::default());
    v.run_until_parked();
}

#[gpui_kit::test]
fn studio_preview_requires_install_and_profile_confirmation(cx: &mut TestAppContext) {
    // Isolate the installed pack and saved settings from other shell fixtures.
    if std::env::var_os("IRORI_STUDIO_INSTALL_CHILD").is_none() {
        let case = format!(
            "{}::studio_preview_requires_install_and_profile_confirmation",
            module_path!().split_once("::").unwrap().1
        );
        let tmp = tempfile::tempdir().unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .env("IRORI_STUDIO_INSTALL_CHILD", "1")
            .env("TMPDIR", tmp.path())
            .args(["--exact", &case, "--nocapture"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success() && log.contains("1 passed"),
            "{log}\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
        return;
    }
    let (b, _store) = start(cx);
    cx.update(|cx| {
        irori_ui::hooks::install(crate::stores::hooks(&b), cx);
        irori_extensions_ui::init(cx);
        irori_studio::init(cx);
        init_shell_features(cx);
    });
    let shell = open_shell(1280., 800., cx);
    let mut v = VisualTestContext::from_window(shell, cx);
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
    v.update(|w, cx| {
        irori_ui::hooks::studio::hooks(cx)
            .unwrap()
            .open_studio
            .unwrap()(w, cx)
    });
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

    // Compare two variants of the installed scene through the real Studio hooks.
    use irori_settings_schema::settings::ThemeProfile;
    let mut left = ThemeProfile::capture("Left".into(), &app.ui);
    left.scenes
        .update("desktop.game", |c| c.cover_right = Some(false));
    let mut right = left.clone();
    right
        .scenes
        .update("desktop.game", |c| c.cover_right = Some(true));
    let prepare = v.update(|_, cx| {
        irori_ui::hooks::studio::hooks(cx)
            .unwrap()
            .compare_prepare
            .as_ref()
            .unwrap()(left, right, cx)
    });
    let prepared = prepare().unwrap();
    v.update(|w, cx| {
        use irori_ui::components::{ModalShellSpec, open_modal_shell};
        let mount = irori_ui::hooks::studio::hooks(cx)
            .unwrap()
            .compare_mount
            .clone()
            .unwrap();
        let view = mount(prepared, w, cx);
        open_modal_shell(
            ModalShellSpec {
                width_rems: 64.,
                ..Default::default()
            },
            std::rc::Rc::new(move |_, _| view.clone().into_any_element()),
            None,
            w,
            cx,
        );
    });
    wait(&mut v, "before-cover");
    let left = v.debug_bounds("before-cover").unwrap();
    let right = v.debug_bounds("after-cover").unwrap();
    assert!(right.left() > left.right());
    click(&mut v, "pair-width");
    wait(&mut v, "after-cover");
    click(&mut v, "compare-next");
    assert!(v.debug_bounds("studio-history").is_none());
    assert_eq!(app.ui, b.settings.app().ui);
}
