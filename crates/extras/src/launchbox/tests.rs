use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_depot::test_server::{Resp, TestServer};

use super::*;

pub(super) fn archive(xml: &str) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        w.start_file("Platforms.xml", opts).unwrap();
        w.write_all(b"<LaunchBox />").unwrap();
        w.start_file(XML_NAME, opts).unwrap();
        w.write_all(xml.as_bytes()).unwrap();
        w.start_file(MAME_XML, opts).unwrap();
        w.write_all(mame::tests::FIXTURE.as_bytes()).unwrap();
        w.finish().unwrap();
    }
    buf.into_inner()
}

#[tokio::test]
async fn downloads_builds_and_asks_again_with_the_etag() {
    let body = archive(parse::tests::FIXTURE);
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let server = TestServer::start(move |req| {
        counted.fetch_add(1, Ordering::SeqCst);
        if req.header("If-None-Match") == Some("\"v1\"") {
            return Resp::status(304);
        }
        Resp {
            status: 200,
            headers: vec![
                ("ETag".into(), "\"v1\"".into()),
                ("Content-Type".into(), "application/x-zip-compressed".into()),
            ],
            body: body.clone(),
            ..Default::default()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("systems")).unwrap();
    std::fs::write(dir.path().join("systems/psx.json"), "{\"games\":[]}").unwrap();
    let index = Index::with_url(dir.path().to_path_buf(), server.url("/Metadata.zip"));
    let platforms = parse::tests::platforms();

    let done = index.refresh(&platforms, false).await.unwrap();
    assert_eq!(done, Refreshed::Updated { games: 2 });
    assert!(!dir.path().join("Metadata.zip").exists());
    assert!(!dir.path().join("systems/psx.json").exists());
    let names = index.mame_names().unwrap();
    assert_eq!(names["3countb"].name, "3 Count Bout");
    let state = index.state();
    assert!(state.has_index());
    assert!(state.physical_media);
    assert_eq!(state.etag.as_deref(), Some("\"v1\""));
    assert_eq!(state.systems, ["genesis", "nes"]);
    let nes = index.load("nes").unwrap();
    assert_eq!(nes.find("Super Mario Bros. 3").unwrap().boxes.len(), 3);
    assert!(index.load("psx").is_none());
    assert!(index.load("../state").is_none());

    assert_eq!(
        index.refresh(&platforms, false).await.unwrap(),
        Refreshed::NotDue
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        index.refresh(&platforms, true).await.unwrap(),
        Refreshed::Unchanged
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(index.load("nes"), Some(nes));
    assert!(index.size() > 0);

    let mut more = platforms.clone();
    more.insert("Sony Playstation".into(), "psx".into());
    assert!(
        index
            .state()
            .is_due(&table_key(&more), now() + RETRY_AFTER.as_secs())
    );

    index.remove().await.unwrap();
    assert_eq!(index.size(), 0);
    assert!(!index.state().has_index());
    assert!(index.load("nes").is_none());
    index.remove().await.unwrap();
}

#[tokio::test]
async fn a_failed_download_waits_before_trying_again() {
    let server = TestServer::start(|_| Resp::status(500));
    let dir = tempfile::tempdir().unwrap();
    let index = Index::with_url(dir.path().to_path_buf(), server.url("/Metadata.zip"));
    let platforms = parse::tests::platforms();
    let err = index.refresh(&platforms, false).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("could not be downloaded"),
        "{err:#}"
    );
    let state = index.state();
    assert!(!state.has_index());
    assert!(state.attempted_at > 0);
    assert_eq!(
        index.refresh(&platforms, false).await.unwrap(),
        Refreshed::NotDue
    );
    assert_eq!(server.requests().len(), 1);
    assert!(index.refresh(&platforms, true).await.is_err());
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn an_archive_without_the_game_list_is_refused() {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        w.start_file("Other.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"<x/>").unwrap();
        w.finish().unwrap();
    }
    let body = buf.into_inner();
    let server = TestServer::start(move |_| Resp {
        status: 200,
        body: body.clone(),
        ..Default::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let index = Index::with_url(dir.path().to_path_buf(), server.url("/Metadata.zip"));
    let err = index
        .refresh(&parse::tests::platforms(), true)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("no game list"), "{err:#}");
    assert!(!dir.path().join("Metadata.zip").exists());
    assert!(!index.state().has_index());
}

#[test]
fn due_after_a_week_or_a_new_table() {
    let state = IndexState {
        updated_at: 1_000,
        attempted_at: 1_000,
        table: "t".into(),
        ..Default::default()
    };
    assert!(!state.is_due("t", 1_000 + 3600));
    assert!(state.is_due("t", 1_000 + REFRESH_AFTER.as_secs()));
    assert!(!state.is_due("u", 1_000 + 3600));
    assert!(state.is_due("u", 1_000 + RETRY_AFTER.as_secs()));
    assert!(IndexState::default().is_due("t", 1));
}

#[test]
fn box_urls_point_at_launchboxs_image_server() {
    let art = BoxArt {
        file: "a-b.png".into(),
        region: None,
        reconstructed: false,
    };
    assert_eq!(art.url(), "https://images.launchbox-app.com/a-b.png");
}

#[tokio::test]
async fn layer2_details_sqlite_stores_metadata_art_and_fills_extra() {
    let xml = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <Game>
    <Name>Super Metroid</Name>
    <Overview>Samus returns to Zebes.</Overview>
    <ReleaseDate>1994-03-19T00:00:00-05:00</ReleaseDate>
    <Developer>Nintendo R&amp;D1</Developer>
    <Publisher>Nintendo</Publisher>
    <Series>Metroid</Series>
    <Genres>Action; Platform; Adventure</Genres>
    <CommunityRating>4.75</CommunityRating>
    <Cooperative>false</Cooperative>
    <MaxPlayers>1</MaxPlayers>
    <DatabaseID>99</DatabaseID>
    <Platform>Super Nintendo Entertainment System</Platform>
  </Game>
  <GameImage>
    <DatabaseID>99</DatabaseID>
    <FileName>box-us.jpg</FileName>
    <Type>Box - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>99</DatabaseID>
    <FileName>logo-clear.png</FileName>
    <Type>Clear Logo</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>99</DatabaseID>
    <FileName>fanart-bg.jpg</FileName>
    <Type>Fanart - Background</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>99</DatabaseID>
    <FileName>shot-1.png</FileName>
    <Type>Screenshot - Gameplay</Type>
  </GameImage>
</LaunchBox>"#;
    let body = archive(xml);
    let server = TestServer::start(move |_| Resp {
        status: 200,
        body: body.clone(),
        ..Default::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let index = Index::with_url(dir.path().to_path_buf(), server.url("/Metadata.zip"));
    let platforms: HashMap<String, String> = [(
        "Super Nintendo Entertainment System".to_string(),
        "snes".to_string(),
    )]
    .into_iter()
    .collect();

    let refreshed = index.refresh(&platforms, true).await.unwrap();
    assert_eq!(refreshed, Refreshed::Updated { games: 1 });

    let snes = index.load("snes").unwrap();
    let game = snes.find("Super Metroid").unwrap();
    assert_eq!(
        game.logo_url().as_deref(),
        Some("https://images.launchbox-app.com/logo-clear.png")
    );
    assert_eq!(
        game.fanart_url().as_deref(),
        Some("https://images.launchbox-app.com/fanart-bg.jpg")
    );

    let det = index.details(99).unwrap();
    assert_eq!(det.overview.as_deref(), Some("Samus returns to Zebes."));
    assert_eq!(det.release_date.as_deref(), Some("1994-03-19"));
    assert_eq!(det.developer.as_deref(), Some("Nintendo R&D1"));
    assert_eq!(det.publisher.as_deref(), Some("Nintendo"));
    assert_eq!(det.series.as_deref(), Some("Metroid"));
    assert_eq!(det.genres, ["Action", "Platform", "Adventure"]);
    assert_eq!(det.game_modes, [irori_core::GameMode::Single]);
    assert_eq!(det.rating, Some(95));
    assert_eq!(det.screenshots, ["shot-1.png"]);

    let mut extra = irori_core::ExtraInfo::default();
    assert!(fill_extra(&mut extra, &det));
    assert_eq!(
        extra.description.as_deref(),
        Some("Samus returns to Zebes.")
    );
    assert_eq!(extra.developers, ["Nintendo R&D1"]);
    assert_eq!(extra.publishers, ["Nintendo"]);
    assert_eq!(extra.series.as_deref(), Some("Metroid"));
    assert_eq!(extra.score.as_ref().map(|s| s.score), Some(95));
    assert_eq!(
        extra.screenshots,
        ["https://images.launchbox-app.com/shot-1.png"]
    );
    assert_eq!(extra.details_from.as_deref(), Some("LaunchBox"));

    index.remove().await.unwrap();
    assert!(index.details(99).is_none());
}

#[tokio::test]
async fn physical_media_parses_by_platform_and_forced_refresh_upgrades_legacy_index() {
    let xml = r#"<?xml version="1.0" standalone="yes"?>
<LaunchBox>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>early-cart.png</FileName>
    <Type>Cart - Front</Type>
    <Region>Europe</Region>
  </GameImage>
  <Game>
    <Name>Super Metroid</Name>
    <DatabaseID>10</DatabaseID>
    <Platform>Super Nintendo Entertainment System</Platform>
  </Game>
  <Game>
    <Name>Metal Gear Solid</Name>
    <DatabaseID>20</DatabaseID>
    <Platform>Sony Playstation</Platform>
  </Game>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>snes-box.jpg</FileName>
    <Type>Box - Front</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cart-us.png</FileName>
    <Type>Cart - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cart-3d.webp</FileName>
    <Type>Cart - 3D</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cart-fanart.png</FileName>
    <Type>Fanart - Cart - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>cart-opaque.jpg</FileName>
    <Type>Cart - Front</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>../escape.png</FileName>
    <Type>Cart - Front</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>10</DatabaseID>
    <FileName>wrong-disc.png</FileName>
    <Type>Disc</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>psx-box.jpg</FileName>
    <Type>Box - Front</Type>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>psx-disc-us.png</FileName>
    <Type>Disc</Type>
    <Region>North America</Region>
  </GameImage>
  <GameImage>
    <DatabaseID>20</DatabaseID>
    <FileName>wrong-cart.png</FileName>
    <Type>Cart - Front</Type>
  </GameImage>
</LaunchBox>"#;
    let body = archive(xml);
    let server = TestServer::start(move |req| {
        if req.header("If-None-Match") == Some("\"v1\"") {
            return Resp::status(304);
        }
        Resp {
            status: 200,
            headers: vec![("ETag".into(), "\"v1\"".into())],
            body: body.clone(),
            ..Default::default()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let platforms: HashMap<String, String> = [
        ("Super Nintendo Entertainment System".into(), "snes".into()),
        ("Sony Playstation".into(), "psx".into()),
    ]
    .into_iter()
    .collect();
    // Simulate a legacy FORMAT=3 index built before physical_media existed.
    let legacy = IndexState {
        updated_at: now(),
        attempted_at: now(),
        etag: Some("\"v1\"".into()),
        table: table_key(&platforms),
        physical_media: false,
        ..Default::default()
    };
    json_store::write(&dir.path().join("state.json"), &legacy).unwrap();

    let index = Index::with_url(dir.path().to_path_buf(), server.url("/Metadata.zip"));
    // Non-forced check stays NotDue (zero unsolicited redownload).
    assert_eq!(
        index.refresh(&platforms, false).await.unwrap(),
        Refreshed::NotDue
    );
    // Explicit forced Update bypasses ETag 304 when physical_media is false.
    assert_eq!(
        index.refresh(&platforms, true).await.unwrap(),
        Refreshed::Updated { games: 2 }
    );
    assert!(index.state().physical_media);

    let snes = index.load("snes").unwrap();
    let sm = snes.find("Super Metroid").unwrap();
    let ranked_us = rank_physical(&sm.media, &["USA".into()]);
    assert_eq!(
        ranked_us,
        [
            "https://images.launchbox-app.com/cart-us.png",
            "https://images.launchbox-app.com/cart-3d.webp",
            "https://images.launchbox-app.com/cart-fanart.png",
            "https://images.launchbox-app.com/early-cart.png",
        ]
    );
    let ranked_eu = rank_physical(&sm.media, &["Europe".into()]);
    assert_eq!(
        ranked_eu[0],
        "https://images.launchbox-app.com/early-cart.png"
    );

    let psx = index.load("psx").unwrap();
    let mgs = psx.find("Metal Gear Solid").unwrap();
    assert_eq!(
        rank_physical(&mgs.media, &["USA".into()]),
        ["https://images.launchbox-app.com/psx-disc-us.png"]
    );
}
