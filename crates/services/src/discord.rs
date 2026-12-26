//! Discord Rich Presence: "Playing \<game\>" while a game Irori started runs,
//! through Discord's local IPC socket (`discord-ipc-N`; the
//! `discord-rich-presence` crate finds it in `XDG_RUNTIME_DIR` and the
//! Flatpak and Snap folders, or as the Windows named pipe).
//!
//! One worker task owns the connection. It wakes only when a session starts
//! or ends, and while a game runs and Discord can't be reached it tries again
//! every [`RETRY`], so a Discord started after the game still shows it.
//! Nothing runs, and no socket is open, while no game is shown. The IPC is
//! blocking, so every call to it runs on the blocking pool. A launch never
//! waits for Discord.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use discord_rich_presence::activity::{
    Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps,
};
use discord_rich_presence::{DiscordIpc as _, DiscordIpcClient};
use irori_core::{GameId, GameInfo, Runner};
use parking_lot::Mutex;
use tokio::sync::watch;

/// How long to wait before looking for Discord again while a game runs.
const RETRY: Duration = Duration::from_secs(60);

/// Public home page linked from the badge and the Irori button.
const IRORI_URL: &str = "https://irori.app";

/// Full-bleed PNG mark served from the website and fetched through Discord's
/// media proxy, so both Irori's default application and custom user
/// `discordClientId` apps show the current logo.
const IRORI_ICON_URL: &str = "https://irori.app/brand/irori-discord.png";

/// Discord's field limits: text fields require 2..=128 bytes, clickable
/// activity/asset URLs cap at 256 bytes, button labels cap at 32 bytes, and
/// button/image URLs cap at 512 bytes.
const MIN_TEXT_CHARS: usize = 2;
const MAX_TEXT: usize = 128;
const MAX_ACTIVITY_URL: usize = 256;
const MAX_BUTTON_LABEL: usize = 32;
const MAX_URL: usize = 512;

/// What Discord shows for one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The Discord application the activity belongs to.
    pub application: String,
    pub title: String,
    /// Store, third-party launcher, or emulated console shown as the activity's
    /// state line.
    pub source: Option<String>,
    /// Unix time in milliseconds.
    pub started_ms: i64,
    /// An `https` image of the game, which Discord shows as the large image.
    pub cover: Option<String>,
    /// The game's store page, linked from the title, cover, and store button.
    pub store_url: Option<String>,
}

fn web_url(url: Option<&str>, max: usize) -> Option<String> {
    url.map(str::trim)
        .filter(|u| u.starts_with("https://") && u.len() <= max)
        .map(str::to_string)
}

fn web_cover(game: &GameInfo) -> Option<String> {
    web_url(game.art_square.as_deref(), MAX_URL)
        .or_else(|| web_url(game.art_cover.as_deref(), MAX_URL))
        .or_else(|| web_url(game.art_icon.as_deref(), MAX_URL))
        .or_else(|| web_url(game.art_wide.as_deref(), MAX_URL))
}

impl Shown {
    #[cfg(test)]
    pub(crate) fn new(application: String, id: &GameId, game: &GameInfo, started_ms: i64) -> Self {
        Self::with_cover_fallback(application, id, game, started_ms, || None)
    }

    pub(crate) fn with_cover_fallback(
        application: String,
        id: &GameId,
        game: &GameInfo,
        started_ms: i64,
        fallback_cover: impl FnOnce() -> Option<String>,
    ) -> Self {
        let source = match &id.runner {
            Runner::Sideload => None,
            Runner::Emulation => game
                .system
                .as_deref()
                .and_then(irori_engines::systems::get)
                .map(|s| s.name.clone()),
            Runner::Launchers => game
                .third_party_managed_app
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            runner => Some(runner.store_name().to_string()),
        }
        .map(|s| clip(&s, MAX_TEXT))
        .filter(|s| s.chars().count() >= MIN_TEXT_CHARS);

        Self {
            application,
            title: clip(game.title.trim(), MAX_TEXT),
            source,
            started_ms,
            // Discord fetches external images through its media proxy; local
            // files and plain http can't be shown.
            cover: web_cover(game).or_else(|| web_url(fallback_cover().as_deref(), MAX_URL)),
            store_url: web_url(game.store_url.as_deref(), MAX_URL),
        }
    }

    /// The activity Discord is sent.
    fn activity(&self) -> Activity<'_> {
        let title = wire_text(&self.title);
        let activity_store_url = self
            .store_url
            .as_deref()
            .filter(|u| u.len() <= MAX_ACTIVITY_URL);

        let assets = if let Some(cover) = &self.cover {
            let mut assets = Assets::new()
                .large_image(cover.as_str())
                .large_text(title.clone())
                .small_image(IRORI_ICON_URL)
                .small_text("Irori")
                .small_url(IRORI_URL);
            if let Some(url) = activity_store_url {
                assets = assets.large_url(url);
            }
            assets
        } else {
            Assets::new()
                .large_image(IRORI_ICON_URL)
                .large_text("Irori")
                .large_url(IRORI_URL)
        };

        let mut activity = Activity::new()
            .activity_type(ActivityType::Playing)
            .status_display_type(StatusDisplayType::Details)
            .details(title)
            .timestamps(Timestamps::new().start(self.started_ms))
            .assets(assets);
        if let Some(url) = activity_store_url {
            activity = activity.details_url(url);
        }
        if let Some(source) = &self.source {
            activity = activity.state(source.as_str());
        }

        let mut buttons = Vec::with_capacity(2);
        if let (Some(url), Some(source)) = (&self.store_url, &self.source) {
            // A store's or launcher's name labels its own page in every language.
            let label = clip(source, MAX_BUTTON_LABEL);
            if !label.is_empty() {
                buttons.push(Button::new(label, url.as_str()));
            }
        }
        buttons.push(Button::new("Irori", IRORI_URL));
        activity.buttons(buttons)
    }
}

/// Ensure a required text field satisfies Discord's 2-character minimum
/// without mutating `Shown.title` or allocating for normal titles.
fn wire_text(text: &str) -> Cow<'_, str> {
    if text.is_empty() {
        return Cow::Borrowed("Irori");
    }
    if text.chars().count() < MIN_TEXT_CHARS {
        return Cow::Owned(format!("{text}\u{200B}"));
    }
    Cow::Borrowed(text)
}

/// `text` cut to at most `max` bytes on a character boundary.
fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("").to_string()
}

/// The sessions Discord could show, latest last. The latest one is shown;
/// when it ends, the one before it comes back.
#[derive(Debug, Default)]
struct Sessions(Vec<(GameId, Shown)>);

impl Sessions {
    fn start(&mut self, id: GameId, shown: Shown) {
        self.0.retain(|(g, _)| g != &id);
        self.0.push((id, shown));
    }

    fn end(&mut self, id: &GameId) {
        self.0.retain(|(g, _)| g != id);
    }

    fn top(&self) -> Option<Shown> {
        self.0.last().map(|(_, s)| s.clone())
    }
}

/// Rich Presence for the backend's sessions. Cheap to clone.
#[derive(Clone)]
pub(crate) struct Presence {
    sessions: Arc<Mutex<Sessions>>,
    want: Arc<watch::Sender<Option<Shown>>>,
    worker: Arc<AtomicBool>,
}

impl Default for Presence {
    fn default() -> Self {
        Self {
            sessions: Arc::default(),
            want: Arc::new(watch::channel(None).0),
            worker: Arc::default(),
        }
    }
}

impl Presence {
    /// Show `shown` for `id` from now on. Must run inside the Tokio runtime;
    /// returns at once.
    pub(crate) fn playing(&self, id: GameId, shown: Shown) {
        let top = {
            let mut sessions = self.sessions.lock();
            sessions.start(id, shown);
            sessions.top()
        };
        self.want.send_replace(top);
        if !self.worker.swap(true, Ordering::SeqCst) {
            irori_core::task::spawn(run(self.want.subscribe()));
        }
    }

    /// The session of `id` ended: show the one before it, or nothing.
    pub(crate) fn ended(&self, id: &GameId) {
        let top = {
            let mut sessions = self.sessions.lock();
            sessions.end(id);
            sessions.top()
        };
        self.want.send_replace(top);
    }
}

/// The connection to Discord, with the application it was opened for.
type Connection = Option<(String, DiscordIpcClient)>;

async fn run(mut want: watch::Receiver<Option<Shown>>) {
    let mut connection: Connection = None;
    loop {
        let wanted = want.borrow_and_update().clone();
        let (kept, done) = irori_core::task::spawn_blocking(move || apply(connection, wanted))
            .await
            .unwrap_or((None, false));
        connection = kept;
        if done {
            if want.changed().await.is_err() {
                return;
            }
        } else {
            tokio::select! {
                changed = want.changed() => if changed.is_err() { return },
                _ = tokio::time::sleep(RETRY) => {}
            }
        }
    }
}

/// Bring Discord in line with `wanted`. Returns the connection to keep and
/// whether Discord shows what was wanted.
fn apply(connection: Connection, wanted: Option<Shown>) -> (Connection, bool) {
    let Some(shown) = wanted else {
        if let Some((_, mut client)) = connection {
            let _ = client.clear_activity();
            let _ = client.close();
        }
        return (None, true);
    };
    let mut client = match connection {
        Some((app, client)) if app == shown.application => client,
        other => {
            if let Some((_, mut old)) = other {
                let _ = old.close();
            }
            let mut client = DiscordIpcClient::new(&shown.application);
            if let Err(e) = client.connect() {
                tracing::debug!("Discord isn't reachable: {e}");
                return (None, false);
            }
            client
        }
    };
    match client.set_activity(shown.activity()) {
        Ok(()) => (Some((shown.application.clone(), client)), true),
        Err(e) => {
            tracing::debug!("Discord presence: {e}");
            let _ = client.close();
            (None, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(title: &str) -> GameInfo {
        GameInfo {
            title: title.into(),
            ..GameInfo::default()
        }
    }

    fn id(runner: Runner, app: &str) -> GameId {
        GameId::new(runner, app)
    }

    #[test]
    fn shows_the_game_with_its_cover_and_store_page() {
        let mut info = game("Hades");
        info.art_cover = Some("https://images.gog.com/hades_cover.jpg".into());
        info.art_square = Some("file:///home/me/hades.png".into());
        info.store_url = Some("https://www.gog.com/game/hades".into());
        let shown = Shown::new("42".into(), &id(Runner::Gog, "1"), &info, 1_700_000_000_000);
        assert_eq!(
            shown.cover.as_deref(),
            Some("https://images.gog.com/hades_cover.jpg"),
            "local files can't be shown"
        );
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["details"], "Hades");
        assert_eq!(json["details_url"], "https://www.gog.com/game/hades");
        assert_eq!(json["state"], "GOG");
        assert_eq!(json["type"], 0);
        assert_eq!(json["status_display_type"], 2);
        assert_eq!(json["timestamps"]["start"], 1_700_000_000_000i64);
        assert_eq!(
            json["assets"]["large_image"],
            "https://images.gog.com/hades_cover.jpg"
        );
        assert_eq!(json["assets"]["large_text"], "Hades");
        assert_eq!(
            json["assets"]["large_url"],
            "https://www.gog.com/game/hades"
        );
        assert_eq!(json["assets"]["small_image"], IRORI_ICON_URL);
        assert_eq!(json["assets"]["small_text"], "Irori");
        assert_eq!(json["assets"]["small_url"], IRORI_URL);
        assert_eq!(json["buttons"][0]["label"], "GOG");
        assert_eq!(json["buttons"][0]["url"], "https://www.gog.com/game/hades");
        assert_eq!(json["buttons"][1]["label"], "Irori");
        assert_eq!(json["buttons"][1]["url"], IRORI_URL);
    }

    #[test]
    fn added_games_without_cover_fall_back_to_irori_logo() {
        let mut info = game("My game");
        info.store_url = Some("https://example.com".into());
        info.art_cover = Some("http://example.com/cover.png".into());
        let shown = Shown::new("42".into(), &id(Runner::Sideload, "x"), &info, 0);
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["details"], "My game");
        assert_eq!(json["details_url"], "https://example.com");
        assert!(json.get("state").is_none());
        assert_eq!(json["assets"]["large_image"], IRORI_ICON_URL);
        assert_eq!(json["assets"]["large_text"], "Irori");
        assert_eq!(json["assets"]["large_url"], IRORI_URL);
        assert!(json["assets"].get("small_image").is_none());
        assert_eq!(json["buttons"].as_array().map(Vec::len), Some(1));
        assert_eq!(json["buttons"][0]["label"], "Irori");
        assert_eq!(json["buttons"][0]["url"], IRORI_URL);
    }

    #[test]
    fn emulation_and_third_party_launchers_populate_state() {
        let mut rom = game("Chrono Trigger");
        rom.system = Some("snes".into());
        let shown = Shown::new("42".into(), &id(Runner::Emulation, "ct"), &rom, 0);
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["state"], "Super Nintendo");
        assert_eq!(json["buttons"].as_array().map(Vec::len), Some(1));
        assert_eq!(json["buttons"][0]["label"], "Irori");

        let mut bnet = game("Diablo IV");
        bnet.third_party_managed_app = Some("Battle.net".into());
        bnet.store_url = Some("https://shop.battle.net/product/diablo-iv".into());
        let shown = Shown::new("42".into(), &id(Runner::Launchers, "d4"), &bnet, 0);
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["state"], "Battle.net");
        assert_eq!(json["buttons"].as_array().map(Vec::len), Some(2));
        assert_eq!(json["buttons"][0]["label"], "Battle.net");
        assert_eq!(
            json["buttons"][0]["url"],
            "https://shop.battle.net/product/diablo-iv"
        );
        assert_eq!(json["buttons"][1]["label"], "Irori");
    }

    #[test]
    fn activity_urls_respect_256_byte_cap_and_wide_cover_fallback() {
        let long_url = format!("https://example.com/{}", "a".repeat(260));
        assert!(long_url.len() > MAX_ACTIVITY_URL && long_url.len() <= MAX_URL);
        let mut info = game("X");
        info.art_wide = Some("https://cdn.example.com/wide.jpg".into());
        info.store_url = Some(long_url.clone());
        let shown = Shown::new("42".into(), &id(Runner::Steam, "1"), &info, 0);
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert!(json["details"].as_str().unwrap().chars().count() >= MIN_TEXT_CHARS);
        assert!(json.get("details_url").is_none());
        assert!(json["assets"].get("large_url").is_none());
        assert_eq!(
            json["assets"]["large_image"],
            "https://cdn.example.com/wide.jpg"
        );
        assert_eq!(json["buttons"][0]["label"], "Steam");
        assert_eq!(json["buttons"][0]["url"], long_url);
    }

    #[test]
    fn long_titles_are_cut_on_a_character() {
        let title = "é".repeat(100);
        let shown = Shown::new("1".into(), &id(Runner::Gog, "1"), &game(&title), 0);
        assert!(shown.title.len() <= MAX_TEXT);
        assert!(shown.title.chars().all(|c| c == 'é'));
    }

    #[test]
    fn the_latest_session_shows_and_the_previous_one_returns() {
        let a = id(Runner::Gog, "a");
        let b = id(Runner::Steam, "b");
        let shown = |t: &str| Shown::new("1".into(), &a, &game(t), 0);
        let mut s = Sessions::default();
        assert_eq!(s.top(), None);
        s.start(a.clone(), shown("A"));
        s.start(b.clone(), shown("B"));
        assert_eq!(s.top().unwrap().title, "B");
        s.end(&b);
        assert_eq!(s.top().unwrap().title, "A");
        s.end(&b);
        assert_eq!(s.top().unwrap().title, "A");
        s.end(&a);
        assert_eq!(s.top(), None);
    }

    #[test]
    fn fallback_cover_is_used_only_when_game_has_no_https_cover() {
        let mut steam = game("Portal 2");
        steam.art_cover =
            Some("file:///steam/appcache/librarycache/620/library_600x900_2x.jpg".into());
        steam.art_square = Some("file:///steam/appcache/librarycache/620/header.jpg".into());
        steam.art_wide = Some("file:///steam/appcache/librarycache/620/header.jpg".into());
        steam.store_url = Some("https://store.steampowered.com/app/620/".into());

        let remote = "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/620/abc/library_capsule.jpg";
        let shown = Shown::with_cover_fallback(
            "42".into(),
            &id(Runner::Steam, "620"),
            &steam,
            1_700_000_000_000,
            || Some(remote.into()),
        );
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["assets"]["large_image"], remote);
        assert_eq!(json["assets"]["small_image"], IRORI_ICON_URL);

        // An explicit https:// override on the game wins without consulting the fallback.
        let mut overridden = steam.clone();
        overridden.art_cover = Some("https://cdn.example.com/custom-cover.png".into());
        let mut called = false;
        let shown = Shown::with_cover_fallback(
            "42".into(),
            &id(Runner::Steam, "620"),
            &overridden,
            1_700_000_000_000,
            || {
                called = true;
                Some(remote.into())
            },
        );
        assert!(!called);
        assert_eq!(
            shown.cover.as_deref(),
            Some("https://cdn.example.com/custom-cover.png")
        );

        // Non-https and oversized fallbacks are rejected cleanly.
        for bad in [
            "file:///tmp/cover.png".to_string(),
            "http://example.com/cover.png".to_string(),
            format!("https://example.com/{}", "a".repeat(MAX_URL)),
        ] {
            let shown = Shown::with_cover_fallback(
                "42".into(),
                &id(Runner::Steam, "620"),
                &steam,
                0,
                || Some(bad),
            );
            assert_eq!(shown.cover, None);
            let json = serde_json::to_value(shown.activity()).unwrap();
            assert_eq!(json["assets"]["large_image"], IRORI_ICON_URL);
        }
    }
}
