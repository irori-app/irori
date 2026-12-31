use std::sync::Arc;

use irori_core::GameInfo;

use super::*;

fn game(runner: Runner, app: &str, title: &str) -> Arc<GameInfo> {
    let g = GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        ..Default::default()
    };
    Arc::new(g.finalize())
}

#[test]
fn offers_the_gog_copy_behind_another_stores_entry() {
    let epic = game(Runner::Legendary, "e", "Hades");
    let gog = game(Runner::Gog, "g", "Hades");
    let grouped = irori_services::copies::group(
        vec![epic, gog],
        &irori_services::UserData::default(),
        true,
        &[],
    );
    let library = irori_services::LibrarySnapshot::new(1, grouped, Default::default());
    // Epic comes first in Irori's order, so the entry shows its copy.
    assert_eq!(library.games[0].runner(), Runner::Legendary);
    assert_eq!(
        uninstalled_gog_games(&library),
        [("g".to_string(), "Hades".to_string())]
    );
}
