use gpui_kit::AppContext as _;

use super::*;

#[test]
fn partial_estimate_is_not_completion() {
    crate::i18n::register();
    let mut h = sample_hltb();
    h.main = Some(15.);
    h.main_extra = Some(25.);
    h.completionist = None;
    assert_eq!(hltb_status_text(&h, 26.).unwrap().as_ref(), "26 h");
}

fn sample_hltb() -> HowLongToBeat {
    HowLongToBeat {
        main: Some(5.0),
        main_extra: Some(9.0),
        completionist: Some(14.0),
        url: None,
    }
}

#[test]
fn hltb_phase_tracks_unplayed_milestones_and_exceeded() {
    crate::i18n::register();
    let h = sample_hltb();
    assert_eq!(hltb_phase(&h, 0.0), Some(HltbPhase::Unplayed));
    assert_eq!(
        hltb_phase(&h, 1.5),
        Some(HltbPhase::InProgress {
            milestone: 0,
            target_hours: 5.0,
            percent: 30,
        })
    );
    assert_eq!(
        hltb_phase(&h, 5.0),
        Some(HltbPhase::InProgress {
            milestone: 1,
            target_hours: 9.0,
            percent: 56,
        })
    );
    assert_eq!(
        hltb_phase(&h, 11.2),
        Some(HltbPhase::InProgress {
            milestone: 2,
            target_hours: 14.0,
            percent: 80,
        })
    );
    assert_eq!(
        hltb_phase(&h, 16.0),
        Some(HltbPhase::Exceeded { total_hours: 14.0 })
    );
    assert_eq!(hltb_status_text(&h, 0.0), None);
    assert_eq!(
        hltb_status_text(&h, 1.5).as_deref(),
        Some("1.5 h / 5 h · 30%")
    );
}

#[test]
fn compact_milestone_hours_formats_minutes_decimals_and_rounded_tens() {
    crate::i18n::register();
    assert_eq!(compact_milestone_hours(0.0), "–");
    assert_eq!(compact_milestone_hours(-1.5), "–");
    assert_eq!(compact_milestone_hours(f32::NAN), "–");
    assert_eq!(compact_milestone_hours(0.25), "15 min");
    assert_eq!(compact_milestone_hours(0.5), "30 min");
    assert_eq!(compact_milestone_hours(0.995), "1 h");
    assert_eq!(compact_milestone_hours(1.0), "1 h");
    assert_eq!(compact_milestone_hours(5.0), "5 h");
    assert_eq!(compact_milestone_hours(5.04), "5 h");
    assert_eq!(compact_milestone_hours(5.5), "5.5 h");
    assert_eq!(compact_milestone_hours(9.5), "9.5 h");
    assert_eq!(compact_milestone_hours(9.96), "10 h");
    assert_eq!(compact_milestone_hours(10.0), "10 h");
    assert_eq!(compact_milestone_hours(43.4), "43 h");
    assert_eq!(compact_milestone_hours(53.3), "53 h");
    assert_eq!(compact_milestone_hours(80.7), "81 h");
    assert_eq!(compact_milestone_hours(1_234.4), "1,234 h");
}

struct NarrowHltbHarness {
    card_inner_rem: f32,
    hltb: HowLongToBeat,
}

impl gpui_kit::Render for NarrowHltbHarness {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (bg, muted, fg) = (theme.background, theme.muted_foreground, theme.foreground);
        let body = hltb_kpi_body(&self.hltb, 0.0, false, bg, muted, fg, cx)
            .unwrap_or_else(|| div().into_any_element());
        let headline = super::super::focus_body::unplayed_hltb_value_for_test(
            crate::page::compat::hours(self.hltb.main),
            "História principal",
            fg,
            muted,
            cx,
        );
        v_flex()
            .id("narrow-hltb-card")
            .debug_selector(|| "narrow-hltb-card".into())
            .w(rems(self.card_inner_rem))
            .gap_2()
            .child(headline)
            .child(body)
    }
}

#[gpui_kit::test]
fn narrow_bento_hltb_pills_do_not_overlap_and_unplayed_hours_do_not_shrink(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::i18n::register();
    cx.update(gpui_kit::init);
    let hltb = HowLongToBeat {
        main: Some(43.4),
        main_extra: Some(53.3),
        completionist: Some(80.7),
        url: None,
    };

    // Measure the natural untruncated width of `"43 h 24 min"` in a wide card.
    let (wide_win, _) = cx
        .update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| NarrowHltbHarness {
                    card_inner_rem: 30.0,
                    hltb: hltb.clone(),
                })
            })
        })
        .expect("wide window");
    let mut wide_vcx = gpui_kit::VisualTestContext::from_window(wide_win, cx);
    wide_vcx.run_until_parked();
    let natural_hours_w = wide_vcx
        .debug_bounds("bento-hltb-unplayed-hours")
        .expect("wide unplayed hours")
        .size
        .width;

    // Now render inside a narrow 3-column Bento card (`16 rem` card - `1.5 rem` padding).
    let (narrow_win, _) = cx
        .update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| NarrowHltbHarness {
                    card_inner_rem: 14.5,
                    hltb,
                })
            })
        })
        .expect("narrow window");
    let mut vcx = gpui_kit::VisualTestContext::from_window(narrow_win, cx);
    vcx.run_until_parked();

    let card = vcx.debug_bounds("narrow-hltb-card").expect("card");
    let row = vcx
        .debug_bounds("bento-hltb-unplayed")
        .expect("unplayed row");
    let hours = vcx
        .debug_bounds("bento-hltb-unplayed-hours")
        .expect("unplayed hours");
    let label = vcx
        .debug_bounds("bento-hltb-unplayed-label")
        .expect("unplayed label");
    assert_eq!(
        hours.size.width, natural_hours_w,
        "unplayed completion duration must not shrink or truncate next to a long localized label"
    );
    assert!(
        hours.right() <= label.left(),
        "hours ({hours:?}) must sit cleanly to the left of label ({label:?})"
    );
    assert!(
        label.right() <= row.right() + px(0.5),
        "truncated label ({label:?}) must stay inside row ({row:?})"
    );

    let ms0 = vcx.debug_bounds("hltb-ms-0").expect("hltb-ms-0");
    let ms1 = vcx.debug_bounds("hltb-ms-1").expect("hltb-ms-1");
    let ms2 = vcx.debug_bounds("hltb-ms-2").expect("hltb-ms-2");
    assert_eq!(
        ms0.origin.y, ms1.origin.y,
        "pill 0 and pill 1 share one row"
    );
    assert_eq!(
        ms1.origin.y, ms2.origin.y,
        "pill 1 and pill 2 share one row"
    );
    assert!(
        ms0.right() <= ms1.left(),
        "pill 0 ({ms0:?}) must not overlap pill 1 ({ms1:?})"
    );
    assert!(
        ms1.right() <= ms2.left(),
        "pill 1 ({ms1:?}) must not overlap pill 2 ({ms2:?})"
    );
    assert!(
        ms2.right() <= card.right() + px(0.5),
        "pill 2 ({ms2:?}) must fit inside narrow Bento card ({card:?})"
    );
}
