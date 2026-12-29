use super::*;
use gpui_kit::{VisualTestContext, component::WindowExt as _, px, size};

#[gpui_kit::test]
fn artwork_review_keeps_approval_separate_from_inspection(cx: &mut gpui_kit::TestAppContext) {
    let (h, _) = crate::ui_tests::open(cx, |_, cx| ArtworkBacklogPanel::new(cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.update(|_, cx| {
        cx.set_reduce_motion(true);
        models(cx).artwork_fill.clone().update(cx, |model, cx| {
            model.state = ArtworkFillState::Review {
                revision: 9,
                games: 8,
                covers: 6,
                backgrounds: 3,
            };
            cx.notify();
        });
    });
    vcx.run_until_parked();
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let b = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} missing"));
        assert!(
            b.left() >= px(0.)
                && b.right() <= px(960.)
                && b.top() >= px(0.)
                && b.bottom() <= px(600.)
        );
        vcx.simulate_click(b.center(), Default::default());
        vcx.run_until_parked();
    };
    for action in ["art-apply-cancel", "art-apply-confirm"] {
        assert!(vcx.debug_bounds("art-apply-confirm").is_none());
        click(&mut vcx, "art-review");
        assert!(vcx.update(|w, cx| w.has_active_dialog(cx)));
        click(&mut vcx, action);
        assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
    }
    // The UI fixture has no matching service revision and may never write.
    assert_eq!(
        vcx.read(|cx| backend(cx).artwork_fill_state()),
        ArtworkFillState::Idle
    );
}

#[gpui_kit::test]
fn both_score_actions_fit_in_a_narrow_view(cx: &mut gpui_kit::TestAppContext) {
    let (h, _) = crate::ui_tests::open(cx, |_, cx| ScoreRefresh::new(cx));
    let mut vcx = VisualTestContext::from_window(h, cx);
    vcx.simulate_resize(size(px(320.), px(280.)));
    vcx.run_until_parked();
    for id in ["refresh-library-scores", "revalidate-library-scores"] {
        let b = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} missing"));
        assert!(b.left() >= px(0.) && b.right() <= px(320.) && b.bottom() <= px(280.));
    }
}
