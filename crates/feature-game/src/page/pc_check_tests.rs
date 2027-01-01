use irori_extras::pc_check::{Fit, PartCheck, PartKind, PcCheck, Verdict};

use super::{below_minimum_summary, requirement_sections, verdict_badge_label};

#[test]
fn requirement_sections_aligns_steam_multiline_specs_row_for_row() {
    let reqs = vec![irori_core::Requirement {
        title: "Windows".into(),
        minimum: "Requires a 64-bit processor\nOS: Windows 10\nMemory: 6 GB RAM\nGraphics: GTX 660"
            .into(),
        recommended:
            "Requires a 64-bit processor\nOS: Windows 10\nMemory: 8 GB RAM\nGraphics: GTX 1060\nDirectX: Version 12"
                .into(),
    }];
    let sections = requirement_sections(&reqs);
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].heading.as_deref(), Some("Windows"));
    assert_eq!(sections[0].notes, vec!["Requires a 64-bit processor"]);
    assert_eq!(sections[0].rows.len(), 4);
    assert_eq!(sections[0].rows[1].label, "Memory");
    assert_eq!(sections[0].rows[1].minimum, "6 GB RAM");
    assert_eq!(sections[0].rows[1].recommended, "8 GB RAM");
    assert_eq!(sections[0].rows[3].label, "DirectX");
    assert_eq!(sections[0].rows[3].minimum, "");
    assert_eq!(sections[0].rows[3].recommended, "Version 12");
}

#[test]
fn below_minimum_summary_lists_only_short_parts() {
    crate::i18n::register();
    let passing = PcCheck {
        verdict: Verdict::Recommended,
        partial: false,
        system: Some("Windows".into()),
        parts: vec![PartCheck {
            kind: PartKind::Memory,
            minimum: Some("8 GB RAM".into()),
            recommended: Some("16 GB RAM".into()),
            have: Some("32 GiB".into()),
            at_minimum: Fit::Meets,
            at_recommended: Fit::Meets,
        }],
    };
    assert_eq!(below_minimum_summary(&passing), None);

    let failing = PcCheck {
        verdict: Verdict::Below,
        partial: false,
        system: Some("Windows".into()),
        parts: vec![
            PartCheck {
                kind: PartKind::Memory,
                minimum: Some("16 GB RAM".into()),
                recommended: Some("32 GB RAM".into()),
                have: Some("8 GiB".into()),
                at_minimum: Fit::Short,
                at_recommended: Fit::Short,
            },
            PartCheck {
                kind: PartKind::Processor,
                minimum: Some("i5-9400F".into()),
                recommended: Some("i7-12700K".into()),
                have: Some("i5-9400F".into()),
                at_minimum: Fit::Meets,
                at_recommended: Fit::Short,
            },
        ],
    };
    assert_eq!(
        below_minimum_summary(&failing).as_deref(),
        Some("Memory: 8 GiB / 16 GB RAM")
    );
}

#[test]
fn verdict_badge_label_maps_known_verdicts_and_hides_unknown() {
    crate::i18n::register();
    assert_eq!(
        verdict_badge_label(Verdict::Recommended).as_deref(),
        Some("Meets the recommended")
    );
    assert_eq!(
        verdict_badge_label(Verdict::Minimum).as_deref(),
        Some("Meets the minimum")
    );
    assert_eq!(
        verdict_badge_label(Verdict::Below).as_deref(),
        Some("Below the minimum")
    );
    assert_eq!(verdict_badge_label(Verdict::Unknown), None);
}
