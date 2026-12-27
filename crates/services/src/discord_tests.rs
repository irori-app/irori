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
    steam.art_cover = Some("file:///steam/appcache/librarycache/620/library_600x900_2x.jpg".into());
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
        let shown =
            Shown::with_cover_fallback("42".into(), &id(Runner::Steam, "620"), &steam, 0, || {
                Some(bad)
            });
        assert_eq!(shown.cover, None);
        let json = serde_json::to_value(shown.activity()).unwrap();
        assert_eq!(json["assets"]["large_image"], IRORI_ICON_URL);
    }
}
