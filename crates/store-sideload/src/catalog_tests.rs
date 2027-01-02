use std::path::PathBuf;

use irori_core::{EventBus, RemoveArgs, Store as _};
use irori_settings_schema::AppSettings;
use parking_lot::Mutex;

use super::*;

#[derive(Default)]
struct FakeCatalog {
    games: Mutex<Option<Vec<(String, SideloadApp)>>>,
    /// Files a download brings, by relative path.
    files: Mutex<Vec<&'static str>>,
    excluded: Mutex<Vec<String>>,
}

#[async_trait]
impl PcCatalog for FakeCatalog {
    fn games(&self) -> Option<Vec<(String, SideloadApp)>> {
        self.games.lock().clone()
    }

    fn install_info(&self, app_name: &str) -> Result<InstallInfo> {
        Ok(InstallInfo {
            app_name: app_name.into(),
            download_size: 7,
            ..Default::default()
        })
    }

    async fn download(
        &self,
        _app_name: &str,
        base: &Path,
        _ctx: &OpContext,
    ) -> Result<Option<PathBuf>> {
        let dir = base.join("Hades");
        for file in self.files.lock().iter() {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().context("parent")?)?;
            std::fs::write(path, b"MZ")?;
        }
        Ok(Some(dir))
    }

    async fn exclude(&self, app_name: &str) -> Result<()> {
        self.excluded.lock().push(app_name.into());
        Ok(())
    }
}

fn listed(id: &str, title: &str) -> (String, SideloadApp) {
    let app = SideloadApp {
        title: title.into(),
        ..Default::default()
    };
    (id.into(), app)
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: Arc<SideloadStore>,
    catalog: Arc<FakeCatalog>,
}

/// A store connected to a server listing Hades and Celeste.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    // Nested so `fs_guard::ensure_deletable` permits deleting game folders.
    let root = dir.path().join("irori-test").join("sandbox");
    std::fs::create_dir_all(&root).unwrap();
    let store = SideloadStore::with_config_dir(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        root.join("config"),
    );
    let catalog = Arc::new(FakeCatalog::default());
    *catalog.games.lock() = Some(vec![listed("romm:1", "Hades"), listed("romm:2", "Celeste")]);
    store.set_catalog(catalog.clone());
    store.init().await.unwrap();
    Fixture {
        _dir: dir,
        root,
        store,
        catalog,
    }
}

impl Fixture {
    async fn install(&self) -> Result<Outcome> {
        let request = InstallRequest {
            path: self.root.join("games"),
            ..Default::default()
        };
        self.store
            .install("romm:1", &request, OpContext::detached())
            .await
    }

    fn titles(&self) -> Vec<String> {
        self.store.games().iter().map(|g| g.title.clone()).collect()
    }
}

#[tokio::test]
async fn listed_games_can_be_installed_played_and_kept_when_uninstalled() {
    let f = fixture().await;
    let game = f.store.game("romm:1").unwrap();
    assert!(!game.is_installed && game.installable);
    assert_eq!(game.system, None, "a PC game, not a ROM");

    *f.catalog.files.lock() = vec!["Hades.exe", "data/pak0.bin"];
    assert_eq!(f.install().await.unwrap(), Outcome::Done);
    let game = f.store.game("romm:1").unwrap();
    assert!(game.is_installed);
    let dir = f.root.join("games/Hades");
    let app = f.store.app("romm:1").unwrap();
    assert_eq!(app.executable, Some(dir.join("Hades.exe")));
    assert_eq!(app.install_folder, Some(dir.clone()));

    let args = RemoveArgs {
        delete_files: true,
        keep_in_library: true,
        ..Default::default()
    };
    f.store.uninstall("romm:1", args).await.unwrap();
    assert!(!dir.exists());
    let game = f.store.game("romm:1").unwrap();
    assert!(
        !game.is_installed && game.installable,
        "can be downloaded again"
    );
    assert!(f.catalog.excluded.lock().is_empty());
}

#[tokio::test]
async fn removing_a_listed_game_excludes_it() {
    let f = fixture().await;
    f.store
        .uninstall("romm:2", RemoveArgs::default())
        .await
        .unwrap();
    assert_eq!(f.titles(), ["Hades"]);
    assert_eq!(*f.catalog.excluded.lock(), ["romm:2"]);
}

#[tokio::test]
async fn the_library_follows_the_list_but_keeps_installed_and_own_games() {
    let f = fixture().await;
    *f.catalog.files.lock() = vec!["Hades.exe"];
    f.install().await.unwrap();
    let own = SideloadApp {
        title: "My game".into(),
        ..Default::default()
    };
    f.store.add_uninstalled_app(own).await.unwrap();

    // Not known yet: nothing may be dropped.
    *f.catalog.games.lock() = None;
    f.store.sync_catalog().await.unwrap();
    assert_eq!(f.store.games().len(), 3);

    *f.catalog.games.lock() = Some(Vec::new());
    f.store.sync_catalog().await.unwrap();
    assert_eq!(f.titles(), ["Hades", "My game"]);
}

#[tokio::test]
async fn a_library_that_is_not_loaded_is_left_alone() {
    let f = fixture().await;
    let config = f.root.join("config");
    let store = SideloadStore::with_config_dir(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        config.clone(),
    );
    let catalog = Arc::new(FakeCatalog::default());
    *catalog.games.lock() = Some(vec![listed("romm:9", "New")]);
    store.set_catalog(catalog);
    let before = std::fs::read(config.join("library.json")).unwrap();
    store.sync_catalog().await.unwrap();
    assert_eq!(std::fs::read(config.join("library.json")).unwrap(), before);
}

#[test]
fn blank_details_are_filled_and_edits_stay() {
    let mut apps = Vec::new();
    assert!(reconcile(&mut apps, vec![listed("romm:1", "Hades")]));
    apps[0].app.title = "Hades (mine)".into();
    apps[0].app.cover_art = Some("/mine.png".into());
    let mut new = listed("romm:1", "Hades");
    new.1.cover_art = Some("/theirs.png".into());
    new.1.developer = Some("Supergiant".into());
    assert!(reconcile(&mut apps, vec![new.clone()]));
    assert_eq!(apps[0].app.title, "Hades (mine)");
    assert_eq!(apps[0].app.cover_art.as_deref(), Some("/mine.png"));
    assert_eq!(apps[0].app.developer.as_deref(), Some("Supergiant"));
    assert!(!reconcile(&mut apps, vec![new]), "nothing left to change");
}

#[tokio::test]
async fn a_lone_installer_becomes_the_program() {
    let f = fixture().await;
    *f.catalog.files.lock() = vec!["setup_hades_1.0.exe", "unins000.exe"];
    assert_eq!(f.install().await.unwrap(), Outcome::Done);
    let exe = f.store.app("romm:1").unwrap().executable.unwrap();
    assert!(exe.ends_with("setup_hades_1.0.exe"));
}

#[tokio::test]
async fn a_download_without_a_program_fails_and_names_its_folder() {
    let f = fixture().await;
    *f.catalog.files.lock() = vec!["hades.iso"];
    let err = format!("{:#}", f.install().await.unwrap_err());
    assert!(err.contains("Hades"), "{err}");
    assert!(!f.store.game("romm:1").unwrap().is_installed);
}

#[tokio::test]
async fn own_games_still_cannot_be_installed() {
    let f = fixture().await;
    let outcome = f
        .store
        .install("abc", &InstallRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert!(matches!(outcome, Outcome::Error(_)));
}
