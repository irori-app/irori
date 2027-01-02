use irori_core::{NoticeLevel, Runner};

use super::look::{self, Button};
use super::*;

fn game() -> GameId {
    GameId::new(Runner::Gog, "zero")
}

fn keyed(level: NoticeLevel, key: &'static str) -> Notice {
    Notice::new(level, "English").keys(key, None, &[("title", "ZeroRanger")])
}

#[test]
fn linux_app_id_defaults_to_rdns_outside_flatpak() {
    assert_eq!(linux_app_id(None), "app.irori.Irori");
    assert_eq!(linux_app_id(Some("")), "app.irori.Irori");
    assert_eq!(linux_app_id(Some("   ")), "app.irori.Irori");
}

#[test]
fn linux_app_id_uses_flatpak_id_when_set() {
    assert_eq!(linux_app_id(Some("app.irori.Irori")), "app.irori.Irori");
    assert_eq!(linux_app_id(Some(" app.irori.Irori ")), "app.irori.Irori");
}

#[test]
fn glyph_follows_the_key_then_the_level() {
    let installed = keyed(NoticeLevel::Success, "shell.notice.installed");
    assert_eq!(look::glyph(&installed), Some("✅"));
    let expired = keyed(NoticeLevel::Warning, "shell.notice.login_expired");
    assert_eq!(
        look::glyph(&expired),
        Some("🔑"),
        "the key wins over the level"
    );
    let failed = keyed(NoticeLevel::Error, "shell.notice.download_failed");
    assert_eq!(look::glyph(&failed), Some("❌"));
    let warned = keyed(NoticeLevel::Warning, "shell.notice.sync_failed");
    assert_eq!(look::glyph(&warned), Some("⚠️"));
    let info = keyed(NoticeLevel::Info, "shell.notice.moved");
    assert_eq!(look::glyph(&info), None);

    assert_eq!(look::with_glyph(Some("✅"), "Done"), "✅ Done");
    assert_eq!(look::with_glyph(None, "Done"), "Done");
}

#[test]
fn buttons_need_a_game_and_a_user_who_may_act() {
    let installed = keyed(NoticeLevel::Success, "shell.notice.installed");
    assert!(look::buttons(&installed, true).is_empty(), "no game");
    let installed = installed.game(game());
    assert_eq!(
        look::buttons(&installed, true),
        [Button::Play, Button::GamePage]
    );
    assert_eq!(
        look::buttons(&installed, false),
        [Button::GamePage],
        "viewer mode: look, don't play"
    );

    let failed = keyed(NoticeLevel::Error, "shell.notice.install_failed").game(game());
    assert_eq!(
        look::buttons(&failed, true),
        [Button::Retry, Button::ViewLogs]
    );
    assert_eq!(look::buttons(&failed, false), [Button::ViewLogs]);
    let update = keyed(NoticeLevel::Info, "shell.notice.update_available").game(game());
    assert_eq!(look::buttons(&update, true), [Button::Update]);
    let expired =
        keyed(NoticeLevel::Warning, "shell.notice.login_expired").account(Runner::Legendary);
    assert_eq!(look::buttons(&expired, false), [Button::LogIn]);

    for b in Button::ALL {
        assert_eq!(Button::from_id(b.id()), Some(b));
    }
    assert_eq!(Button::from_id("default"), None);
}

#[test]
fn tags_group_what_replaces_what() {
    let installed = keyed(NoticeLevel::Success, "shell.notice.installed").game(game());
    let updated = keyed(NoticeLevel::Success, "shell.notice.updated").game(game());
    assert_eq!(look::tag(&installed).as_deref(), Some("irori-downloads"));
    assert_eq!(look::tag(&updated), look::tag(&installed));

    let failed = keyed(NoticeLevel::Error, "shell.notice.download_failed").game(game());
    assert_eq!(look::tag(&failed).as_deref(), Some("irori-game-gog:zero"));
    let expired = keyed(NoticeLevel::Warning, "shell.notice.login_expired").account(Runner::Gog);
    assert_eq!(look::tag(&expired).as_deref(), Some("irori-account-gog"));

    let shot = keyed(NoticeLevel::Success, "shell.notice.screenshot_saved").game(game());
    assert_eq!(look::tag(&shot), None, "each screenshot is its own");
}

#[test]
fn category_and_priority() {
    let installed = keyed(NoticeLevel::Success, "shell.notice.installed");
    assert_eq!(look::category(&installed), Some("transfer.complete"));
    assert!(!look::low_priority(&installed));
    let failed = keyed(NoticeLevel::Error, "shell.notice.download_failed");
    assert_eq!(look::category(&failed), Some("transfer.error"));
    let unlocked = keyed(NoticeLevel::Success, "shell.notice.achievement_unlocked");
    assert_eq!(look::category(&unlocked), None);
    assert!(look::low_priority(&unlocked));
}

#[test]
fn short_body_keeps_the_first_line_and_cuts_long_ones() {
    assert_eq!(look::short_body(""), "");
    assert_eq!(
        look::short_body("\n  Connection reset by peer \nat depot.rs:12"),
        "Connection reset by peer"
    );
    let long = "é".repeat(130);
    let short = look::short_body(&long);
    assert_eq!(short.chars().count(), 121);
    assert!(short.ends_with('…'));
}

#[test]
fn only_notifications_with_buttons_use_the_chosen_popup_time() {
    use irori_settings_schema::NotificationTime;
    use std::time::Duration;

    assert_eq!(
        look::popup_time(&[Button::Play], NotificationTime::default()),
        Some(Duration::from_secs(15))
    );
    assert_eq!(
        look::popup_time(&[Button::Retry], NotificationTime::UntilDismissed),
        Some(Duration::ZERO)
    );
    assert_eq!(
        look::popup_time(&[Button::Play], NotificationTime::Desktop),
        None
    );
    assert_eq!(
        look::popup_time(&[], NotificationTime::Seconds30),
        None,
        "no buttons: the desktop's own setting"
    );
}

#[test]
fn notices_about_one_game_are_titled_with_its_name() {
    let installed = keyed(NoticeLevel::Success, "shell.notice.installed").game(game());
    assert_eq!(
        look::status(&installed),
        Some((look::Status::Installed, "ZeroRanger"))
    );
    let failed = keyed(NoticeLevel::Error, "shell.notice.download_failed").game(game());
    assert_eq!(
        look::status(&failed).map(|(s, _)| s),
        Some(look::Status::DownloadFailed)
    );

    let without_game = keyed(NoticeLevel::Success, "shell.notice.installed");
    assert_eq!(look::status(&without_game), None, "no game to name");
    let moved = keyed(NoticeLevel::Info, "shell.notice.moved").game(game());
    assert_eq!(look::status(&moved), None, "keeps its own title");
}

#[test]
fn status_line_puts_the_symbol_and_status_before_the_detail() {
    crate::i18n::register(crate::i18n::CATALOGS);
    assert_eq!(
        status_line(Some("✅"), "Installed", "12.4 GiB · Ready to play"),
        "✅ Installed · 12.4 GiB · Ready to play"
    );
    assert_eq!(
        status_line(None, "Update available", ""),
        "Update available"
    );
}

#[test]
fn saved_screenshots_and_clips_offer_open_and_show_in_folder() {
    let saved = |key: &'static str, path: &str| {
        keyed(NoticeLevel::Success, key)
            .message(path.to_owned())
            .game(game())
    };
    // Absolute on every OS (Windows needs a drive); nothing is read.
    let shot_path = std::env::temp_dir().join("shots").join("ZeroRanger 1.png");
    let clip_path = std::env::temp_dir().join("clips").join("ZeroRanger.mkv");
    let shot = saved(
        "shell.notice.screenshot_saved",
        &shot_path.to_string_lossy(),
    );
    assert_eq!(look::saved_file(&shot), Some(shot_path));
    assert_eq!(
        look::buttons(&shot, false),
        [Button::Open, Button::ShowInFolder],
        "viewing a file is fine in viewer mode"
    );
    let clip = saved("shell.notice.clip_saved", &clip_path.to_string_lossy());
    assert_eq!(
        look::buttons(&clip, true),
        [Button::Open, Button::ShowInFolder]
    );

    let relative = saved("shell.notice.screenshot_saved", "ZeroRanger 1.png");
    assert_eq!(look::saved_file(&relative), None, "not a full path");
    assert!(look::buttons(&relative, true).is_empty());
    let installed = saved("shell.notice.installed", "/games/zero");
    assert_eq!(look::saved_file(&installed), None);
}

#[test]
fn view_logs_opens_the_game_log_or_irori_log_for_steam() {
    assert_eq!(
        game_log_route(&game()),
        Route::GameSettings(game(), SharedString::from("log"))
    );
    assert_eq!(
        game_log_route(&GameId::new(Runner::Steam, "620")),
        Route::Settings(SharedString::from("logs"))
    );
    let failed = keyed(NoticeLevel::Error, "shell.notice.download_failed");
    assert!(look::is_failed_download(&failed));
}
