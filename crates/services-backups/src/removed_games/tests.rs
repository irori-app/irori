use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_services::field_rules::Field;
use irori_settings_schema::{LaunchRequest, OpContext};

use super::{RemovalReport, RemovedGamesServiceExt as _};
use crate::tests::isolate_paths;

/// A store of fixed games.
struct ListStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for ListStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo::default())
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

fn game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            is_installed: installed,
            genres: vec![format!("{title} genre")],
            ..Default::default()
        }
        .finalize(),
    )
}

fn backend(stores: Vec<(Runner, Vec<Arc<GameInfo>>)>) -> Backend {
    isolate_paths();
    let b = Backend::start_for_tests(move |_, _| {
        stores
            .into_iter()
            .map(|(runner, games)| {
                let store: irori_settings_schema::DynStore = Arc::new(ListStore { runner, games });
                store
            })
            .collect()
    })
    .unwrap();
    assert!(
        b.runtime()
            .block_on(b.wait_until_stores_ready(Duration::from_secs(5)))
    );
    b
}

fn in_library(b: &Backend, id: &GameId) -> bool {
    b.library().all_games().any(|g| g.id() == *id)
}

fn genres(b: &Backend) -> Vec<String> {
    b.field_values(Field::Genre)
        .into_iter()
        .map(|v| v.value)
        .collect()
}

#[test]
fn a_removed_store_game_leaves_the_library_and_the_genre_list() {
    let b = backend(vec![(
        Runner::Steam,
        vec![game(Runner::Steam, "rm-demo", "Rm Demo", false)],
    )]);
    let id = GameId::new(Runner::Steam, "rm-demo");
    assert!(in_library(&b, &id));

    let report = b.remove_from_library(std::slice::from_ref(&id));

    assert_eq!(
        report,
        RemovalReport {
            removed: 1,
            ..Default::default()
        }
    );
    assert!(!in_library(&b, &id), "the library is rebuilt right away");
    assert!(!genres(&b).contains(&"Rm Demo genre".to_string()));
    let user = b.userdata.snapshot();
    let entry = user.removed.get("steam:rm-demo").unwrap();
    assert_eq!(entry.title, "Rm Demo");
    assert!(!entry.removed_at.is_empty());
}

#[test]
fn removing_one_copy_keeps_the_copies_on_other_stores() {
    let b = backend(vec![
        (
            Runner::Steam,
            vec![game(Runner::Steam, "rm-copy", "Rm Copy", false)],
        ),
        (
            Runner::Gog,
            vec![game(Runner::Gog, "rm-copy", "Rm Copy", false)],
        ),
    ]);
    let steam = GameId::new(Runner::Steam, "rm-copy");
    let gog = GameId::new(Runner::Gog, "rm-copy");

    b.remove_from_library(std::slice::from_ref(&steam));

    assert!(!in_library(&b, &steam));
    assert!(in_library(&b, &gog));
    assert!(genres(&b).contains(&"Rm Copy genre".to_string()));
}

#[test]
fn a_removed_game_that_is_installed_shows_again() {
    // Installed outside Irori, or on another computer syncing the list.
    let b = backend(vec![(
        Runner::Gog,
        vec![game(Runner::Gog, "rm-installed-later", "Rm Later", true)],
    )]);
    let id = GameId::new(Runner::Gog, "rm-installed-later");
    b.userdata.update(None, |d| {
        d.removed
            .insert(id.key(), irori_services::RemovedGame::default());
    });
    b.rebuild_library();

    assert!(in_library(&b, &id));
}

#[test]
fn installed_added_and_emulation_games_are_not_removed() {
    let b = backend(vec![
        (
            Runner::Gog,
            vec![game(Runner::Gog, "rm-keep-installed", "Rm Installed", true)],
        ),
        (
            Runner::Sideload,
            vec![game(Runner::Sideload, "rm-keep-added", "Rm Added", false)],
        ),
        (
            Runner::Emulation,
            vec![game(Runner::Emulation, "rm-keep-rom", "Rm Rom", false)],
        ),
        (
            Runner::Recomp,
            vec![game(Runner::Recomp, "rm-keep-recomp", "Rm Recomp", false)],
        ),
    ]);
    let ids = [
        GameId::new(Runner::Gog, "rm-keep-installed"),
        GameId::new(Runner::Sideload, "rm-keep-added"),
        GameId::new(Runner::Emulation, "rm-keep-rom"),
        GameId::new(Runner::Recomp, "rm-keep-recomp"),
        GameId::new(Runner::Gog, "rm-not-owned"),
    ];

    let report = b.remove_from_library(&ids);

    assert_eq!(
        report,
        RemovalReport {
            removed: 0,
            installed: 1,
            not_removable: 4,
        }
    );
    let user = b.userdata.snapshot();
    assert!(ids.iter().all(|id| !user.removed.contains_key(&id.key())));
    for id in &ids[..4] {
        assert!(in_library(&b, id), "{id:?}");
    }
}

#[test]
fn restoring_brings_a_game_back_and_unhides_it() {
    let b = backend(vec![(
        Runner::Nile,
        vec![game(Runner::Nile, "rm-restore", "Rm Restore", false)],
    )]);
    let id = GameId::new(Runner::Nile, "rm-restore");
    b.userdata.set_hidden(&id, true);
    b.remove_from_library(std::slice::from_ref(&id));
    assert!(!in_library(&b, &id));

    assert_eq!(b.restore_removed(std::slice::from_ref(&id)), 1);

    assert!(in_library(&b, &id));
    let user = b.userdata.snapshot();
    assert!(!user.removed.contains_key("nile:rm-restore"));
    assert!(!user.hidden.contains("nile:rm-restore"));
    assert_eq!(
        b.restore_removed(std::slice::from_ref(&id)),
        0,
        "already back"
    );
}

#[test]
fn extension_store_games_can_be_removed_and_restored() {
    let ext_runner = Runner::extension("custom-store").unwrap();
    let b = backend(vec![(
        ext_runner.clone(),
        vec![game(ext_runner.clone(), "ext-demo", "Ext Demo", false)],
    )]);
    let id = GameId::new(ext_runner, "ext-demo");
    assert!(in_library(&b, &id));

    let report = b.remove_from_library(std::slice::from_ref(&id));
    assert_eq!(
        report,
        RemovalReport {
            removed: 1,
            ..Default::default()
        }
    );
    assert!(!in_library(&b, &id));
    assert!(!genres(&b).contains(&"Ext Demo genre".to_string()));
    assert_eq!(
        b.userdata.snapshot().removed["ext.custom-store:ext-demo"].title,
        "Ext Demo"
    );
    assert!(b.removed_games().iter().any(|e| e.id == id));

    assert_eq!(b.restore_removed(std::slice::from_ref(&id)), 1);
    assert!(in_library(&b, &id));
}

#[test]
fn the_removed_list_reads_sorted_by_title_with_the_saved_title() {
    let b = backend(vec![(
        Runner::Zoom,
        vec![
            game(Runner::Zoom, "rm-list-b", "rm list Beta", false),
            game(Runner::Zoom, "rm-list-a", "Rm List Alpha", false),
        ],
    )]);
    let beta = GameId::new(Runner::Zoom, "rm-list-b");
    let alpha = GameId::new(Runner::Zoom, "rm-list-a");
    b.remove_from_library(&[beta.clone(), alpha.clone()]);
    // A key no store can read stays on the list but is not shown.
    b.userdata.update(None, |d| {
        d.removed.insert(
            "nowhere:rm-list".into(),
            irori_services::RemovedGame::default(),
        );
    });

    let listed: Vec<_> = b
        .removed_games()
        .into_iter()
        .filter(|e| e.id.app_name.starts_with("rm-list"))
        .collect();
    let ids: Vec<&GameId> = listed.iter().map(|e| &e.id).collect();
    assert_eq!(ids, [&alpha, &beta]);
    assert_eq!(listed[0].title, "Rm List Alpha");
    assert!(!listed[0].removed_at.is_empty());

    b.restore_removed(std::slice::from_ref(&alpha));
    assert!(!b.removed_games().iter().any(|e| e.id == alpha));
}
