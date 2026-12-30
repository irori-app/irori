use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, Render, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, size,
};
use irori_core::{
    ExtraInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan,
    LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

use super::*;

struct PillBorderProbe;

impl Render for PillBorderProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        h_flex()
            .gap_2()
            .p_3()
            .child(
                large_pill("probe-stop", "Stop".into())
                    .debug_selector(|| "probe-stop".into())
                    .icon(IconName::Square)
                    .child(
                        div()
                            .h_full()
                            .w(px(1.))
                            .debug_selector(|| "probe-stop-inner".into()),
                    ),
            )
            .child(
                running_log_btn().child(
                    div()
                        .h_full()
                        .w(px(1.))
                        .debug_selector(|| "probe-diag-inner".into()),
                ),
            )
            .child(
                large_pill("probe-ghost", "Ghost".into())
                    .debug_selector(|| "probe-ghost".into())
                    .ghost()
                    .child(
                        div()
                            .h_full()
                            .w(px(1.))
                            .debug_selector(|| "probe-ghost-inner".into()),
                    ),
            )
    }
}

#[gpui_kit::test]
fn running_log_button_matches_stop_outline_border(cx: &mut TestAppContext) {
    crate::i18n::register();
    cx.update(gpui_kit::init);
    let opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(160.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(opts, cx, |_, cx| cx.new(|_| PillBorderProbe))
            .expect("open probe window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    let stop_outer = vcx.debug_bounds("probe-stop").expect("probe-stop");
    let stop_inner = vcx
        .debug_bounds("probe-stop-inner")
        .expect("probe-stop-inner");
    let diag_outer = vcx.debug_bounds("running-log").expect("running-log");
    let diag_inner = vcx
        .debug_bounds("probe-diag-inner")
        .expect("probe-diag-inner");
    let ghost_outer = vcx.debug_bounds("probe-ghost").expect("probe-ghost");
    let ghost_inner = vcx
        .debug_bounds("probe-ghost-inner")
        .expect("probe-ghost-inner");

    assert_eq!(diag_outer.size.height, stop_outer.size.height);
    let stop_border = stop_outer.size.height - stop_inner.size.height;
    let diag_border = diag_outer.size.height - diag_inner.size.height;
    let ghost_border = ghost_outer.size.height - ghost_inner.size.height;
    assert_eq!(stop_border, px(2.), "Stop pill has 1px top/bottom border");
    assert_eq!(
        diag_border, stop_border,
        "Diagnostics pill must match Stop's 1px outline border"
    );
    assert_eq!(ghost_border, px(0.), "Ghost pill has no border");
}

struct ActionFixtureStore {
    game: Arc<GameInfo>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for ActionFixtureStore {
    fn runner(&self) -> Runner {
        Runner::Gog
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
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.game.clone()]
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        (app_name == self.game.app_name).then(|| self.game.clone())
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
        anyhow::bail!("unused")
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
        anyhow::bail!("unused")
    }
}

#[gpui_kit::test]
fn running_game_action_row_renders_diagnostics_pill_and_opens_sheet(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    cx.executor().allow_parking();
    let _ = crate::ui_tests::test_root();
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "diag-pill-quest".into(),
            title: "Diagnostics Pill Quest".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Linux],
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(ActionFixtureStore { game }) as DynStore]
    })
    .expect("backend");
    for _ in 0..200 {
        if backend.library().get(&id).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    backend.statuses.set(&id, StatusKind::Playing);
    let shared = backend.clone();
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

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: gpui_kit::point(px(0.), px(0.)),
            size: size(px(1440.), px(900.)),
        })),
        ..WindowOptions::default()
    };
    let (handle, page) = cx.update(|cx| {
        gpui_kit::open_window(opts, cx, |window, cx| {
            cx.new(|cx| GamePage::new(id.clone(), window, cx))
        })
        .expect("open game page")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    assert_eq!(
        vcx.update(|_, cx| page.read(cx).primary_action(cx)),
        Some(PrimaryAction::Stop)
    );
    let back = vcx.debug_bounds("back-to-game").expect("back-to-game");
    let stop = vcx.debug_bounds("stop-game").expect("stop-game");
    let diag = vcx.debug_bounds("running-log").expect("running-log");
    assert_eq!(back.size.height, stop.size.height);
    assert_eq!(diag.size.height, stop.size.height);

    vcx.simulate_click(diag.center(), Modifiers::default());
    vcx.run_until_parked();
    let sheet_open = vcx.update(|w, cx| w.has_active_sheet(cx));
    assert!(
        sheet_open,
        "clicking Diagnostics opens the diagnostics sheet"
    );

    backend.statuses.clear(&id);
}
