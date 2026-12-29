use super::*;

#[test]
fn says_how_long_ago_saves_changed() {
    // Compare with the catalog, not English, so copy edits don't break it.
    crate::i18n::register(crate::i18n::CATALOGS);
    let n = |key: &str, count: &str| t_args(key, &[("count", count)]);
    assert_eq!(changed_ago(None, 100), t("ui.saves.no_saves"));
    assert_eq!(changed_ago(Some(100), 130), t("ui.saves.changed_just_now"));
    assert_eq!(
        changed_ago(Some(0), 60),
        n("ui.saves.changed_minutes_one", "1")
    );
    assert_eq!(
        changed_ago(Some(0), 2 * 3600),
        n("ui.saves.changed_hours_other", "2")
    );
    assert_eq!(
        changed_ago(Some(0), 3 * 86_400),
        n("ui.saves.changed_days_other", "3")
    );
    assert_eq!(changed_ago(Some(500), 100), t("ui.saves.changed_just_now"));
}

#[gpui_kit::test]
fn resolve_launch_error_dispatches_to_registered_hook(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let handled = Arc::new(AtomicBool::new(false));
    let handled_hook = handled.clone();
    cx.update(|cx| {
        crate::hooks::install(
            crate::hooks::Hooks {
                resolve_launch_error: Some(Arc::new(move |id, _, _, _, _| {
                    if id.runner == irori_core::Runner::Recomp {
                        handled_hook.store(true, Ordering::SeqCst);
                        true
                    } else {
                        false
                    }
                })),
                ..Default::default()
            },
            cx,
        );
    });

    let window = cx.add_empty_window();
    let id = GameId::new(irori_core::Runner::Recomp, "shipwright");
    let err = anyhow::anyhow!("missing rom");
    let resolved = window
        .update(|window, cx| resolve_launch_error(&id, LaunchParams::default(), &err, window, cx));
    assert!(resolved);
    assert!(handled.load(Ordering::SeqCst));
}
