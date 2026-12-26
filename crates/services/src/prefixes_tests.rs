use super::*;

fn id(app: &str) -> GameId {
    GameId::new(Runner::Gog, app)
}

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

fn sources() -> Sources {
    Sources {
        found: vec![
            p("/p/Hades"),
            p("/p/Old"),
            p("/p/Battle.net"),
            p("/p/notes"),
        ],
        installed: vec![
            (
                id("hades"),
                "Hades".into(),
                p("/p/Hades"),
                Some(p("/g/Hades")),
            ),
            (
                id("hades2"),
                "Hades II".into(),
                p("/p/Hades"),
                Some(p("/g/Hades II")),
            ),
            (
                GameId::new(Runner::Launchers, "battlenet:wow"),
                "World of Warcraft".into(),
                p("/p/Battle.net"),
                Some(p("/p/Battle.net/drive_c/Program Files/WoW")),
            ),
            (id("own"), "Own".into(), p("/elsewhere/own"), None),
        ],
        former: vec![
            ("Old Game".into(), p("/p/Old")),
            ("Hades".into(), p("/p/Hades")),
        ],
        default: Some(p("/p/Default")),
        launchers: vec![p("/p/Battle.net"), p("/t/wine/bin/wine")],
    }
}

fn exists(path: &Path) -> bool {
    // Folders that aren't prefixes (notes) and Wine programs aren't listed.
    !path.ends_with("notes") && !path.starts_with("/t")
}

#[test]
fn lists_each_prefix_once_with_the_installed_games_using_it() {
    let list = entries(sources(), exists);
    let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
    assert_eq!(names, ["Battle.net", "Default", "Hades", "Old", "own"]);
    let hades = &list[2];
    let titles: Vec<&str> = hades.games.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(titles, ["Hades", "Hades II"]);
    // Installed now, so not a former user.
    assert!(hades.former.is_empty());
    assert!(!hades.unused());
}

#[test]
fn a_prefix_only_uninstalled_games_used_is_unused() {
    let list = entries(sources(), exists);
    let old = list.iter().find(|e| e.name() == "Old").unwrap();
    assert!(old.games.is_empty());
    assert_eq!(old.former, ["Old Game"]);
    assert!(old.unused());
}

#[test]
fn launchers_and_the_default_are_marked_and_count_as_used() {
    let list = entries(sources(), exists);
    let battle = list.iter().find(|e| e.name() == "Battle.net").unwrap();
    assert!(battle.is_launcher && !battle.unused());
    assert_eq!(battle.games.len(), 1, "its game lives inside it");
    let default = list.iter().find(|e| e.name() == "Default").unwrap();
    assert!(default.is_default && default.games.is_empty() && !default.unused());
}

#[test]
fn games_outside_wine_use_no_prefix() {
    assert!(!uses_prefix(Runner::Steam, InstallPlatform::Windows, false));
    assert!(!uses_prefix(Runner::Gog, InstallPlatform::Windows, true));
    assert!(!uses_prefix(
        Runner::Gog,
        HostPlatform::current().native(),
        false
    ));
    assert_eq!(
        uses_prefix(Runner::Gog, InstallPlatform::Windows, false),
        !cfg!(windows)
    );
}

#[test]
fn pinned_games_extract_overrides_and_sort_alphabetically() {
    let empty = GameSettingsOverrides::default();
    assert_eq!(pinned_wine_bin(&empty), None);

    let blank: GameSettingsOverrides =
        serde_json::from_str(r#"{"wineVersion":{"bin":"   ","name":"Default"}}"#).unwrap();
    assert_eq!(pinned_wine_bin(&blank), None);

    let pinned: GameSettingsOverrides = serde_json::from_str(
        r#"{"wineVersion":{"bin":"/tools/GE-Proton-latest/proton","name":"GE-Proton-latest"}}"#,
    )
    .unwrap();
    assert_eq!(
        pinned_wine_bin(&pinned).as_deref(),
        Some("/tools/GE-Proton-latest/proton")
    );

    let grouped = group_pinned_games([
        (
            "/tools/GE-Proton-latest/proton".into(),
            id("elden"),
            "Elden Ring".into(),
        ),
        (
            "/tools/GE-Proton-latest/proton".into(),
            id("cp77"),
            "Cyberpunk 2077".into(),
        ),
        (
            "/tools/GE-Proton-latest/proton".into(),
            id("cp77"),
            "Cyberpunk 2077".into(),
        ),
        ("/usr/bin/wine".into(), id("hades"), "Hades II".into()),
    ]);
    let ge = grouped.get("/tools/GE-Proton-latest/proton").unwrap();
    let titles: Vec<&str> = ge.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(titles, ["Cyberpunk 2077", "Elden Ring"]);
    assert_eq!(grouped.get("/usr/bin/wine").unwrap().len(), 1);
}
