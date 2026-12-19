//! Behavioral `#[gpui_kit::test]` regression suite for Pass 2 compression of
//! `crates/feature-settings`:
//! - `panels`: high-churn compressed panels (render, `CapsuleBtn` clicks,
//!   disabled/loading states, and `debug_selector`s).
//! - `hud_controller`: HUD Split Studio (`960x600` & wide) and Controller Map
//!   tabs, wizard, `TriggerTracker`, and migrated dropdowns.
//! - `modals`: migrated `open_modal_shell` / `open_confirm_modal` dialogs at
//!   `960x600` and `1280x800` (width clamping, pinned footer, `window.defer`,
//!   and `Escape` dismissal).

mod hud_controller;
mod modals;
mod panels_graphics;
mod panels_system;

use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Pixels, Render, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, px, size,
};
use irori_core::{
    DynStore, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths,
    RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_services::Backend;

struct Pass2TestStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store for Pass2TestStore {
    fn runner(&self) -> Runner {
        self.runner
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
        anyhow::bail!("not supported")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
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
        anyhow::bail!("not supported")
    }
}

fn ensure_test_paths() {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&root));
        root
    });
}

fn test_backend() -> Backend {
    ensure_test_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_core::AppSettings::default());
    backend
}

fn open_at_with_backend<V: Render>(
    width: f32,
    height: f32,
    backend: Backend,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let opened = cx.update(|cx| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(opts, cx, |window, cx| cx.new(|cx| build(window, cx)))
            .expect("open window")
    });
    cx.run_until_parked();
    opened
}

fn open_at<V: Render>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    let backend = test_backend();
    open_at_with_backend(width, height, backend, cx, build)
}

fn open_at_with_win_game<V: Render>(
    width: f32,
    height: f32,
    app_name: &str,
    cx: &mut TestAppContext,
    build: impl FnOnce(GameId, &mut Window, &mut gpui_kit::Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>, GameId, tempfile::TempDir) {
    ensure_test_paths();
    let tmp = tempfile::tempdir().expect("temp dir");
    let game_dir = tmp.path().join(app_name);
    std::fs::create_dir_all(&game_dir).expect("create game dir");
    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Legendary),
            app_name: app_name.into(),
            title: "Pass2 Win Game".into(),
            is_installed: true,
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            install: Some(InstalledInfo {
                install_path: game_dir.to_string_lossy().into_owned(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(Pass2TestStore {
            runner: Runner::Legendary,
            games: vec![game],
        }) as DynStore]
    })
    .expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_core::AppSettings::default());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while backend.game(&id).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.game(&id).is_some(), "test game did not register");
    let id_for_build = id.clone();
    let (handle, entity) = open_at_with_backend(width, height, backend, cx, move |window, cx| {
        build(id_for_build, window, cx)
    });
    (handle, entity, id, tmp)
}

fn draw_twice(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.refresh();
            let _ = window.draw(cx);
        });
    }
}

fn assert_bounds_in_viewport(
    label: &str,
    bounds: Bounds<Pixels>,
    viewport_w: f32,
    viewport_h: f32,
) {
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{label} had zero size: {bounds:?}"
    );
    assert!(
        bounds.left() >= px(-1.0) && bounds.right() <= px(viewport_w + 1.0),
        "{label} clipped horizontally at {viewport_w}x{viewport_h}: {bounds:?}"
    );
    assert!(
        bounds.top() >= px(-1.0) && bounds.bottom() <= px(viewport_h + 1.0),
        "{label} clipped vertically at {viewport_w}x{viewport_h}: {bounds:?}"
    );
}
