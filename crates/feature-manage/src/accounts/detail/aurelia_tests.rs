use super::*;

#[test]
fn enable_aurelia_stays_disabled_until_risk_is_acknowledged() {
    // Default state starts unacknowledged.
    assert!(!AureliaOps::default().risk_acknowledged);

    // Before acknowledging: blocked whether downloading from GitHub or using a local binary.
    assert!(!can_enable_aurelia(EnableGate {
        acknowledged: false,
        downloading: false,
        has_binary: false,
        online: true,
        offered: true,
    }));
    assert!(!can_enable_aurelia(EnableGate {
        acknowledged: false,
        downloading: false,
        has_binary: true,
        online: true,
        offered: true,
    }));

    // After checking the box: enabled for 1-click official release download.
    assert!(can_enable_aurelia(EnableGate {
        acknowledged: true,
        downloading: false,
        has_binary: false,
        online: true,
        offered: true,
    }));

    // After checking the box with a local binary: enabled even when offline.
    assert!(can_enable_aurelia(EnableGate {
        acknowledged: true,
        downloading: false,
        has_binary: true,
        online: false,
        offered: false,
    }));

    // Still blocked while downloading or when offline without a local binary.
    assert!(!can_enable_aurelia(EnableGate {
        acknowledged: true,
        downloading: true,
        has_binary: false,
        online: true,
        offered: true,
    }));
    assert!(!can_enable_aurelia(EnableGate {
        acknowledged: true,
        downloading: false,
        has_binary: false,
        online: false,
        offered: true,
    }));
    assert!(!can_enable_aurelia(EnableGate {
        acknowledged: true,
        downloading: false,
        has_binary: false,
        online: true,
        offered: false,
    }));
}

#[test]
fn disabling_already_enabled_aurelia_is_not_blocked_by_opt_in_checkbox() {
    assert!(can_disable_aurelia(true, false));
    assert!(!can_disable_aurelia(true, true));
    assert!(!can_disable_aurelia(false, false));
}

#[test]
fn aurelia_github_link_target_is_validated() {
    assert_eq!(
        validated_github_url().as_deref(),
        Some("https://github.com/Drackrath/Aurelia")
    );
}

#[test]
fn aurelia_risk_strings_match_copy_and_have_no_em_or_en_dashes() {
    crate::i18n::register();
    assert_eq!(
        t("manage.steam.aurelia.learn_more").as_ref(),
        "Learn about Aurelia on GitHub"
    );
    assert_eq!(
        t("manage.steam.aurelia.risk_ack").as_ref(),
        "I understand Aurelia is an unofficial Steam client and accept that my Steam account or installation may face consequences"
    );
    assert_eq!(
        t("manage.steam.aurelia.enable_button").as_ref(),
        "Enable Aurelia"
    );

    for key in [
        "manage.steam.aurelia.title",
        "manage.steam.aurelia.optional",
        "manage.steam.aurelia.subtitle",
        "manage.steam.aurelia.warning",
        "manage.steam.aurelia.learn_more",
        "manage.steam.aurelia.risk_ack",
        "manage.steam.aurelia.enable_button",
        "manage.steam.aurelia.redownload_button",
        "manage.steam.aurelia.enabled_notice",
        "manage.steam.aurelia.launch_title",
        "manage.steam.aurelia.launch_hint",
    ] {
        let text = t(key);
        assert!(
            !text.contains('\u{2014}') && !text.contains('\u{2013}'),
            "unexpected em/en dash in {key}: {text}"
        );
    }
}
