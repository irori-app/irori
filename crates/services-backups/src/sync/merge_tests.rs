use super::*;
use irori_core::game::PlaytimeRecord;
use irori_services::play_status::PlayStatus;
use irori_services::userdata::record_seconds;

/// Minutes, as milliseconds after a fixed start.
fn t(minutes: i64) -> Millis {
    1_790_000_000_000 + minutes * 60_000
}

fn rfc(ms: Millis) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap()
        .to_rfc3339()
}

fn session(game: &str, started: Millis, seconds: u64) -> Session {
    Session {
        game: game.into(),
        started: rfc(started),
        seconds,
        crashed: false,
        exit_code: None,
    }
}

/// One computer, with what it keeps between syncs.
struct Device {
    id: &'static str,
    data: UserData,
    sessions: Vec<Session>,
    registers: Registers,
    known: BTreeSet<String>,
    clock: Millis,
    synced: Option<Millis>,
    published: Shared,
    /// How far this computer's clock is off, in milliseconds.
    skew: Millis,
    scope: Scope,
}

impl Device {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            data: UserData::default(),
            sessions: Vec::new(),
            registers: Registers::default(),
            known: BTreeSet::new(),
            clock: 0,
            synced: None,
            published: Shared::default(),
            skew: 0,
            scope: Scope::Everything,
        }
    }

    /// What the periodic tick does between syncs: note changes as they
    /// happen, even with the sync folder out of reach.
    fn tick(&mut self, now: Millis) {
        let dating = Dating::for_now(self.synced, now + self.skew, self.clock);
        record(
            &mut self.registers,
            &self.data,
            &self.known,
            self.id,
            dating,
        );
        self.clock = self.clock.max(self.registers.newest());
    }

    fn sync(&mut self, now: Millis, others: &[&Device]) -> Merged {
        let incoming: Vec<Shared> = others
            .iter()
            .map(|d| self.scope.filter(&d.published))
            .collect();
        let remotes: Vec<&Shared> = incoming.iter().collect();
        let merged = merge(
            Local {
                device: self.id,
                data: &self.data,
                sessions: &self.sessions,
                registers: &self.registers,
                known_playtime: &self.known,
                now: now + self.skew,
                clock: self.clock,
                synced: self.synced,
            },
            &remotes,
        );
        self.data = merged.data.clone();
        self.sessions = merged.sessions.clone();
        self.registers = merged.registers.clone();
        self.known = self.data.playtime.keys().cloned().collect();
        self.clock = merged.clock;
        self.synced = Some(merged.clock);
        self.published = self.scope.filter(&Shared {
            registers: merged.registers.clone(),
            playtime: merged.playtime.clone(),
            sessions: merged.sessions.clone(),
            status_history: merged.data.status_history.clone(),
        });
        merged
    }

    fn play(&mut self, game: &str, started: Millis, seconds: u64) {
        self.sessions.push(session(game, started, seconds));
        let r = self.data.playtime.entry(game.into()).or_default();
        let total = r.extra_seconds + seconds;
        r.total_minutes += total / 60;
        r.extra_seconds = total % 60;
        r.last_played = Some(rfc(started));
        r.first_played.get_or_insert(rfc(started));
    }

    fn seconds(&self, game: &str) -> u64 {
        self.data.playtime.get(game).map_or(0, record_seconds)
    }

    fn status(&self, game: &str) -> Option<PlayStatus> {
        self.data.play_status(game)
    }
}

/// Sync `a` then `b` then `a` again, so both have everything.
fn round(a: &mut Device, b: &mut Device, now: Millis) {
    a.sync(now, &[b]);
    b.sync(now + 1, &[a]);
    a.sync(now + 2, &[b]);
}

fn status(s: PlayStatus, since: Millis) -> PlayStatusRecord {
    PlayStatusRecord {
        status: s,
        since: rfc(since),
    }
}

#[test]
fn first_sync_keeps_everything_both_devices_had() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.favourites.insert("gog:1".into());
    a.data.ratings.insert("gog:1".into(), 4);
    a.data
        .categories
        .insert("RPG".into(), ["gog:1".to_string()].into());
    b.data.favourites.insert("gog:2".into());
    b.data
        .categories
        .insert("RPG".into(), ["gog:2".to_string()].into());
    b.data.backlog_goals.insert(2026, 12);
    // Both set a status before syncing; the later one is kept.
    a.data
        .play_status
        .insert("gog:3".into(), status(PlayStatus::Playing, t(-100)));
    b.data
        .play_status
        .insert("gog:3".into(), status(PlayStatus::Beaten, t(-50)));

    round(&mut a, &mut b, t(0));
    for d in [&a, &b] {
        assert_eq!(
            d.data.favourites,
            ["gog:1", "gog:2"].map(String::from).into()
        );
        assert_eq!(d.data.ratings["gog:1"], 4);
        assert_eq!(d.data.categories["RPG"].len(), 2);
        assert_eq!(d.data.backlog_goals[&2026], 12);
        assert_eq!(d.status("gog:3"), Some(PlayStatus::Beaten));
    }
}

#[test]
fn edits_to_different_games_both_arrive() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    round(&mut a, &mut b, t(0));

    a.data.ratings.insert("gog:1".into(), 5);
    a.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::Beaten, t(10)));
    a.tick(t(10));
    b.data.favourites.insert("gog:2".into());
    b.data.hidden.insert("gog:3".into());
    b.tick(t(11));

    let merged = a.sync(t(20), &[&b]);
    assert!(merged.conflicts.is_empty());
    let merged = b.sync(t(21), &[&a]);
    assert!(merged.conflicts.is_empty());
    a.sync(t(22), &[&b]);
    for d in [&a, &b] {
        assert_eq!(d.data.ratings["gog:1"], 5);
        assert_eq!(d.status("gog:1"), Some(PlayStatus::Beaten));
        assert!(d.data.favourites.contains("gog:2"));
        assert!(d.data.hidden.contains("gog:3"));
    }
}

#[test]
fn the_later_edit_of_the_same_value_wins_and_the_other_side_hears_of_it() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.ratings.insert("gog:1".into(), 3);
    round(&mut a, &mut b, t(0));

    a.data.ratings.insert("gog:1".into(), 5);
    a.tick(t(10));
    b.data.ratings.insert("gog:1".into(), 2);
    b.tick(t(12));

    // a syncs first, but b's change was made later.
    let at_a = a.sync(t(20), &[&b]);
    assert!(at_a.conflicts.is_empty(), "b hasn't published yet");
    let at_b = b.sync(t(21), &[&a]);
    assert!(at_b.conflicts.is_empty(), "b's edit is the later one");
    let at_a = a.sync(t(22), &[&b]);
    assert_eq!(
        at_a.conflicts,
        [Conflict {
            field: ConflictField::Rating,
            subject: "gog:1".into(),
            category: None,
            kept_from: "b".into(),
            kept_at: t(12),
        }]
    );
    assert_eq!(a.data.ratings["gog:1"], 2);
    assert_eq!(b.data.ratings["gog:1"], 2);

    // Settled: nothing changes and no conflict is reported again.
    let again = a.sync(t(30), &[&b]);
    assert_eq!(again.changed, 0);
    assert!(again.conflicts.is_empty());
}

#[test]
fn a_change_made_after_seeing_another_wins_despite_a_slow_clock() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // a's clock runs an hour fast.
    a.skew = 60 * 60_000;
    round(&mut a, &mut b, t(0));

    a.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::Playing, t(70)));
    a.tick(t(10));
    a.sync(t(11), &[&b]);
    b.sync(t(12), &[&a]);
    assert_eq!(b.status("gog:1"), Some(PlayStatus::Playing));

    // Twenty minutes later by the real clock, b finishes the game. Its
    // clock says it is still earlier than a's change.
    b.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::Beaten, t(30)));
    b.tick(t(30));
    b.sync(t(31), &[&a]);
    let merged = a.sync(t(32), &[&b]);
    assert!(merged.conflicts.is_empty());
    assert_eq!(a.status("gog:1"), Some(PlayStatus::Beaten));
    assert_eq!(b.status("gog:1"), Some(PlayStatus::Beaten));
}

#[test]
fn removals_reach_other_devices_and_stay_removed() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.favourites.insert("gog:1".into());
    a.data.ratings.insert("gog:1".into(), 4);
    a.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::PlanToPlay, t(-5)));
    a.data
        .categories
        .insert("Couch".into(), ["gog:1".to_string()].into());
    a.data.backlog_goals.insert(2026, 10);
    round(&mut a, &mut b, t(0));
    assert!(b.data.favourites.contains("gog:1"));

    b.data.favourites.remove("gog:1");
    b.data.ratings.remove("gog:1");
    b.data.play_status.remove("gog:1");
    b.data.categories.remove("Couch");
    b.data.backlog_goals.remove(&2026);
    b.tick(t(10));
    round(&mut b, &mut a, t(20));
    // And again, so nothing comes back from an older copy.
    round(&mut a, &mut b, t(30));
    for d in [&a, &b] {
        assert!(d.data.favourites.is_empty());
        assert!(d.data.ratings.is_empty());
        assert!(d.data.play_status.is_empty());
        assert!(d.data.categories.is_empty());
        assert!(d.data.backlog_goals.is_empty());
    }
}

#[test]
fn a_category_deleted_on_one_device_survives_for_a_game_added_later() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data
        .categories
        .insert("Couch".into(), ["gog:1".to_string()].into());
    round(&mut a, &mut b, t(0));

    a.data.categories.remove("Couch");
    a.tick(t(10));
    b.data
        .categories
        .get_mut("Couch")
        .unwrap()
        .insert("gog:2".into());
    b.tick(t(15));
    round(&mut a, &mut b, t(20));
    round(&mut a, &mut b, t(30));
    for d in [&a, &b] {
        assert_eq!(
            d.data.categories["Couch"],
            ["gog:2".to_string()].into(),
            "{}",
            d.id
        );
    }
}

#[test]
fn renaming_a_category_moves_its_games() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data
        .categories
        .insert("Rpg".into(), ["gog:1".to_string(), "gog:2".into()].into());
    round(&mut a, &mut b, t(0));
    let games = a.data.categories.remove("Rpg").unwrap();
    a.data.categories.insert("RPG".into(), games);
    a.tick(t(5));
    round(&mut a, &mut b, t(10));
    assert_eq!(b.data.categories.keys().collect::<Vec<_>>(), ["RPG"]);
    assert_eq!(b.data.categories["RPG"].len(), 2);
}

#[test]
fn data_of_games_one_device_doesnt_have_is_kept() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // A game a no longer owns (or deleted) still has b's notes on it.
    b.data.ratings.insert("legendary:Gone".into(), 5);
    b.play("legendary:Gone", t(-30), 1200);
    round(&mut a, &mut b, t(0));
    round(&mut a, &mut b, t(10));
    for d in [&a, &b] {
        assert_eq!(d.data.ratings["legendary:Gone"], 5);
        assert_eq!(d.seconds("legendary:Gone"), 1200);
    }
}

#[test]
fn playtime_counts_every_session_once() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // Both start from the same restored backup: one session, 10 minutes.
    for d in [&mut a, &mut b] {
        d.play("gog:1", t(-100), 600);
    }
    round(&mut a, &mut b, t(0));
    assert_eq!(a.seconds("gog:1"), 600);
    assert_eq!(b.seconds("gog:1"), 600);

    // The desktop plays an hour, the Deck half an hour.
    a.play("gog:1", t(10), 3600);
    b.play("gog:1", t(20), 1800);
    for minute in [100, 200, 300] {
        round(&mut a, &mut b, t(minute));
    }
    for d in [&a, &b] {
        assert_eq!(d.seconds("gog:1"), 600 + 3600 + 1800, "{}", d.id);
        assert_eq!(d.sessions.len(), 3);
        let r = &d.data.playtime["gog:1"];
        assert_eq!(parse_millis(r.last_played.as_deref().unwrap()), Some(t(20)));
        assert_eq!(
            parse_millis(r.first_played.as_deref().unwrap()),
            Some(t(-100))
        );
    }
}

#[test]
fn store_totals_and_imports_count_once_beside_sessions() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // a imported 10 hours from Heroic, without sessions.
    a.data.playtime.insert(
        "legendary:Fowl".into(),
        PlaytimeRecord {
            total_minutes: 600,
            ..Default::default()
        },
    );
    b.play("legendary:Fowl", t(5), 1800);
    round(&mut a, &mut b, t(10));
    assert_eq!(a.seconds("legendary:Fowl"), 600 * 60 + 1800);
    assert_eq!(b.seconds("legendary:Fowl"), 600 * 60 + 1800);

    // The store then reports a total covering the Deck's session too: it
    // is taken as is, not added to.
    b.data
        .playtime
        .get_mut("legendary:Fowl")
        .unwrap()
        .total_minutes = 640;
    b.tick(t(20));
    round(&mut a, &mut b, t(30));
    round(&mut a, &mut b, t(40));
    assert_eq!(a.seconds("legendary:Fowl"), 640 * 60);
    assert_eq!(b.seconds("legendary:Fowl"), 640 * 60);
}

#[test]
fn an_edited_playtime_counts_once_on_every_computer() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // Both played; then a's user says the game was played for 10 hours.
    a.play("gog:1", t(0), 3600);
    b.play("gog:1", t(5), 1800);
    round(&mut a, &mut b, t(10));
    assert_eq!(a.seconds("gog:1"), 5400);
    a.data.set_playtime("gog:1", Some(36_000));
    a.tick(t(20));
    assert_eq!(a.seconds("gog:1"), 36_000);
    round(&mut a, &mut b, t(30));
    round(&mut a, &mut b, t(40));
    for d in [&a, &b] {
        assert_eq!(d.seconds("gog:1"), 36_000, "{} keeps the edit once", d.id);
    }

    // Sessions after the edit add to it, wherever they are played.
    b.play("gog:1", t(50), 600);
    round(&mut a, &mut b, t(60));
    round(&mut a, &mut b, t(70));
    for d in [&a, &b] {
        assert_eq!(d.seconds("gog:1"), 36_600);
    }

    // Setting less than was counted works too, and so does undoing it.
    b.data.set_playtime("gog:1", Some(1200));
    b.tick(t(80));
    round(&mut a, &mut b, t(90));
    for d in [&a, &b] {
        assert_eq!(d.seconds("gog:1"), 1200);
    }
    a.data.set_playtime("gog:1", None);
    a.tick(t(100));
    round(&mut a, &mut b, t(110));
    for d in [&a, &b] {
        assert_eq!(d.seconds("gog:1"), 3600 + 1800 + 600);
        assert!(d.data.playtime_adjust.is_empty());
    }
}

#[test]
fn removed_playtime_stays_removed_until_the_game_is_played_again() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    for d in [&mut a, &mut b] {
        d.data.playtime.insert(
            "legendary:Dlc".into(),
            PlaytimeRecord {
                total_minutes: 30,
                ..Default::default()
            },
        );
    }
    round(&mut a, &mut b, t(0));
    // a's store says this was a DLC's time and drops it.
    a.data.playtime.remove("legendary:Dlc");
    a.tick(t(5));
    round(&mut a, &mut b, t(10));
    round(&mut a, &mut b, t(20));
    assert!(!a.data.playtime.contains_key("legendary:Dlc"));
    assert!(!b.data.playtime.contains_key("legendary:Dlc"));

    b.play("legendary:Dlc", t(30), 120);
    b.tick(t(30));
    round(&mut b, &mut a, t(40));
    assert_eq!(a.seconds("legendary:Dlc"), 120);
    assert_eq!(b.seconds("legendary:Dlc"), 120);
}

#[test]
fn custom_art_from_files_stays_on_its_computer() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "gog:1".into(),
        GameOverrides {
            title: Some("Mine".into()),
            art_cover: Some("file:///home/me/cover.png".into()),
            art_background: Some("https://example.com/bg.jpg".into()),
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    let at_b = &b.data.overrides["gog:1"];
    assert_eq!(at_b.title.as_deref(), Some("Mine"));
    assert_eq!(at_b.art_cover, None);
    assert_eq!(
        at_b.art_background.as_deref(),
        Some("https://example.com/bg.jpg")
    );
    assert_eq!(
        a.data.overrides["gog:1"].art_cover.as_deref(),
        Some("file:///home/me/cover.png")
    );

    // b renames it; a keeps its own cover file.
    b.data.overrides.get_mut("gog:1").unwrap().title = Some("Ours".into());
    b.tick(t(5));
    round(&mut b, &mut a, t(10));
    let at_a = &a.data.overrides["gog:1"];
    assert_eq!(at_a.title.as_deref(), Some("Ours"));
    assert_eq!(at_a.art_cover.as_deref(), Some("file:///home/me/cover.png"));
}

#[test]
fn combined_and_separated_copies_travel_with_the_custom_title() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "gog:1".into(),
        GameOverrides {
            copy_of: Some("steam:620".into()),
            default_copy: true,
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    let at_b = &b.data.overrides["gog:1"];
    assert_eq!(at_b.copy_of.as_deref(), Some("steam:620"));
    assert!(at_b.default_copy);
    // b separates it again; a learns that it stands alone.
    let o = b.data.overrides.get_mut("gog:1").unwrap();
    o.copy_of = Some(String::new());
    o.default_copy = false;
    b.tick(t(5));
    round(&mut b, &mut a, t(10));
    assert_eq!(a.data.overrides["gog:1"].copy_of.as_deref(), Some(""));
    assert!(!a.data.overrides["gog:1"].default_copy);
}

#[test]
fn edited_details_travel_with_the_custom_title() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "gog:1".into(),
        GameOverrides {
            developer: Some("Supergiant Games".into()),
            genres: Some(vec!["Roguelike".into()]),
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    let at_b = &b.data.overrides["gog:1"];
    assert_eq!(at_b.developer.as_deref(), Some("Supergiant Games"));
    assert_eq!(at_b.genres, Some(vec!["Roguelike".to_string()]));
    // b gives the developer back to the store; a hears of it.
    b.data.overrides.get_mut("gog:1").unwrap().developer = None;
    b.tick(t(5));
    round(&mut b, &mut a, t(10));
    assert_eq!(a.data.overrides["gog:1"].developer, None);
    assert_eq!(
        a.data.overrides["gog:1"].genres,
        Some(vec!["Roguelike".to_string()])
    );
}

#[test]
fn field_rules_travel_and_their_removal_too() {
    use irori_services::field_rules::Field;
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data
        .field_rules
        .set(Field::Genre, "Role-playing (RPG)", Some("RPG"));
    a.data.field_rules.set(Field::Company, "Unknown", Some(""));
    round(&mut a, &mut b, t(0));
    assert_eq!(
        b.data.field_rules.rule(Field::Genre, "role-playing (rpg)"),
        Some("RPG")
    );
    assert_eq!(b.data.field_rules.rule(Field::Company, "Unknown"), Some(""));
    // b takes the genre rule back; a hears of it and keeps the other.
    b.data
        .field_rules
        .set(Field::Genre, "Role-playing (RPG)", None);
    b.tick(t(5));
    round(&mut b, &mut a, t(10));
    assert_eq!(
        a.data.field_rules.rule(Field::Genre, "Role-playing (RPG)"),
        None
    );
    assert_eq!(a.data.field_rules.rule(Field::Company, "unknown"), Some(""));
}

#[test]
fn game_modes_the_user_set_travel_with_the_custom_title() {
    use irori_core::GameMode;
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "steam:620".into(),
        GameOverrides {
            game_modes: Some(vec![GameMode::Coop, GameMode::Local]),
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    assert_eq!(
        b.data.overrides["steam:620"].game_modes,
        Some(vec![GameMode::Coop, GameMode::Local])
    );
    // "None of these" is a choice too, and wins when made later.
    b.data.overrides.get_mut("steam:620").unwrap().game_modes = Some(Vec::new());
    b.tick(t(5));
    round(&mut b, &mut a, t(10));
    assert_eq!(a.data.overrides["steam:620"].game_modes, Some(Vec::new()));
}

#[test]
fn links_travel_apart_from_the_custom_title() {
    use irori_core::GameLink;
    let wiki = GameLink::new("Wiki", "https://hades.fandom.com").unwrap();
    let mods = GameLink::new("", "https://www.nexusmods.com/hades").unwrap();
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "gog:1".into(),
        GameOverrides {
            title: Some("Hades".into()),
            links: vec![wiki.clone()],
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    assert_eq!(b.data.overrides["gog:1"].links, std::slice::from_ref(&wiki));

    // a renames the game while b adds a link, before either syncs: both stay.
    a.data.overrides.get_mut("gog:1").unwrap().title = Some("Hades (2020)".into());
    a.tick(t(5));
    b.data
        .overrides
        .get_mut("gog:1")
        .unwrap()
        .links
        .push(mods.clone());
    b.tick(t(6));
    round(&mut a, &mut b, t(10));
    round(&mut b, &mut a, t(11));
    for device in [&a, &b] {
        let o = &device.data.overrides["gog:1"];
        assert_eq!(o.title.as_deref(), Some("Hades (2020)"));
        assert_eq!(o.links, [wiki.clone(), mods.clone()]);
    }

    // Removing every link is a change that reaches the other computer, and
    // a game with only links keeps them.
    b.data.overrides.get_mut("gog:1").unwrap().links.clear();
    b.tick(t(20));
    round(&mut b, &mut a, t(21));
    assert!(a.data.overrides["gog:1"].links.is_empty());
    b.data.overrides.insert(
        "gog:2".into(),
        GameOverrides {
            links: vec![mods.clone()],
            ..Default::default()
        },
    );
    b.tick(t(30));
    round(&mut b, &mut a, t(31));
    assert_eq!(a.data.overrides["gog:2"].links, [mods]);
}

#[test]
fn a_category_change_lost_to_a_later_one_is_a_conflict() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data
        .categories
        .insert("Couch".into(), ["gog:1".to_string()].into());
    round(&mut a, &mut b, t(0));
    a.data.categories.get_mut("Couch").unwrap().remove("gog:1");
    a.tick(t(10));
    b.data.favourites.insert("gog:9".into());
    b.data
        .categories
        .get_mut("Couch")
        .unwrap()
        .insert("gog:1".into());
    // b removes and adds it back later: its "in Couch" is the newer edit.
    b.data.categories.get_mut("Couch").unwrap().remove("gog:1");
    b.tick(t(11));
    b.data
        .categories
        .get_mut("Couch")
        .unwrap()
        .insert("gog:1".into());
    b.tick(t(12));
    b.sync(t(13), &[&a]);
    let merged = a.sync(t(14), &[&b]);
    assert_eq!(merged.conflicts.len(), 1);
    assert_eq!(merged.conflicts[0].field, ConflictField::CategoryGame);
    assert_eq!(merged.conflicts[0].category.as_deref(), Some("Couch"));
    assert!(a.data.categories["Couch"].contains("gog:1"));
}

#[test]
fn sessions_written_with_other_offsets_are_the_same_session() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.play("gog:1", t(0), 60);
    let mut same = session("gog:1", t(0), 60);
    same.started = chrono::DateTime::from_timestamp_millis(t(0))
        .unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(2 * 3600).unwrap())
        .to_rfc3339();
    b.sessions.push(same);
    b.data.playtime.insert(
        "gog:1".into(),
        PlaytimeRecord {
            total_minutes: 1,
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(5));
    assert_eq!(a.sessions.len(), 1);
    assert_eq!(a.seconds("gog:1"), 60);
}

#[test]
fn three_devices_converge() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    let mut c = Device::new("c");
    a.data.favourites.insert("gog:1".into());
    b.play("gog:2", t(1), 300);
    c.data.ratings.insert("gog:2".into(), 3);
    c.play("gog:2", t(2), 60);
    for minute in [10, 20] {
        a.sync(t(minute), &[&b, &c]);
        b.sync(t(minute + 1), &[&a, &c]);
        c.sync(t(minute + 2), &[&a, &b]);
    }
    for d in [&a, &b, &c] {
        assert!(d.data.favourites.contains("gog:1"));
        assert_eq!(d.data.ratings["gog:2"], 3);
        assert_eq!(d.seconds("gog:2"), 360);
    }
}

#[test]
fn files_from_older_versions_read_with_defaults() {
    let shared: Shared =
        serde_json::from_str(r#"{"registers":{"favourites":{"gog:1":{"value":true,"at":5}}}}"#)
            .unwrap();
    assert_eq!(shared.registers.favourites["gog:1"].by, "");
    assert!(shared.sessions.is_empty());
    assert_eq!(shared.registers.newest(), 5);
}

fn smart(json: serde_json::Value) -> SmartCategory {
    serde_json::from_value(json).unwrap()
}

/// What `d` published, as another computer reads it from the sync folder.
fn through_file(d: &Device) -> Shared {
    serde_json::from_str(&serde_json::to_string(&d.published).unwrap()).unwrap()
}

#[test]
fn smart_categories_and_category_looks_travel_and_deletions_arrive() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    round(&mut a, &mut b, t(0));

    let short = smart(serde_json::json!({
        "name": "Short", "match": "all",
        "rules": [{"rule": "hltb", "maxHours": 10}], "leaveOut": []
    }));
    a.data.smart_categories.insert("s-1".into(), short.clone());
    a.data
        .smart_categories
        .get_mut("s-1")
        .unwrap()
        .extra
        .insert("collectionBanner".into(), "file:/local/banner.png".into());
    a.data.categories.insert("RPG".into(), BTreeSet::new());
    a.data.category_looks.insert(
        "RPG".into(),
        CategoryLook {
            pinned: true,
            colour: Some("blue".into()),
            ..Default::default()
        },
    );
    a.tick(t(10));
    round(&mut a, &mut b, t(20));
    assert_eq!(b.data.smart_categories["s-1"], short);
    assert!(b.data.category_looks["RPG"].pinned);

    // An edit made later wins; a deletion reaches the other computer.
    let mut renamed = short.clone();
    renamed.name = "Quick".into();
    b.data
        .smart_categories
        .insert("s-1".into(), renamed.clone());
    b.tick(t(30));
    round(&mut b, &mut a, t(40));
    renamed
        .extra
        .insert("collectionBanner".into(), "file:/local/banner.png".into());
    assert_eq!(a.data.smart_categories["s-1"], renamed);
    a.data.smart_categories.remove("s-1");
    a.data.categories.remove("RPG");
    a.data.category_looks.remove("RPG");
    a.tick(t(50));
    round(&mut a, &mut b, t(60));
    assert!(b.data.smart_categories.is_empty());
    assert!(b.data.category_looks.is_empty());
}

#[test]
fn a_computer_that_cant_read_a_smart_category_keeps_it_unchanged() {
    // `a` runs a newer Irori: one category has a rule and a field this
    // version doesn't know, another a shape it can't read at all.
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    round(&mut a, &mut b, t(0));
    let newer = serde_json::json!({
        "name": "Full moon", "match": "any",
        "rules": [{"rule": "moonPhase", "phase": "full"},
                  {"rule": "installed", "installed": true, "weight": 3}],
        "leaveOut": [], "icon": "moon"
    });
    let odd = serde_json::json!({"name": "Tree", "rules": {"and": []}});
    a.data
        .smart_categories
        .insert("s-new".into(), smart(newer.clone()));
    a.data
        .smart_categories
        .insert("s-odd".into(), smart(odd.clone()));
    a.tick(t(10));
    a.sync(t(11), &[&b]);
    let a_regs = a.registers.smart_categories.clone();

    // `b` reads it through the file, keeps it, and publishes it as `a` did.
    let from_a = through_file(&a);
    let mut from_a_device = Device::new("a");
    from_a_device.published = from_a;
    let merged = b.sync(t(20), &[&from_a_device]);
    assert!(merged.conflicts.is_empty());
    assert_eq!(
        serde_json::to_value(&b.data.smart_categories["s-new"]).unwrap(),
        newer
    );
    assert_eq!(
        serde_json::to_value(&b.data.smart_categories["s-odd"]).unwrap(),
        odd
    );
    // Nothing of it counts as changed here, now or on the next syncs.
    let mut regs = b.registers.clone();
    assert_eq!(
        record(&mut regs, &b.data, &b.known, "b", Dating::At(t(25))),
        0
    );
    for now in [t(30), t(40)] {
        b.tick(now);
        let merged = b.sync(now + 1, &[&from_a_device]);
        assert_eq!(merged.changed, 0);
    }
    for (id, reg) in &b.registers.smart_categories {
        assert_eq!(reg.by, "a", "{id} was stamped as an edit made on b");
        assert_eq!(reg.at, a_regs[id].at);
    }

    // Back on the computer that made them, both are as they were.
    let mut from_b_device = Device::new("b");
    from_b_device.published = through_file(&b);
    let merged = a.sync(t(50), &[&from_b_device]);
    assert!(merged.conflicts.is_empty());
    assert_eq!(
        serde_json::to_value(&a.data.smart_categories["s-new"]).unwrap(),
        newer
    );
    assert_eq!(
        serde_json::to_value(&a.data.smart_categories["s-odd"]).unwrap(),
        odd
    );
    assert_eq!(a.registers.smart_categories, a_regs);
}

#[test]
fn a_look_goes_with_its_category() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.categories.insert("RPG".into(), BTreeSet::new());
    a.data.category_looks.insert(
        "RPG".into(),
        CategoryLook {
            pinned: true,
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(0));
    assert!(b.data.category_looks["RPG"].pinned);
    // Deleted on `b`; the pin doesn't linger on either computer.
    b.data.categories.remove("RPG");
    b.tick(t(10));
    round(&mut b, &mut a, t(20));
    for d in [&a, &b] {
        assert!(d.data.categories.is_empty());
        assert!(d.data.category_looks.is_empty());
    }
}

#[test]
fn a_computer_that_only_sends_playtime_keeps_its_organisation_to_itself() {
    let mut desk = Device::new("desk");
    let mut deck = Device::new("deck");
    deck.scope = Scope::PlaytimeOnly;
    desk.data.favourites.insert("gog:1".into());
    desk.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::Beaten, t(0)));
    // The Deck's import marked everything "Plan to play", and it hides a
    // game: none of that should reach the desk.
    deck.data
        .play_status
        .insert("gog:1".into(), status(PlayStatus::PlanToPlay, t(5)));
    deck.data.hidden.insert("gog:2".into());
    desk.play("gog:1", t(10), 600);
    deck.play("gog:1", t(20), 300);
    deck.play("gog:2", t(30), 120);
    round(&mut desk, &mut deck, t(60));

    // The desk keeps its own organisation, and sees every session.
    assert!(desk.data.hidden.is_empty());
    assert_eq!(desk.status("gog:1"), Some(PlayStatus::Beaten));
    assert_eq!(desk.seconds("gog:1"), 900);
    assert_eq!(desk.seconds("gog:2"), 120);
    // The Deck keeps its own too, and its totals count the desk's play.
    assert!(deck.data.favourites.is_empty());
    assert_eq!(deck.status("gog:1"), Some(PlayStatus::PlanToPlay));
    assert!(deck.data.hidden.contains("gog:2"));
    assert_eq!(deck.seconds("gog:1"), 900);
    // Nothing of its organisation is in its file.
    assert!(deck.published.registers.hidden.is_empty());
    assert!(deck.published.registers.play_status.is_empty());
    assert_eq!(deck.published.sessions.len(), 3);

    // Later changes on either side stay where they were made.
    deck.data.favourites.insert("gog:2".into());
    desk.data.favourites.insert("gog:3".into());
    desk.tick(t(70));
    deck.tick(t(70));
    round(&mut desk, &mut deck, t(80));
    assert!(!desk.data.favourites.contains("gog:2"));
    assert!(!deck.data.favourites.contains("gog:3"));
}

fn write_note(d: &mut Device, game: &str, day: &str, id: &str, text: &str, at: Millis) {
    let day = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
    let note = irori_services::JournalEntry {
        id: id.into(),
        text: text.into(),
        ..Default::default()
    };
    irori_services::journal::put(&mut d.data.journal, game, day, note, &rfc(at));
}

fn note_texts(d: &Device, game: &str) -> Vec<String> {
    irori_services::journal::all(&d.data.journal)
        .into_iter()
        .filter(|(g, _, _)| *g == game)
        .map(|(_, _, n)| n.text.clone())
        .collect()
}

#[test]
fn journal_notes_of_one_day_from_two_computers_are_both_kept() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    // Written before sync was on: each keeps the time it was written.
    write_note(&mut a, "gog:1", "2026-11-02", "n-a", "From the desk", t(1));
    write_note(&mut b, "gog:1", "2026-11-02", "n-b", "From the couch", t(2));
    round(&mut a, &mut b, t(10));
    for d in [&a, &b] {
        let mut texts = note_texts(d, "gog:1");
        texts.sort();
        assert_eq!(texts, ["From the couch", "From the desk"]);
    }

    // The later edit of one note wins; a deleted note goes everywhere.
    write_note(&mut a, "gog:1", "2026-11-02", "n-b", "Couch, edited", t(20));
    a.tick(t(20));
    round(&mut a, &mut b, t(30));
    assert!(note_texts(&b, "gog:1").contains(&"Couch, edited".to_string()));
    irori_services::journal::remove(&mut b.data.journal, "gog:1", "n-a");
    b.tick(t(40));
    round(&mut b, &mut a, t(50));
    assert_eq!(note_texts(&a, "gog:1"), ["Couch, edited"]);
    assert_eq!(a.data.journal, b.data.journal);
}

#[test]
fn a_journal_note_edited_on_two_computers_at_once_is_a_conflict() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    write_note(&mut a, "gog:1", "2026-11-02", "n", "First", t(1));
    round(&mut a, &mut b, t(2));
    write_note(&mut a, "gog:1", "2026-11-02", "n", "Edited here", t(10));
    a.tick(t(10));
    write_note(&mut b, "gog:1", "2026-11-02", "n", "Edited there", t(11));
    b.tick(t(11));
    b.sync(t(12), &[&a]);
    let merged = a.sync(t(13), &[&b]);
    assert_eq!(note_texts(&a, "gog:1"), ["Edited there"]);
    assert_eq!(merged.conflicts.len(), 1);
    assert_eq!(merged.conflicts[0].field, ConflictField::Journal);
    assert_eq!(merged.conflicts[0].subject, "gog:1");
}

#[test]
fn status_changes_from_every_computer_are_kept_once() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    let change = |at: Millis, status| irori_services::StatusChange {
        at: rfc(at),
        status: Some(status),
    };
    a.data
        .status_history
        .insert("gog:1".into(), vec![change(t(1), PlayStatus::Beaten)]);
    b.data.status_history.insert(
        "gog:1".into(),
        vec![
            change(t(1), PlayStatus::Beaten),
            change(t(5), PlayStatus::Playing),
        ],
    );
    round(&mut a, &mut b, t(10));
    assert_eq!(a.data.status_history["gog:1"].len(), 2);
    assert_eq!(a.data.status_history, b.data.status_history);
    // A computer that only sends playtime neither sends nor takes them.
    let mut deck = Device::new("deck");
    deck.scope = Scope::PlaytimeOnly;
    deck.sync(t(20), &[&a]);
    assert!(deck.data.status_history.is_empty());
    assert!(deck.published.status_history.is_empty());
}

#[test]
fn where_i_left_off_travels_and_its_clearing_too() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.left_off.insert(
        "gog:1".into(),
        irori_services::LeftOff::new("Before the bridge", &rfc(t(1))).unwrap(),
    );
    round(&mut a, &mut b, t(10));
    assert_eq!(b.data.left_off["gog:1"].text, "Before the bridge");
    b.data.left_off.remove("gog:1");
    b.tick(t(20));
    round(&mut b, &mut a, t(30));
    assert!(a.data.left_off.is_empty());
}

#[test]
fn wide_art_web_url_syncs_while_local_path_stays_local() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.overrides.insert(
        "gog:1".into(),
        GameOverrides {
            art_wide: Some("https://cdn.example/wide.jpg".into()),
            ..Default::default()
        },
    );
    b.data.overrides.insert(
        "gog:2".into(),
        GameOverrides {
            art_wide: Some("/home/me/local-wide.png".into()),
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(10));
    assert_eq!(
        b.data.overrides["gog:1"].art_wide.as_deref(),
        Some("https://cdn.example/wide.jpg")
    );
    assert!(!a.data.overrides.contains_key("gog:2"));
    assert_eq!(
        b.data.overrides["gog:2"].art_wide.as_deref(),
        Some("/home/me/local-wide.png")
    );
}

#[test]
fn play_count_syncs_monotonically_and_with_playtime_only_scope() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    a.data.playtime.insert(
        "psn:PPSA01341_00".into(),
        PlaytimeRecord {
            total_minutes: 630,
            last_played: Some(rfc(t(10))),
            play_count: Some(14),
            ..Default::default()
        },
    );
    b.data.playtime.insert(
        "psn:PPSA01341_00".into(),
        PlaytimeRecord {
            total_minutes: 700,
            last_played: Some(rfc(t(20))),
            play_count: Some(19),
            ..Default::default()
        },
    );
    round(&mut a, &mut b, t(30));
    assert_eq!(a.data.playtime["psn:PPSA01341_00"].play_count, Some(19));
    assert_eq!(b.data.playtime["psn:PPSA01341_00"].play_count, Some(19));

    // PlaytimeOnly devices also receive and preserve play_count.
    let mut deck = Device::new("deck");
    deck.scope = Scope::PlaytimeOnly;
    deck.sync(t(40), &[&a]);
    assert_eq!(deck.data.playtime["psn:PPSA01341_00"].play_count, Some(19));

    // A later higher count on device a propagates back to b without conflicts.
    a.data
        .playtime
        .get_mut("psn:PPSA01341_00")
        .unwrap()
        .play_count = Some(25);
    a.tick(t(50));
    round(&mut a, &mut b, t(60));
    assert_eq!(b.data.playtime["psn:PPSA01341_00"].play_count, Some(25));
}

#[test]
fn removed_store_games_and_their_restore_reach_other_devices() {
    let mut a = Device::new("a");
    let mut b = Device::new("b");
    let removed = irori_services::RemovedGame {
        title: "Free Weekend".into(),
        removed_at: rfc(t(-5)),
    };
    a.data.removed.insert("steam:10".into(), removed.clone());
    round(&mut a, &mut b, t(0));
    assert_eq!(b.data.removed.get("steam:10"), Some(&removed));

    // Restored on the other computer: restored on both.
    b.data.removed.remove("steam:10");
    b.tick(t(10));
    round(&mut b, &mut a, t(20));
    round(&mut a, &mut b, t(30));
    assert!(a.data.removed.is_empty());
    assert!(b.data.removed.is_empty());
}

#[test]
fn a_playtime_only_device_neither_sends_nor_takes_removed_games() {
    let mut a = Device::new("a");
    let mut deck = Device::new("deck");
    deck.scope = Scope::PlaytimeOnly;
    a.data
        .removed
        .insert("gog:7".into(), irori_services::RemovedGame::default());
    deck.data
        .removed
        .insert("gog:8".into(), irori_services::RemovedGame::default());
    round(&mut a, &mut deck, t(0));
    assert!(!deck.data.removed.contains_key("gog:7"));
    assert!(!a.data.removed.contains_key("gog:8"));
}

#[test]
fn pack_slots_v1_backwards_compatible_and_camel_case_json_keys() {
    // Older v1 snapshot without any `pack_slots` field deserializes cleanly.
    let legacy_v1 = r#"{
        "registers": {
            "favourites": {},
            "hidden": {},
            "ratings": {},
            "play_status": {},
            "categories": {},
            "category_games": {},
            "overrides": {},
            "backlog_goals": {},
            "playtime_removed": {}
        },
        "playtime": {},
        "sessions": []
    }"#;
    let parsed: Shared = serde_json::from_str(legacy_v1).unwrap();
    assert!(parsed.registers.pack_slots.is_empty());

    // Empty pack_slots is omitted from serialized v1 payloads.
    let reserialized = serde_json::to_string(&parsed).unwrap();
    assert!(!reserialized.contains("pack_slots"));

    // SyncedPackSlots uses exact camelCase JSON keys matching PackSlotsPrefs.
    let slots = SyncedPackSlots {
        primary_pack: Some("community.ember-dusk".into()),
        desktop_pack: Some("community.nord-desk".into()),
        bigpicture_pack: Some("community.console-glow".into()),
        icon_pack: Some("community.crisp-icons".into()),
        glyph_pack: Some("community.ps5-glyphs".into()),
        sound_pack: Some("community.deck-clicks".into()),
    };
    let json_val = serde_json::to_value(&slots).unwrap();
    let obj = json_val.as_object().unwrap();
    for key in PACK_SLOT_KEYS {
        assert!(obj.contains_key(key), "missing camelCase key `{key}`");
    }
    let roundtrip: SyncedPackSlots = serde_json::from_value(json_val).unwrap();
    assert_eq!(roundtrip, slots);
}

#[test]
fn pack_slots_ignored_completely_under_playtime_only_scope() {
    let pc1_slots = SyncedPackSlots {
        primary_pack: Some("community.ember-dusk".into()),
        sound_pack: Some("community.deck-clicks".into()),
        ..Default::default()
    };
    let empty = Lww::new();
    let pc1 = merge_pack_slots(
        LocalPackSlots {
            device: "pc1",
            slots: &pc1_slots,
            registers: &empty,
            now: t(10),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::Everything,
        },
        &[],
    );
    assert_eq!(
        pc1.desired.primary_pack.as_deref(),
        Some("community.ember-dusk")
    );

    let shared = Shared {
        registers: Registers {
            pack_slots: pc1.registers.clone(),
            ..Default::default()
        },
        ..Default::default()
    };
    let filtered = Scope::PlaytimeOnly.filter(&shared);
    assert!(filtered.registers.pack_slots.is_empty());

    // PlaytimeOnly device neither records nor merges nor applies pack slots.
    let pc2_local = SyncedPackSlots {
        primary_pack: Some("community.local-choice".into()),
        ..Default::default()
    };
    let pc2_merged = merge_pack_slots(
        LocalPackSlots {
            device: "pc2",
            slots: &pc2_local,
            registers: &empty,
            now: t(20),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::PlaytimeOnly,
        },
        &[&pc1.registers],
    );
    assert!(pc2_merged.registers.is_empty());
    assert_eq!(pc2_merged.desired, SyncedPackSlots::default());

    let installed = BTreeSet::from(["community.ember-dusk".to_string()]);
    let applied =
        resolve_applied_pack_slots(&pc1.registers, &pc2_local, &installed, Scope::PlaytimeOnly);
    assert_eq!(applied.effective, pc2_local);
    assert!(applied.pending_downloads.is_empty());
    assert_eq!(applied.changed, 0);
}

#[test]
fn pack_slots_filter_local_packs_and_preserve_fallback_until_verified_download() {
    // PC 1 has a synced Hub pack and a purely local draft pack.
    let pc1_slots = SyncedPackSlots {
        primary_pack: Some("community.ember-dusk".into()),
        desktop_pack: Some("local.my-draft".into()),
        sound_pack: Some("community.deck-clicks".into()),
        ..Default::default()
    };
    let empty = Lww::new();
    let pc1 = merge_pack_slots(
        LocalPackSlots {
            device: "pc1",
            slots: &pc1_slots,
            registers: &empty,
            now: t(10),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::Everything,
        },
        &[],
    );
    // `local.*` MUST be filtered out of sync registers.
    assert!(!pc1.registers.contains_key("desktopPack"));
    assert_eq!(
        pc1.desired.primary_pack.as_deref(),
        Some("community.ember-dusk")
    );
    assert_eq!(pc1.desired.desktop_pack, None);
    assert_eq!(
        pc1.desired.sound_pack.as_deref(),
        Some("community.deck-clicks")
    );

    // PC 2 has `local.pc2-fallback` in primaryPack and `community.deck-clicks`
    // already installed, but NOT `community.ember-dusk` yet.
    let pc2_local = SyncedPackSlots {
        primary_pack: Some("local.pc2-fallback".into()),
        ..Default::default()
    };
    let pc2 = merge_pack_slots(
        LocalPackSlots {
            device: "pc2",
            slots: &pc2_local,
            registers: &empty,
            now: t(15),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::Everything,
        },
        &[&pc1.registers],
    );
    // PC 2's local.* fallback must NOT clobber PC 1's synced Hub pack register.
    assert_eq!(
        pc2.desired.primary_pack.as_deref(),
        Some("community.ember-dusk")
    );

    let mut pc2_installed = BTreeSet::from(["community.deck-clicks".to_string()]);
    let before_download = resolve_applied_pack_slots(
        &pc2.registers,
        &pc2_local,
        &pc2_installed,
        Scope::Everything,
    );
    // Local fallback preserved until `community.ember-dusk` is downloaded & verified.
    assert_eq!(
        before_download.effective.primary_pack.as_deref(),
        Some("local.pc2-fallback")
    );
    assert_eq!(
        before_download.effective.sound_pack.as_deref(),
        Some("community.deck-clicks")
    );
    assert_eq!(
        before_download.pending_downloads,
        vec![PendingPackDownload {
            slot: PackSlotKey::PrimaryPack,
            pack_id: "community.ember-dusk".into(),
        }]
    );

    // Once PC 2 goes online and downloads + verifies `community.ember-dusk`:
    pc2_installed.insert("community.ember-dusk".into());
    let after_download = resolve_applied_pack_slots(
        &pc2.registers,
        &before_download.effective,
        &pc2_installed,
        Scope::Everything,
    );
    assert_eq!(
        after_download.effective.primary_pack.as_deref(),
        Some("community.ember-dusk")
    );
    assert!(after_download.pending_downloads.is_empty());
}

#[test]
fn pack_slots_strictly_exclude_extension_js_bundles_grants_and_secrets() {
    for forbidden in [
        "bundle.js",
        "index.mjs",
        "worker.cjs",
        "extensions/community.store/index.js",
        "ext.community-store",
        "grants.json",
        "secrets.json",
        "community.ext/grants.json",
        "community.ext/secrets.json",
        "../secrets.json",
    ] {
        assert!(
            is_excluded_sync_artifact(forbidden),
            "expected `{forbidden}` to be flagged as excluded sync artifact"
        );
        assert!(
            !is_syncable_pack_id(forbidden),
            "expected `{forbidden}` to be rejected as syncable pack ID"
        );
    }

    // Attempt to record forbidden values locally: none may enter sync registers.
    let bad_local = SyncedPackSlots {
        primary_pack: Some("extensions/bad/index.js".into()),
        desktop_pack: Some("grants.json".into()),
        bigpicture_pack: Some("secrets.json".into()),
        icon_pack: Some("ext.store-adapter".into()),
        glyph_pack: Some("worker.mjs".into()),
        sound_pack: Some("local.draft".into()),
    };
    let empty = Lww::new();
    let local_merged = merge_pack_slots(
        LocalPackSlots {
            device: "pc1",
            slots: &bad_local,
            registers: &empty,
            now: t(10),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::Everything,
        },
        &[],
    );
    assert!(local_merged.registers.is_empty());

    // Hostile remote sync payload injecting JS bundles, grants.json, secrets.json,
    // and unauthorized slot keys must be stripped completely during merge.
    let mut hostile_remote: Lww<String, Option<String>> = Lww::new();
    for (slot, value) in [
        ("primaryPack", "bundle.js"),
        ("desktopPack", "grants.json"),
        ("bigpicturePack", "secrets.json"),
        ("iconPack", "local.injected"),
        ("extensions", "extensions/evil/index.js"),
        ("grants", "grants.json"),
        ("secrets", "secrets.json"),
    ] {
        hostile_remote.insert(
            slot.into(),
            Reg {
                value: Some(value.into()),
                at: t(99),
                by: "evil".into(),
                over: 0,
            },
        );
    }
    let default_slots = SyncedPackSlots::default();
    let clean = merge_pack_slots(
        LocalPackSlots {
            device: "pc2",
            slots: &default_slots,
            registers: &empty,
            now: t(20),
            clock: 0,
            synced: Some(t(5)),
            scope: Scope::Everything,
        },
        &[&hostile_remote],
    );
    assert!(clean.registers.is_empty());
    assert_eq!(clean.desired, SyncedPackSlots::default());
}
