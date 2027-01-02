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
        "manage.steam.aurelia.active",
        "manage.steam.aurelia.login_needed",
        "manage.steam.aurelia.checking_session",
        "manage.steam.aurelia.offline",
        "manage.steam.aurelia.enable_button",
        "manage.steam.aurelia.redownload_button",
        "manage.steam.aurelia.enabled_notice",
        "manage.steam.aurelia.enabled_login_needed_notice",
        "manage.steam.aurelia.login_button",
        "manage.steam.aurelia.logout_button",
        "manage.steam.aurelia.check_again",
        "manage.steam.aurelia.login_hint",
        "manage.steam.aurelia.offline_hint",
        "manage.steam.aurelia.signed_in_as",
        "manage.steam.aurelia.signed_in",
        "manage.steam.aurelia.logged_out_notice",
        "manage.steam.aurelia.logout_failed",
        "manage.steam.aurelia.qr_title",
        "manage.steam.aurelia.qr_connecting",
        "manage.steam.aurelia.qr_instructions",
        "manage.steam.aurelia.qr_scanned",
        "manage.steam.aurelia.qr_terminal_hint",
        "manage.steam.aurelia.qr_success",
        "manage.steam.aurelia.qr_success_named",
        "manage.steam.aurelia.qr_retry",
        "manage.steam.aurelia.launch_title",
        "manage.steam.aurelia.launch_hint",
        "manage.steam.aurelia.flatpak_launch_note",
    ] {
        let text = t(key);
        assert!(
            !text.contains('\u{2014}') && !text.contains('\u{2013}'),
            "unexpected em/en dash in {key}: {text}"
        );
    }
}

#[test]
fn badge_state_reflects_session_authentication() {
    assert_eq!(
        badge_state(
            false,
            true,
            false,
            &AureliaSessionState::LoggedIn {
                account: Some("chell".into()),
                steam_id: None,
            }
        ),
        AureliaBadgeState::Optional
    );
    assert_eq!(
        badge_state(true, false, false, &AureliaSessionState::LoggedOut),
        AureliaBadgeState::Optional
    );
    assert_eq!(
        badge_state(true, true, true, &AureliaSessionState::Unknown),
        AureliaBadgeState::Checking
    );
    assert_eq!(
        badge_state(true, true, false, &AureliaSessionState::LoggedOut),
        AureliaBadgeState::LoginNeeded
    );
    assert_eq!(
        badge_state(true, true, false, &AureliaSessionState::Offline),
        AureliaBadgeState::Offline
    );
    assert_eq!(
        badge_state(
            true,
            true,
            false,
            &AureliaSessionState::LoggedIn {
                account: Some("chell".into()),
                steam_id: Some(76561198000000001),
            }
        ),
        AureliaBadgeState::Active
    );
}

#[test]
fn qr_image_renders_valid_dimensions_for_steam_challenge_url() {
    let img = super::super::aurelia_login::render_qr_image("https://s.team/q/1/1234567890")
        .expect("QR code should render");
    let size = img.size(0);
    assert!(size.width.0 > 0 && size.height.0 == size.width.0);
}
