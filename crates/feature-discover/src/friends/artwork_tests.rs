//! No live stores, URLs or user libraries are needed for these cases.
use super::*;
use crate::ui_tests::{draw, open_root_window, setup};
use gpui_kit::TestAppContext;
use irori_services::copies::Grouped;
use irori_ui::store_ports::steam::{FriendState, Friends, SteamFriend};
use std::time::{Duration, Instant};

fn game(runner: Runner, app: &str, title: &str) -> GameInfo {
    GameInfo {
        title: title.into(),
        runner: Some(runner),
        app_name: app.into(),
        art_background: Some(format!("hero-{app}")),
        ..Default::default()
    }
}

fn library(revision: u64, games: Vec<GameInfo>) -> LibrarySnapshot {
    LibrarySnapshot::new(
        revision,
        Grouped {
            entries: games.into_iter().map(Arc::new).collect(),
            ..Default::default()
        },
        Default::default(),
    )
}

fn key(title: &str, store: Source, app: AppId) -> Lookup {
    Lookup {
        title: title.into(),
        stores: vec![store],
        app,
    }
}

#[test]
fn friends_art_prefers_app_id_and_deduplicates_backup_files() {
    let mut app = AppId::default();
    for event in [Some(0), Some(51), None, Some(51)] {
        app.note(event);
    }
    assert_eq!(app, AppId::Steam(51));
    let mut renamed = game(Runner::Steam, "51", "Local override");
    renamed.art_wide = Some("banner".into());
    renamed.art_cover = Some("cover".into());
    renamed.art_square = Some("banner".into());
    let shelf = library(1, vec![game(Runner::Steam, "33", "Example"), renamed]);
    let user = UserData::default();
    let entries = local_art(&[key("Example", Source::Steam, app)], &shelf, &user);
    assert_eq!(
        entries[0].sources,
        vec![
            ("hero-51".into(), false),
            ("banner".into(), false),
            ("cover".into(), true)
        ]
    );
    app.note(Some(33));
    assert_eq!(app, AppId::Conflict);
    let conflict = key("Example", Source::Steam, app);
    assert!(conflict.remote(app, true).is_none());
    assert!(local_art(&[conflict], &shelf, &user)[0].sources.is_empty());
}

#[test]
fn friends_art_matches_visible_titles_without_mistaking_sequels_or_homonyms() {
    let mut hidden = game(Runner::Xbox, "3", "Hidden");
    hidden.store_hidden = true;
    let shelf = library(
        1,
        vec![
            game(Runner::Steam, "1", "A saga™"),
            game(Runner::Xbox, "2", "A Saga"),
            hidden,
            game(Runner::BattleNet, "4", "Another game"),
        ],
    );
    let requests = [
        key("A SAGA", Source::Xbox, AppId::Unknown),
        key("A Saga", Source::BattleNet, AppId::Unknown),
        key("A Saga 2", Source::Xbox, AppId::Unknown),
        key("Hidden", Source::Xbox, AppId::Unknown),
        key("Another Game", Source::BattleNet, AppId::Unknown),
    ];
    let results = local_art(&requests, &shelf, &UserData::default());
    assert_eq!(results[0].sources[0].0, "hero-2");
    assert!(results[1].sources.is_empty() && results[1].catalog.is_none());
    assert!(results[2].sources.is_empty());
    assert!(results[3].sources.is_empty());
    assert_eq!(results[4].sources[0].0, "hero-4");
}

#[test]
fn friends_art_only_accepts_an_unambiguous_catalog_id_and_respects_title_opt_in() {
    let title = key("Example", Source::Xbox, AppId::Unknown);
    assert!(title.remote(title.app, false).is_none());
    assert!(matches!(
        title.remote(title.app, true),
        Some(Catalog::Title(_))
    ));
    assert!(matches!(
        title.remote(AppId::Steam(12), false),
        Some(Catalog::Steam(12))
    ));
    let mut items = vec![wiki::SteamArtMatch::from_app(6, "Example II".into())];
    assert_eq!(unique_match(&title.title, &items), None);
    items.push(wiki::SteamArtMatch::from_app(10, "Example®".into()));
    assert_eq!(unique_match(&title.title, &items), Some(10));
    items.push(wiki::SteamArtMatch::from_app(11, "Example".into()));
    assert_eq!(unique_match(&title.title, &items), None);
}

#[gpui_kit::test]
fn friends_art_updates_in_place_after_library_changes_and_keeps_filter_clickable(
    cx: &mut TestAppContext,
) {
    setup(cx);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("art.jpg");
    image::RgbImage::from_pixel(320, 160, image::Rgb([14, 85, 197]))
        .save(&path)
        .unwrap();
    let (mut v, _) = open_root_window(cx, 1440., 960., |w, cx| {
        let mut view = FriendsDialog::new(None, None, None, Source::All, w, cx);
        view.page = true;
        view.show(
            Friends {
                read_at: None,
                list: vec![SteamFriend {
                    steamid: 89,
                    name: "Test".into(),
                    state: FriendState::Online,
                    playing: Some((42, "Exact title".into())),
                    avatar: String::new(),
                    profile: String::new(),
                    join: None,
                }],
            },
            cx,
        );
        view
    });
    draw(&mut v);
    let card = v.debug_bounds("friends-game-0").unwrap();
    assert!(v.debug_bounds("friends-art-0").is_none());
    let mut item = game(Runner::Steam, "42", "Renamed");
    item.art_background = Some(
        tmp.path()
            .join("unavailable.jpg")
            .to_string_lossy()
            .into_owned(),
    );
    item.art_cover = Some(path.to_string_lossy().into_owned());
    let replace = |v: &mut gpui_kit::VisualTestContext, snapshot: LibrarySnapshot| {
        v.update(|_, cx| {
            irori_ui::models(cx)
                .library
                .clone()
                .update(cx, |state, cx| {
                    state.snapshot = Arc::new(snapshot);
                    cx.notify();
                })
        });
    };
    replace(&mut v, library(100, vec![item]));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        draw(&mut v);
        if v.debug_bounds("friends-art-0").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "cover should replace broken hero"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(card, v.debug_bounds("friends-game-0").unwrap());
    v.simulate_click(card.center(), Default::default());
    draw(&mut v);
    assert!(v.debug_bounds("friend-89-hit").is_some());
    replace(&mut v, library(101, vec![]));
    draw(&mut v);
    assert!(v.debug_bounds("friends-art-0").is_none());
    assert_eq!(card, v.debug_bounds("friends-game-0").unwrap());
}
