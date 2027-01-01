use super::*;
use crate::filter::tests::{game, snapshot};
use irori_core::Runner;

#[test]
fn checks_once_per_revision() {
    let mut a = Availability::default();
    // Revision 0 is the empty library: nothing to check.
    assert!(!a.start(0));
    assert!(a.start(3));
    assert!(!a.start(3));
    let id = GameId::new(Runner::Gog, "1");
    let first = a.missing().clone();
    assert!(a.finish(3, [id.clone()].into()));
    assert!(!Arc::ptr_eq(&first, a.missing()));
    assert!(!a.start(3));
    // Same result for a newer revision keeps the published set.
    assert!(a.start(4));
    let before = a.missing().clone();
    assert!(!a.finish(4, [id].into()));
    assert!(Arc::ptr_eq(&before, a.missing()));
    // A late result for an older revision is ignored.
    assert!(!a.finish(2, HashSet::new()));
    assert_eq!(a.missing().len(), 1);
}

#[test]
fn only_installed_local_games_are_checked() {
    let installed = game(Runner::Gog, "1", "A", true);
    let mut with_path = (*installed).clone();
    with_path.install = Some(irori_core::InstalledInfo {
        install_path: "/games/a".into(),
        ..Default::default()
    });
    let lib = snapshot(vec![
        installed,
        Arc::new(with_path),
        game(Runner::Gog, "2", "B", false),
    ]);
    assert_eq!(candidates(&lib), vec![GameId::new(Runner::Gog, "1")]);
}
