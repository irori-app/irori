use super::*;
use irori_core::{GameId, Runner};

fn entry(path: &str, games: &[(&str, &str)], former: &[&str]) -> PrefixEntry {
    PrefixEntry {
        path: PathBuf::from(path),
        games: games
            .iter()
            .map(|(app, title)| (GameId::new(Runner::Sideload, *app), (*title).into()))
            .collect(),
        former: former.iter().map(|s| (*s).into()).collect(),
        is_default: false,
        is_launcher: false,
    }
}

#[test]
fn long_links_are_shortened_for_the_picker() {
    assert_eq!(shown_link("ddnet:[::1]:8303"), "ddnet:[::1]:8303");
    let long = format!("someapp:{}", "é".repeat(400));
    let shown = shown_link(&long);
    assert_eq!(shown.chars().count(), LINK_SHOWN_CHARS + 1);
    assert!(shown.ends_with('…'));
    assert!(long.starts_with(shown.trim_end_matches('…')));
}

#[test]
fn search_matches_game_titles_former_titles_and_prefix_names() {
    crate::i18n::register();
    let mut launcher = entry("/prefixes/Battle.net", &[], &[]);
    launcher.is_launcher = true;
    let mut custom_default = entry("/prefixes/SharedPool", &[], &[]);
    custom_default.is_default = true;
    let list = vec![
        custom_default,
        entry("/prefixes/hades-pfx", &[("hades", "Hades")], &[]),
        entry("/prefixes/SilentHill2", &[], &["Silent Hill 2"]),
        launcher,
        entry("/prefixes/Sandbox", &[], &[]),
    ];
    assert_eq!(filter_prefix_indices(&list, "default wine"), vec![0]);
    assert_eq!(filter_prefix_indices(&list, "sharedpool"), vec![0]);
    assert_eq!(filter_prefix_indices(&list, "hades"), vec![1]);
    assert_eq!(filter_prefix_indices(&list, "silent hill"), vec![2]);
    assert_eq!(filter_prefix_indices(&list, "battle.net"), vec![3]);
    assert_eq!(filter_prefix_indices(&list, "third-party"), vec![3]);
    assert_eq!(filter_prefix_indices(&list, "sandbox"), vec![4]);
    assert_eq!(filter_prefix_indices(&list, ""), vec![0, 1, 2, 3, 4]);
}

#[test]
fn sorts_default_prefix_first_ahead_of_recent_and_alphabetically_earlier_games() {
    let mut default_entry = entry("/prefixes/Default", &[], &["Old Uninstalled"]);
    default_entry.is_default = true;
    let mut list = vec![
        entry("/prefixes/Standalone", &[], &[]),
        entry("/prefixes/Old", &[], &["Old Game"]),
        entry("/prefixes/Alan Wake", &[("alan-wake", "Alan Wake")], &[]),
        default_entry,
        entry("/prefixes/Recent", &[("recent", "Zeta")], &[]),
    ];
    let recent = vec![GameId::new(Runner::Sideload, "recent").key()];
    sort_prefixes(&mut list, &recent);
    let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
    assert_eq!(
        names,
        ["Default", "Recent", "Alan Wake", "Old", "Standalone"]
    );

    crate::i18n::register();
    assert_eq!(primary_label(&list[0]), "Default");
    assert_eq!(
        subtitle_label(&list[0], None).as_deref(),
        Some("Default Wine prefix")
    );
}

#[test]
fn sorts_recent_games_before_other_installed_former_and_standalone() {
    let mut list = vec![
        entry("/prefixes/Standalone", &[], &[]),
        entry("/prefixes/Old", &[], &["Old Game"]),
        entry("/prefixes/Alpha", &[("alpha", "Alpha")], &[]),
        entry("/prefixes/Recent", &[("recent", "Zeta")], &[]),
    ];
    let recent = vec![GameId::new(Runner::Sideload, "recent").key()];
    sort_prefixes(&mut list, &recent);
    let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
    assert_eq!(names, ["Recent", "Alpha", "Old", "Standalone"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn picker_refreshes_when_stores_finish_loading_after_cold_start(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use irori_core::{
        ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
        InstalledInfo, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Store, UpdateRequest, UserInfo,
        async_trait,
    };
    use irori_services::Backend;
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    struct DelayedStore {
        ready: Arc<AtomicBool>,
        release: Arc<tokio::sync::Notify>,
        game: Arc<GameInfo>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for DelayedStore {
        fn runner(&self) -> Runner {
            Runner::Sideload
        }
        async fn init(&self) -> anyhow::Result<()> {
            self.release.notified().await;
            self.ready.store(true, Ordering::Release);
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            Some(UserInfo::default())
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("not supported")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            if self.ready.load(Ordering::Acquire) {
                vec![self.game.clone()]
            } else {
                Vec::new()
            }
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            (self.ready.load(Ordering::Acquire) && app_name == self.game.app_name)
                .then(|| self.game.clone())
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
            Ok(ExtraInfo::default())
        }
        async fn install_info(
            &self,
            _: &str,
            _: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            anyhow::bail!("unused in test")
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused in test")
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused in test")
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            anyhow::bail!("unused in test")
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused in test")
        }
    }

    let _root = crate::ui_tests::test_root();
    let tmp = tempfile::tempdir().expect("tempdir");
    let prefix = tmp.path().join("ColdStartGame");
    std::fs::create_dir_all(prefix.join("drive_c")).expect("drive_c");
    std::fs::write(prefix.join("system.reg"), "").expect("system.reg");

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "cold-start-604".into(),
            title: "Cold Start Game".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: tmp.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let ready = Arc::new(AtomicBool::new(false));
    let release = Arc::new(tokio::sync::Notify::new());
    let store: DynStore = Arc::new(DelayedStore {
        ready: ready.clone(),
        release: release.clone(),
        game,
    });

    cx.executor().allow_parking();
    let b = Backend::start_for_tests(move |_, _| vec![store]).expect("backend");
    b.settings.set_game_value(
        &id,
        "winePrefix",
        Some(serde_json::json!(prefix.display().to_string())),
    );
    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
    });

    let (_handle, picker) = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                WindowsFilePicker::new(Opened::File(tmp.path().join("Patch.exe")), window, cx)
            })
        })
        .expect("open window")
    });
    std::thread::sleep(std::time::Duration::from_millis(50));
    cx.run_until_parked();

    // Before the delayed store finishes, the cold-start game's prefix is not there yet.
    let before: Vec<String> = cx.update(|cx| {
        picker
            .read(cx)
            .prefixes
            .iter()
            .map(PrefixEntry::name)
            .collect()
    });
    assert!(
        !before.iter().any(|n| n == "ColdStartGame"),
        "store still blocked: {before:?}"
    );

    // Unblock the delayed store and wait for `stores_ready`.
    release.notify_one();
    assert!(
        b.runtime()
            .block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))),
        "delayed store finishes init"
    );
    // Pump the event bus and reload task.
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        let found = cx.update(|cx| {
            picker
                .read(cx)
                .prefixes
                .iter()
                .any(|p| p.name() == "ColdStartGame")
        });
        if found {
            break;
        }
    }

    let (names, chosen_name) = cx.update(|cx| {
        let p = picker.read(cx);
        let names = p.prefixes.iter().map(PrefixEntry::name).collect::<Vec<_>>();
        let chosen = p
            .chosen
            .as_ref()
            .and_then(|c| c.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        (names, chosen)
    });
    assert!(
        names.iter().any(|n| n == "ColdStartGame"),
        "picker refreshed after store finished loading: {names:?}"
    );
    assert!(chosen_name.is_some(), "picker selected a visible prefix");
}
