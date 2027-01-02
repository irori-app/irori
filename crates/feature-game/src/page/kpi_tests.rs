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
