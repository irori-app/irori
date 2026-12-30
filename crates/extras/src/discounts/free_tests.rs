use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

#[test]
fn drops_third_party_key_and_points_giveaways() {
    let payload = r#"[
        {
            "id": 3716,
            "title": "Dwarven Realms (Steam) Key Giveaway",
            "worth": "$9.99",
            "platforms": "PC, Steam",
            "end_date": "N/A",
            "open_giveaway_url": "https://www.gamerpower.com/open/dwarven-realms-steam-key-giveaway",
            "description": "Claim free Steam keys for Dwarven Realms! Please note this Steam Key giveaway requires 10 ARP (Arena Reward Points) to claim a key.",
            "instructions": "1. Log in to your free Alienware account and click the button to unlock your key (10 ARP required).\r\n2. Choose \"activate a Product on Steam\" to redeem your Steam key.",
            "status": "Active"
        },
        {
            "id": 4001,
            "title": "Promo Game (Steam) Giveaway",
            "worth": "$14.99",
            "platforms": "PC, Steam",
            "open_giveaway_url": "https://www.gamerpower.com/open/promo-game-steam-giveaway",
            "description": "Grab a free copy via Fanatical newsletter signup.",
            "instructions": "1. Link your Steam account on Fanatical and redeem your key.",
            "status": "Active"
        },
        {
            "id": 4002,
            "title": "Direct Third-Party Link (Steam) Giveaway",
            "worth": "$9.99",
            "platforms": "PC, Steam",
            "open_giveaway_url": "https://na.alienwarearena.com/giveaways/some-game",
            "description": "Free game.",
            "instructions": "Click to claim.",
            "status": "Active"
        },
        {
            "id": 3860,
            "title": "Dead Age 2 (GOG) Giveaway",
            "worth": "$17.99",
            "platforms": "PC, GOG, DRM-Free",
            "end_date": "2026-11-30 14:40:09",
            "open_giveaway_url": "https://www.gamerpower.com/open/dead-age-2-gog-giveaway",
            "description": "Download Dead Age 2 for free via GOG!",
            "instructions": "1. Visit the GOG home page.\r\n2. Click the Get it Free button.",
            "status": "Active"
        },
        {
            "id": 3865,
            "title": "OUTBREAK BREAKER (itch.io) Giveaway",
            "worth": "$3.99",
            "platforms": "PC, Itch.io, DRM-Free",
            "end_date": "2026-12-02 23:59:00",
            "open_giveaway_url": "https://www.gamerpower.com/open/outbreak-breaker-itch-io-giveaway",
            "description": "Claim OUTBREAK BREAKER for free via itch.io!",
            "instructions": "1. Click Download or Claim on itch.io.",
            "status": "Active"
        }
    ]"#;

    let parsed = parse_gamerpower_free_games(payload.as_bytes()).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, "gp-3860");
    assert_eq!(parsed[0].title, "Dead Age 2");
    assert_eq!(parsed[0].store, FreeStore::Gog);
    assert_eq!(parsed[1].id, "gp-3865");
    assert_eq!(parsed[1].title, "OUTBREAK BREAKER");
    assert_eq!(parsed[1].store, FreeStore::Itch);
}

#[test]
fn avoids_false_positives_on_normal_game_titles() {
    let payload = r#"[
        {
            "id": 1,
            "title": "Monkey Island (Steam) Giveaway",
            "platforms": "PC, Steam",
            "open_giveaway_url": "https://www.gamerpower.com/open/monkey-island-steam-giveaway",
            "description": "Grab Monkey Island free on Steam.",
            "instructions": "Click Add to Account on Steam.",
            "status": "Active"
        },
        {
            "id": 2,
            "title": "Warp Drive (GOG) Giveaway",
            "platforms": "PC, GOG",
            "open_giveaway_url": "https://www.gamerpower.com/open/warp-drive-gog-giveaway",
            "description": "Warp through space for free on GOG.",
            "instructions": "Claim on the GOG giveaway banner.",
            "status": "Active"
        },
        {
            "id": 3,
            "title": "KeyWe (itch.io) Giveaway",
            "platforms": "PC, Itch.io",
            "open_giveaway_url": "https://www.gamerpower.com/open/keywe-itch-io-giveaway",
            "description": "A cute postal puzzle game free on itch.io.",
            "instructions": "Download directly via itch.io.",
            "status": "Active"
        },
        {
            "id": 4,
            "title": "The Golden Key (itch.io) Giveaway",
            "platforms": "PC, Itch.io",
            "open_giveaway_url": "https://www.gamerpower.com/open/the-golden-key-itch-io-giveaway",
            "description": "Short adventure free on itch.io.",
            "instructions": "Claim on itch.io.",
            "status": "Active"
        }
    ]"#;

    let parsed = parse_gamerpower_free_games(payload.as_bytes()).unwrap();
    let titles: Vec<&str> = parsed.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Monkey Island", "Warp Drive", "KeyWe", "The Golden Key"]
    );
}

#[test]
fn validates_official_store_and_gamerpower_urls() {
    assert!(is_allowed_store_url(
        FreeStore::Steam,
        "https://store.steampowered.com/app/12345/"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Steam,
        "https://steampowered.com/app/12345/"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Steam,
        "https://na.alienwarearena.com/giveaways/steam"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Steam,
        "http://store.steampowered.com/app/12345/"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Steam,
        "https://user@store.steampowered.com/app/12345/"
    ));

    assert!(is_allowed_store_url(
        FreeStore::Gog,
        "https://www.gog.com/en/game/dead_age_2"
    ));
    assert!(is_allowed_store_url(
        FreeStore::Gog,
        "https://gog.com/#giveaway"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Gog,
        "https://evil-gog.com/en/game/dead_age_2"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Gog,
        "https://gog.com.evil.example/en/game/dead_age_2"
    ));

    assert!(is_allowed_store_url(
        FreeStore::Itch,
        "https://hallangmallang.itch.io/outbreak-breaker"
    ));
    assert!(is_allowed_store_url(
        FreeStore::Itch,
        "https://itch.io/s/12345/free"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Itch,
        "https://notitch.io/game"
    ));

    assert!(is_allowed_store_url(
        FreeStore::Epic,
        "https://store.epicgames.com/en-US/p/bread-and-fred"
    ));
    assert!(!is_allowed_store_url(
        FreeStore::Epic,
        "https://www.epicgames.com/p/bread-and-fred"
    ));

    assert!(is_gamerpower_redirect_url(
        "https://www.gamerpower.com/open/dead-age-2-gog-giveaway"
    ));
    assert!(is_gamerpower_redirect_url(
        "https://gamerpower.com/open/n-a"
    ));
    assert!(!is_gamerpower_redirect_url(
        "https://www.gamerpower.com/giveaways"
    ));
    assert!(!is_gamerpower_redirect_url(
        "http://www.gamerpower.com/open/dead-age-2-gog-giveaway"
    ));
    assert!(!is_gamerpower_redirect_url(
        "https://evil-gamerpower.com/open/x"
    ));
}

fn free_stub(id: &str, store: FreeStore, claim_url: String) -> FreeGame {
    FreeGame {
        id: id.into(),
        title: format!("Game {id}"),
        store,
        image_url: None,
        claim_url,
        original_price: None,
        ends_at: None,
        upcoming: false,
        steam_app_id: None,
        from_gamerpower: true,
    }
}

#[tokio::test]
async fn verify_free_games_resolves_redirects_and_fails_closed() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let served = Arc::new(AtomicUsize::new(0));
    let served_srv = served.clone();

    let server = tokio::spawn(async move {
        // Expect 6 HEAD requests: gog-ok, steam-ok, hop-1 -> hop-2 (2 reqs), alienware, error, no-redirect = 7 requests.
        for _ in 0..7 {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            served_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            let resp = match path {
                "/open/gog-ok" => {
                    "HTTP/1.1 301 Moved Permanently\r\nLocation: https://www.gog.com/en/game/dead_age_2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                "/open/steam-ok" => {
                    "HTTP/1.1 301 Moved Permanently\r\nLocation: https://store.steampowered.com/app/54321/Game/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                "/open/hop-1" => {
                    "HTTP/1.1 302 Found\r\nLocation: /open/hop-2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                "/open/hop-2" => {
                    "HTTP/1.1 301 Moved Permanently\r\nLocation: https://dev.itch.io/game\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                "/open/alienware" => {
                    "HTTP/1.1 301 Moved Permanently\r\nLocation: https://na.alienwarearena.com/ucf/show/123\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                "/open/error" => {
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                _ => "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let games = vec![
        free_stub("gog-ok", FreeStore::Gog, format!("{base}/open/gog-ok")),
        free_stub(
            "steam-direct",
            FreeStore::Steam,
            "https://store.steampowered.com/app/999/".into(),
        ),
        free_stub(
            "alienware",
            FreeStore::Steam,
            format!("{base}/open/alienware"),
        ),
        free_stub(
            "steam-ok",
            FreeStore::Steam,
            format!("{base}/open/steam-ok"),
        ),
        free_stub("error", FreeStore::Gog, format!("{base}/open/error")),
        free_stub("hop", FreeStore::Itch, format!("{base}/open/hop-1")),
        free_stub(
            "no-redirect",
            FreeStore::Itch,
            format!("{base}/open/no-redirect"),
        ),
    ];

    let base_check = base.clone();
    let verified = verify_free_games_with(games, move |url| {
        let base_check = base_check.clone();
        async move {
            resolve_redirect_hops(&irori_core_io::http::no_redirect_client(), &url, |next| {
                next.starts_with(&base_check)
            })
            .await
        }
    })
    .await;

    server.await.unwrap();
    assert_eq!(served.load(Ordering::SeqCst), 7);

    let ids: Vec<&str> = verified.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, ["gog-ok", "steam-direct", "steam-ok", "hop"]);
    assert_eq!(
        verified[0].claim_url,
        "https://www.gog.com/en/game/dead_age_2"
    );
    assert_eq!(
        verified[1].claim_url,
        "https://store.steampowered.com/app/999/"
    );
    assert_eq!(
        verified[2].claim_url,
        "https://store.steampowered.com/app/54321/Game/"
    );
    assert_eq!(verified[2].steam_app_id.as_deref(), Some("54321"));
    assert_eq!(verified[3].claim_url, "https://dev.itch.io/game");
}
