use super::{TrayGameSpec, TrayMenuKey, dedup_and_resolve, truncate_tray_title};
use irori_core::{GameId, Runner};
use parking_lot::Mutex;

#[test]
fn dedup_and_resolve_skips_unchanged_specs_and_updates_on_change() {
    let last: Mutex<TrayMenuKey> = Mutex::new(Default::default());
    assert!(dedup_and_resolve((Vec::new(), Vec::new()), &last).is_none());

    let game = TrayGameSpec {
        id: GameId::new(Runner::Steam, "730"),
        title: "Counter-Strike 2".into(),
        art_candidates: Vec::new(),
        exe_fallback: None,
    };
    let first =
        dedup_and_resolve((vec![game.clone()], Vec::new()), &last).expect("changed specs resolve");
    assert_eq!(first.0.len(), 1);
    assert_eq!(first.0[0].title, "Counter-Strike 2");
    assert!(first.1.is_empty());

    // Identical specs are skipped without re-resolving.
    assert!(dedup_and_resolve((vec![game], Vec::new()), &last).is_none());
}

#[test]
fn tray_title_keeps_short_names_and_truncates_verbose_ones() {
    assert_eq!(truncate_tray_title("Dota 2"), "Dota 2");
    assert_eq!(truncate_tray_title("Diablo IV"), "Diablo IV");
    assert_eq!(
        truncate_tray_title("Bang-On Balls: Chronicles"),
        "Bang-On Balls: Chronicles"
    );
    assert_eq!(
        truncate_tray_title("The Walking Dead: The Telltale Definitive Series"),
        "The Walking Dead: The..."
    );
    assert_eq!(
        truncate_tray_title("FATAL FURY: City of the Wolves"),
        "FATAL FURY: City of the..."
    );
    assert_eq!(
        truncate_tray_title("One Two Three Four Five Six"),
        "One Two Three Four Five..."
    );
}
