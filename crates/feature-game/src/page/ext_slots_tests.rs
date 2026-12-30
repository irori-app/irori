use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};
use irori_ui::extensions::{RenderedSlotSection, UiSlotKind, UiSlotNode};

use super::ExtSlotsState;
use crate::page::{GamePage, InfoTab};

struct MiniSteamStore(Arc<GameInfo>);

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for MiniSteamStore {
    fn runner(&self) -> Runner {
        Runner::Steam
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
        anyhow::bail!("unsupported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.0.clone()]
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        (app == self.0.app_name).then(|| self.0.clone())
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> anyhow::Result<InstallInfo> {
        Ok(InstallInfo {
            app_name: app_name.into(),
            platform,
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
        Ok(Outcome::Done)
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
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> anyhow::Result<LaunchPlan> {
        anyhow::bail!("unsupported")
    }
}

fn ensure_paths() {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        irori_core_io::json_store::write(
            &Paths::get().settings_file(),
            &serde_json::json!({ "checkForUpdatesOnStartup": false }),
        )
        .expect("write settings");
        root
    });
}

#[test]
fn dropping_ext_slots_state_cancels_inflight_token() {
    let mgr = irori_ui::extensions::ExtHostManager::new();
    let token = {
        let mut state = ExtSlotsState::default();
        let tok = state
            .prepare_load(&mgr, &["community.launchfix".into()])
            .expect("token");
        assert!(!tok.is_cancelled());
        tok
    };
    assert!(token.is_cancelled());
}

#[gpui_kit::test]
fn game_page_mounts_validated_ext_slot_card_in_compatibility_tab(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_paths();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "1091500".into(),
            title: "Cyberpunk 2077".into(),
            is_installed: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    );
    let id = GameId::new(Runner::Steam, "1091500");
    let store_game = game.clone();
    let b =
        Backend::start_for_tests(
            move |_, _| vec![Arc::new(MiniSteamStore(store_game)) as DynStore],
        )
        .expect("backend");
    for _ in 0..200 {
        if b.library().get(&id).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let shared = b.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(shared, cx);
        crate::init(cx);
        crate::install_hooks(
            crate::GameHooks::new().with_compatibility(Arc::new(|_, _| {
                irori_ui::BackendTask::ready(Ok(crate::CompatibilityInfo::default()))
            })),
            cx,
        );
    });

    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(id.clone(), window, cx))
        })
        .expect("open window")
    });
    std::thread::sleep(std::time::Duration::from_millis(50));
    cx.run_until_parked();

    // Zero enabled extensions => zero workers spawned, Compatibility tab hidden.
    assert!(!b.ext_host.has_active_workers());
    cx.update(|cx| {
        let p = page.read(cx);
        assert!(!p.has_compat());
        let payload = p.ext_slot_payload().expect("payload");
        assert_eq!(payload.slot, UiSlotKind::GamePageSection);
        assert_eq!(payload.steam_app_id.as_deref(), Some("1091500"));
        assert_eq!(payload.runner, "steam");
    });

    // Inject a validated launchfix card and verify Compatibility tab activates and renders.
    let section = RenderedSlotSection {
        ext_id: "community.launchfix".into(),
        ext_name: "Launchfix Proton Options".into(),
        node: UiSlotNode::Card {
            title: Some("Launchfix".into()),
            children: vec![
                UiSlotNode::Badge {
                    label: "Tested".into(),
                    tone: Some("success".into()),
                },
                UiSlotNode::Metric {
                    label: "Launch options".into(),
                    value: "PROTON_ENABLE_NVAPI=1 %command%".into(),
                },
                UiSlotNode::Row {
                    children: vec![
                        UiSlotNode::Button {
                            label: "Copy launch options".into(),
                            action_id: "copy_launch_options".into(),
                        },
                        UiSlotNode::Link {
                            label: "View on GitHub".into(),
                            href: "https://github.com/gab496218-ui/launchfix/blob/main/launchfix/fixes/1091500.yaml".into(),
                        },
                    ],
                },
            ],
        },
    };
    cx.update_window(handle, |_, window, cx| {
        page.update(cx, |this, cx| {
            this.set_ext_slot_sections_for_test(vec![section]);
            assert!(this.has_compat());
            this.select_tab(InfoTab::Compatibility, window, cx);
        });
    })
    .expect("update window");

    let vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(page.read(cx).active_tab(), InfoTab::Compatibility);
        assert!(page.read(cx).has_ext_slots());
    });
}
