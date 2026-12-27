use super::*;

#[test]
fn settings_routes_share_a_transition_key() {
    let key = page_transition_key(&Route::Settings("general".into()));
    assert_eq!(key, "page:settings");
    assert_eq!(page_transition_key(&Route::Settings("storage".into())), key);
    assert_eq!(page_transition_key(&Route::WineManager), key);
    assert_eq!(page_transition_key(&Route::Emulators), key);
    assert_ne!(page_transition_key(&Route::Library), key);
    assert_ne!(page_transition_key(&Route::Stores), key);
}

#[test]
fn onboarding_is_left_only_when_it_turns_out_not_to_be_needed() {
    assert_eq!(
        route_once_loaded(&Route::Onboarding, false),
        Some(Route::Library)
    );
    assert_eq!(route_once_loaded(&Route::Onboarding, true), None);
    assert_eq!(route_once_loaded(&Route::Library, false), None);
    assert_eq!(route_once_loaded(&Route::BigPicture, false), None);
}

#[test]
fn only_the_locked_logins_notice_offers_retry_unlock() {
    let locked =
        irori_core::Notice::new(NoticeLevel::Warning, "Your saved logins couldn’t be opened").keys(
            irori_services::LOGINS_LOCKED_NOTICE,
            Some("shell.notice.logins_locked_message"),
            &[],
        );
    assert!(is_logins_locked(&locked));

    let mismatch =
        irori_core::Notice::new(NoticeLevel::Warning, "Your saved logins couldn’t be opened").keys(
            irori_services::LOGINS_LOCKED_NOTICE,
            Some("shell.notice.logins_key_mismatch_message"),
            &[],
        );
    assert!(is_logins_locked(&mismatch));

    let other = irori_core::Notice::new(NoticeLevel::Warning, "Other").keys(
        "shell.notice.login_expired",
        None,
        &[],
    );
    assert!(!is_logins_locked(&other));
}

#[test]
fn retry_failed_message_distinguishes_locked_and_key_mismatch() {
    let locked = keyring_notice::retry_failed_message(Some(
        irori_secrets::UnreadableReason::LockedOrUnavailable,
    ));
    let mismatch =
        keyring_notice::retry_failed_message(Some(irori_secrets::UnreadableReason::KeyMismatch));
    let fallback = keyring_notice::retry_failed_message(None);
    assert!(!locked.is_empty());
    assert!(!mismatch.is_empty());
    assert_eq!(locked, fallback);
    assert_ne!(locked, mismatch);
}

#[test]
fn only_the_countdown_notice_offers_to_keep_the_computer_on() {
    let notice = |message| {
        irori_core::Notice::new(NoticeLevel::Info, "Downloads finished").keys(
            irori_services::DOWNLOADS_FINISHED_NOTICE,
            Some(message),
            &[],
        )
    };
    assert!(is_power_countdown(&notice("shell.notice.sleep_soon")));
    assert!(is_power_countdown(&notice("shell.notice.power_off_soon")));
    assert!(!is_power_countdown(&notice(
        "shell.notice.power_off_skipped"
    )));
    assert!(!is_power_countdown(
        &irori_core::Notice::new(NoticeLevel::Info, "x").keys(
            "shell.notice.installed",
            Some("shell.notice.sleep_soon"),
            &[]
        )
    ));
}

#[test]
fn only_in_place_wine_updates_with_rollback_offer_the_shortcut() {
    let with_rollback = irori_core::Notice::new(NoticeLevel::Success, "GE-Proton updated").keys(
        "shell.notice.component_updated",
        None,
        &[
            ("name", "GE-Proton"),
            ("version", "2026-11-24"),
            (irori_services::COMPONENT_ROLLBACK_ARG, "GE-Proton-latest"),
        ],
    );
    assert!(has_wine_rollback_shortcut(&with_rollback));

    let side_by_side = irori_core::Notice::new(NoticeLevel::Success, "GE-Proton updated").keys(
        "shell.notice.component_updated",
        None,
        &[("name", "GE-Proton"), ("version", "GE-Proton10-25")],
    );
    assert!(!has_wine_rollback_shortcut(&side_by_side));

    let other_notice = irori_core::Notice::new(NoticeLevel::Success, "Other").keys(
        "shell.notice.updated",
        None,
        &[(irori_services::COMPONENT_ROLLBACK_ARG, "GE-Proton-latest")],
    );
    assert!(!has_wine_rollback_shortcut(&other_notice));
}

#[test]
fn big_picture_activates_on_exit() {
    let game = GameId::new(Runner::Gog, "123");
    let other = GameId::new(Runner::Legendary, "other");

    assert!(should_activate_on_exit(Some(&game), &game, &Route::Library));
    assert!(!should_activate_on_exit(
        Some(&game),
        &other,
        &Route::Library
    ));
    assert!(!should_activate_on_exit(None, &game, &Route::Library));
    assert!(should_activate_on_exit(None, &game, &Route::BigPicture));
    assert!(should_activate_on_exit(
        Some(&other),
        &game,
        &Route::BigPicture
    ));
}

#[test]
fn installed_prepare_shortcut_respects_host_platform_and_store_support() {
    use irori_core::{HostPlatform, InstallPlatform};

    for runner in [Runner::Legendary, Runner::Gog, Runner::Nile] {
        assert!(offers_installed_prepare_shortcut(
            runner.clone(),
            Some(InstallPlatform::Windows),
            HostPlatform::Windows,
        ));
        assert!(offers_installed_prepare_shortcut(
            runner,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
    }
    for runner in [
        Runner::Itch,
        Runner::GameJolt,
        Runner::Zoom,
        Runner::BattleNet,
        Runner::Recomp,
    ] {
        assert!(!offers_installed_prepare_shortcut(
            runner.clone(),
            Some(InstallPlatform::Windows),
            HostPlatform::Windows,
        ));
        assert!(offers_installed_prepare_shortcut(
            runner,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
    }
    assert!(!offers_installed_prepare_shortcut(
        Runner::Gog,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux,
    ));
    assert!(!offers_installed_prepare_shortcut(
        Runner::Emulation,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
}

#[cfg(feature = "feature-extensions")]
#[test]
fn stores_hooks_wires_addons_bundle_alongside_addons_view() {
    let dir = Box::leak(Box::new(tempfile::tempdir().expect("tempdir")));
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
    let state_dir = irori_core::Paths::get().state_dir();
    irori_extensions::BootSentinel::clear_after_first_frame(&state_dir);
    let backend =
        irori_services::Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");

    let hooks = crate::stores::hooks(&backend);
    assert!(hooks.addons_view.is_some());
    assert!(hooks.addons.packs_settings_panel.is_some());
    assert!(hooks.addons.extensions_manage_tab.is_some());
    assert!(hooks.addons.trial_bar_view.is_some());
    assert!(hooks.addons.game_card_badges.is_some());
    assert!(hooks.addons.sidebar_pages.is_some());
    assert!(hooks.addons.bp_extension_shelves.is_some());
    assert!(hooks.addons.bp_packs_panel.is_some());
    assert!(hooks.addons.pack_apply.swap_icon_overlay.is_some());
    #[cfg(feature = "services-media-tuning")]
    assert!(
        hooks
            .addons
            .pack_apply
            .invalidate_sound_pack_cache
            .is_some()
    );
    assert!(hooks.addons.pack_apply.arm_trial_sentinel.is_some());
    assert!(hooks.addons.pack_apply.clear_trial_sentinel.is_some());

    let sentinel = irori_extensions::BootSentinel::sentinel_path(&state_dir);
    hooks
        .addons
        .pack_apply
        .arm_trial("community.hook-trial")
        .expect("arm trial");
    assert!(sentinel.is_file());
    hooks.addons.pack_apply.clear_trial();
    assert!(!sentinel.exists());
}
