use super::compact_path;

#[test]
fn compact_path_keeps_tail_for_unix_and_windows() {
    assert_eq!(compact_path("/home/edward/Games/Hades"), "…/Games/Hades");
    assert_eq!(
        compact_path("C:\\Users\\Alice\\Games\\Hades\\"),
        "…/Games/Hades"
    );
    assert_eq!(compact_path("Hades"), "Hades");
    assert_eq!(compact_path("/Hades"), "Hades");
    assert_eq!(compact_path("/games/Hades"), "games/Hades");
    assert_eq!(compact_path(""), "");
}
