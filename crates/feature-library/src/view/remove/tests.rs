use super::*;

fn game(runner: Runner, app: &str) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: app.into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    )
}

#[test]
fn a_mixed_selection_removes_only_added_games_and_roms() {
    let picked = vec![
        game(Runner::Gog, "store"),
        game(Runner::Sideload, "added"),
        game(Runner::Emulation, "rom"),
        game(Runner::Steam, "steam"),
        game(Runner::Sideload, "running"),
    ];
    let plan = plan_removal(&picked, |id| &*id.app_name == "running");
    let removed: Vec<&str> = plan.remove.iter().map(|g| g.app_name.as_str()).collect();
    assert_eq!(removed, ["added", "rom"]);
    assert_eq!((plan.stores, plan.busy), (2, 1));
    assert!(plan.has_added());

    let roms = plan_removal(&[game(Runner::Emulation, "rom")], |_| false);
    assert!(!roms.has_added());
    assert!(!roms.has_romm());
    assert!(!roms.only_romm());

    let romm_only = plan_removal(&[game(Runner::Emulation, "romm:42")], |_| false);
    assert!(!romm_only.has_added());
    assert!(romm_only.has_romm());
    assert!(romm_only.only_romm());

    let mixed_romm = plan_removal(
        &[
            game(Runner::Emulation, "romm:42"),
            game(Runner::Sideload, "added"),
        ],
        |_| false,
    );
    assert!(mixed_romm.has_added());
    assert!(mixed_romm.has_romm());
    assert!(!mixed_romm.only_romm());

    let none = plan_removal(&[], |_| false);
    assert!(none.remove.is_empty() && none.stores == 0 && none.busy == 0);
}

#[test]
fn store_games_leave_the_library_only_while_not_installed() {
    let not_installed = |runner, app: &str| {
        let mut g = (*game(runner, app)).clone();
        g.is_installed = false;
        Arc::new(g)
    };
    let picked = vec![
        not_installed(Runner::Steam, "owned"),
        game(Runner::Gog, "installed"),
        not_installed(Runner::Legendary, "running"),
        game(Runner::Sideload, "added"),
    ];
    let plan = plan_removal(&picked, |id| &*id.app_name == "running");
    let removed: Vec<&str> = plan.remove.iter().map(|g| g.app_name.as_str()).collect();
    assert_eq!(removed, ["owned", "added"]);
    assert_eq!((plan.stores, plan.busy), (1, 1));
    assert!(plan.has_store() && !plan.only_store());

    let only = plan_removal(&[not_installed(Runner::Steam, "owned")], |_| false);
    assert!(only.only_store() && !only.has_romm() && !only.has_added());

    let recomp = plan_removal(&[not_installed(Runner::Recomp, "kept-port")], |_| false);
    assert_eq!(recomp.remove.len(), 1);
    assert!(!recomp.has_store() && !recomp.only_store());

    let mut dlc = (*not_installed(Runner::Steam, "dlc")).clone();
    dlc.is_dlc = true;
    let dlc = plan_removal(&[Arc::new(dlc)], |_| false);
    assert!(dlc.remove.is_empty());
}

#[test]
fn select_all_leaves_out_hidden_games_behind_the_pin() {
    use std::collections::HashSet;

    use crate::filter::{FilteredGames, HiddenMode, ViewFilter};

    let added = game(Runner::Sideload, "added");
    let secret = game(Runner::Sideload, "secret");
    let rom = game(Runner::Emulation, "rom");
    let mut library = crate::filter::tests::snapshot(vec![added, secret.clone(), rom]);
    library.hidden_locked = true;
    let mut user = irori_services::UserData::default();
    user.hidden.insert(secret.id().key());
    let user = Arc::new(user);
    // Even a view showing hidden games keeps them out while locked.
    let filter = ViewFilter {
        hidden: HiddenMode::Show,
        ..Default::default()
    };
    let none = Arc::new(HashSet::new());
    let shown = FilteredGames::default().get(
        &filter,
        &[Runner::Sideload, Runner::Emulation],
        &library,
        &user,
        &none,
        &none,
    );
    let mut selection = crate::selection::Selection::default();
    selection.start();
    selection.select_all(&shown);
    let picked = selection.games(&shown);
    let plan = plan_removal(&picked, |_| false);
    let removed: Vec<&str> = plan.remove.iter().map(|g| g.app_name.as_str()).collect();
    assert_eq!(removed, ["added", "rom"]);
    assert!(!selection.contains(&secret.id()));
}

#[test]
fn non_destructive_sideload_apps_are_excluded_from_delete_files() {
    let mut desktop = (*game(Runner::Sideload, "stk")).clone();
    desktop.desktop_entry_id = Some("org.supertuxkart.SuperTuxKart.desktop".into());
    let mut flatpak = (*game(Runner::Sideload, "fp")).clone();
    flatpak.flatpak_app_id = Some("org.example.Game".into());
    let mut ms_store = (*game(Runner::Sideload, "ms")).clone();
    ms_store.ms_store_aumid = Some("Vendor.Game_123!App".into());
    let mut browser = (*game(Runner::Sideload, "web")).clone();
    browser.browser_url = Some("https://example.com".into());

    let non_destructive = vec![
        Arc::new(desktop),
        Arc::new(flatpak),
        Arc::new(ms_store),
        Arc::new(browser),
    ];
    let plan = plan_removal(&non_destructive, |_| false);
    assert_eq!(plan.remove.len(), 4);
    assert!(!plan.has_added());

    let mut mixed = non_destructive;
    mixed.push(game(Runner::Sideload, "manual"));
    let mixed_plan = plan_removal(&mixed, |_| false);
    assert!(mixed_plan.has_added());
}
