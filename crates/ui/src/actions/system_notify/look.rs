//! How a notice looks on the desktop: its symbol, buttons, XDG category,
//! priority and tag. Pure functions of the notice, so they're tested without
//! a desktop.

use std::path::PathBuf;
use std::time::Duration;

use irori_core::{Notice, NoticeLevel};
use irori_settings_schema::NotificationTime;

/// The longest body a desktop notification gets; the full text is in Irori.
const BODY_CHARS: usize = 120;

/// A button a notification offers, and what pressing it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Play,
    /// Opens the game's page, as a click on the notification does.
    GamePage,
    Retry,
    /// Opens the log that says what went wrong.
    ViewLogs,
    Update,
    LogIn,
    /// Opens a saved screenshot or clip with the desktop's app for it.
    Open,
    /// Shows a saved screenshot or clip in the file manager.
    ShowInFolder,
}

impl Button {
    pub(super) const ALL: [Button; 8] = [
        Button::Play,
        Button::GamePage,
        Button::Retry,
        Button::ViewLogs,
        Button::Update,
        Button::LogIn,
        Button::Open,
        Button::ShowInFolder,
    ];

    pub(super) fn id(self) -> &'static str {
        match self {
            Button::Play => "play",
            Button::GamePage => "game-page",
            Button::Retry => "retry",
            Button::ViewLogs => "view-logs",
            Button::Update => "update",
            Button::LogIn => "log-in",
            Button::Open => "open",
            Button::ShowInFolder => "show-in-folder",
        }
    }

    pub(super) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == id)
    }
}

/// What happened to a game, for a notification titled with the game's name
/// (shown bold by desktops) and this as the first words of its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Installed,
    Updated,
    Repaired,
    DownloadFailed,
    InstallFailed,
    UpdateAvailable,
    AchievementUnlocked,
    AchievementsUnlocked,
    ScreenshotSaved,
    ClipSaved,
}

/// The status of a notice about one game, with the game's name; `None` for
/// other notices, which keep their own title.
pub(super) fn status(n: &Notice) -> Option<(Status, &str)> {
    n.game.as_ref()?;
    let title = n
        .args
        .iter()
        .find(|(k, _)| *k == "title")
        .map(|(_, v)| v.as_str())
        .filter(|t| !t.trim().is_empty())?;
    let status = match n.title_key? {
        "shell.notice.installed" => Status::Installed,
        "shell.notice.updated" => Status::Updated,
        "shell.notice.repaired" => Status::Repaired,
        "shell.notice.download_failed" => Status::DownloadFailed,
        "shell.notice.install_failed" => Status::InstallFailed,
        "shell.notice.update_available" => Status::UpdateAvailable,
        "shell.notice.achievement_unlocked" => Status::AchievementUnlocked,
        "shell.notice.achievements_unlocked" => Status::AchievementsUnlocked,
        "shell.notice.screenshot_saved" => Status::ScreenshotSaved,
        "shell.notice.clip_saved" => Status::ClipSaved,
        _ => return None,
    };
    Some((status, title))
}

/// Notices of a failed download or install: Irori's log says why.
pub(super) fn is_failed_download(n: &Notice) -> bool {
    matches!(
        n.title_key,
        Some("shell.notice.download_failed" | "shell.notice.install_failed")
    )
}

/// The screenshot or clip a notice says was saved: its message is the
/// file's full path.
pub(super) fn saved_file(n: &Notice) -> Option<PathBuf> {
    if !matches!(
        n.title_key,
        Some("shell.notice.screenshot_saved" | "shell.notice.clip_saved")
    ) {
        return None;
    }
    let path = PathBuf::from(n.message.as_deref()?.trim());
    path.is_absolute().then_some(path)
}

/// Notices of a finished download: several in a row are told as one.
pub(super) fn is_finished_download(n: &Notice) -> bool {
    matches!(
        n.title_key,
        Some("shell.notice.installed" | "shell.notice.updated")
    )
}

/// The symbol a notice's title starts with.
pub(super) fn glyph(n: &Notice) -> Option<&'static str> {
    let by_key = match n.title_key {
        Some("shell.notice.installed" | "shell.notice.repaired") => Some("✅"),
        Some("shell.notice.updated" | "shell.notice.component_updated") => Some("🔄"),
        Some("shell.notice.achievement_unlocked" | "shell.notice.achievements_unlocked") => {
            Some("🏆")
        }
        Some("shell.notice.screenshot_saved") => Some("📸"),
        Some("shell.notice.clip_saved") => Some("🎬"),
        Some("shell.notice.login_expired" | "shell.notice.logins_locked") => Some("🔑"),
        Some("shell.notice.update_available" | "shell.notice.updates_available") => Some("⬇️"),
        Some("shell.notice.launcher_sync_added") => Some("🎮"),
        _ => None,
    };
    by_key.or(match n.level {
        NoticeLevel::Error => Some("❌"),
        NoticeLevel::Warning => Some("⚠️"),
        NoticeLevel::Info | NoticeLevel::Success => None,
    })
}

/// `title` behind `glyph`, when there is one.
pub(super) fn with_glyph(glyph: Option<&str>, title: &str) -> String {
    match glyph {
        Some(g) => format!("{g} {title}"),
        None => title.to_owned(),
    }
}

/// The buttons a notice offers. `can_act` is false in viewer mode, where
/// nothing is launched or downloaded.
pub(super) fn buttons(n: &Notice, can_act: bool) -> Vec<Button> {
    let about_game = n.game.is_some() && can_act;
    match n.title_key {
        Some("shell.notice.installed" | "shell.notice.updated" | "shell.notice.repaired")
            if n.game.is_some() =>
        {
            if can_act {
                vec![Button::Play, Button::GamePage]
            } else {
                vec![Button::GamePage]
            }
        }
        Some("shell.notice.download_failed" | "shell.notice.install_failed") if about_game => {
            vec![Button::Retry, Button::ViewLogs]
        }
        Some("shell.notice.download_failed" | "shell.notice.install_failed") => {
            vec![Button::ViewLogs]
        }
        Some("shell.notice.screenshot_saved" | "shell.notice.clip_saved")
            if saved_file(n).is_some() =>
        {
            vec![Button::Open, Button::ShowInFolder]
        }
        Some("shell.notice.update_available") if about_game => vec![Button::Update],
        Some("shell.notice.login_expired") if n.account.is_some() => vec![Button::LogIn],
        _ => Vec::new(),
    }
}

/// The XDG notification category of a notice.
pub(super) fn category(n: &Notice) -> Option<&'static str> {
    match n.title_key {
        Some("shell.notice.installed" | "shell.notice.updated" | "shell.notice.repaired") => {
            Some("transfer.complete")
        }
        Some("shell.notice.download_failed" | "shell.notice.install_failed") => {
            Some("transfer.error")
        }
        _ => None,
    }
}

/// Notices that can wait: servers may show them quietly.
pub(super) fn low_priority(n: &Notice) -> bool {
    matches!(
        n.title_key,
        Some(
            "shell.notice.achievement_unlocked"
                | "shell.notice.achievements_unlocked"
                | "shell.notice.screenshot_saved"
                | "shell.notice.clip_saved"
        )
    )
}

/// The tag a notice is posted under: one per game for what happens to its
/// install, one per store account, one for finished downloads; `None` for a
/// notice of its own.
pub(super) fn tag(n: &Notice) -> Option<String> {
    if is_finished_download(n) {
        return Some("irori-downloads".to_owned());
    }
    if n.title_key == Some("shell.notice.deals_price_alert_title") {
        let key = n
            .args
            .iter()
            .find(|(k, _)| *k == "key")
            .map_or("deal", |(_, v)| v.as_str());
        return Some(format!("irori-deal-alert-{key}"));
    }
    let lifecycle = matches!(
        n.title_key,
        Some(
            "shell.notice.repaired"
                | "shell.notice.download_failed"
                | "shell.notice.install_failed"
                | "shell.notice.update_available"
        )
    );
    match (&n.game, &n.account) {
        (Some(id), _) if lifecycle => Some(format!("irori-game-{id}")),
        (None, Some(runner)) => Some(format!("irori-account-{}", runner.id())),
        _ => None,
    }
}

/// The first line of `body`, cut to [`BODY_CHARS`] characters.
pub(super) fn short_body(body: &str) -> String {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    match line.char_indices().nth(BODY_CHARS) {
        Some((cut, _)) => {
            let kept = line.get(..cut).unwrap_or(line).trim_end();
            format!("{kept}…")
        }
        None => line.to_owned(),
    }
}

/// How long the popup stays up: the user's choice when it offers buttons
/// (the desktop's usual few seconds are too short to reach for Play),
/// otherwise the desktop's own setting.
pub(super) fn popup_time(buttons: &[Button], time: NotificationTime) -> Option<Duration> {
    if buttons.is_empty() {
        None
    } else {
        time.duration()
    }
}
