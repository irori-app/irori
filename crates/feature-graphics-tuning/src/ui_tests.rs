//! GPUI regression tests for `irori-graphics-tuning` panels.

mod panels;

use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _,
    Pixels, Render, Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds,
    WindowOptions, div, px, rems, size,
};
use irori_core::{
    ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    InstalledInfo, LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest,
    UserInfo, async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

struct TestWinStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for TestWinStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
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
        .update_app(|a| *a = irori_settings_schema::AppSettings::default());
    backend
}

fn open_at_with_backend<V: Render>(
    width: f32,
    height: f32,
    backend: Backend,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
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
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    open_at_with_backend(width, height, test_backend(), cx, build)
}

pub(crate) fn open_at_with_win_game<V: Render>(
    width: f32,
    height: f32,
    app_name: &str,
    cx: &mut TestAppContext,
    build: impl FnOnce(GameId, &mut Window, &mut Context<V>) -> V + 'static,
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
        vec![Arc::new(TestWinStore {
            runner: Runner::Legendary,
            games: vec![game],
        }) as DynStore]
    })
    .expect("backend");
    backend
        .settings
        .update_app(|a| *a = irori_settings_schema::AppSettings::default());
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

#[gpui_kit::test]
fn the_renodx_panel_draws_for_a_game_it_cannot_change(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "renodx-panel-test");
    let (handle, panel) = open_at(1024., 768., cx, move |window, cx| {
        crate::renodx::RenodxPanel::new(id, window, cx)
    });
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.activate(window, cx));
        let _ = window.draw(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn renodx_not_installed_controls_stay_within_card_bounds(cx: &mut TestAppContext) {
    use irori_reshade::renodx::{Catalog, DOWNLOADS_URL};
    use irori_services_media_tuning::RenodxStatus;

    let _guard = crate::lock_test_settings();
    let index = serde_json::json!({"games": [{"title": "Hades II", "mods": [
        {"id": "hades2", "title": "Hades II",
         "artifacts": [{"name": "renodx-hades2.addon64", "arch": "x64"}]}
    ]}]});
    let release = serde_json::json!({"assets": [{
        "name": "renodx-hades2.addon64",
        "digest": format!("sha256:{}", "a".repeat(64)),
        "updated_at": "2026-11-10T00:00:00Z",
        "browser_download_url": format!("{DOWNLOADS_URL}renodx-hades2.addon64"),
    }]});
    let catalog = Arc::new(
        Catalog::parse(
            index.to_string().as_bytes(),
            release.to_string().as_bytes(),
            DOWNLOADS_URL,
        )
        .expect("catalog"),
    );

    struct Host {
        width: f32,
        panel: Entity<crate::renodx::RenodxPanel>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(rems(self.width)).child(self.panel.clone())
        }
    }

    for (width, match_kind) in [
        (
            48.0_f32,
            Some(irori_services_media_tuning::RenodxMatchKind::Exact),
        ),
        (
            32.0_f32,
            Some(irori_services_media_tuning::RenodxMatchKind::Engine(
                irori_services_media_tuning::RenodxDetectedEngine::Unreal,
            )),
        ),
        (
            26.0_f32,
            Some(irori_services_media_tuning::RenodxMatchKind::Exact),
        ),
    ] {
        let status = RenodxStatus {
            catalog: Some(catalog.clone()),
            suggested: vec!["hades2".into()],
            match_kind,
            ..Default::default()
        };
        let (handle, _) = open_at(1024., 768., cx, move |window, cx| {
            let id = GameId::new(Runner::Sideload, "renodx-layout-test");
            let panel = cx.new(|cx| {
                let mut p = crate::renodx::RenodxPanel::new(id, window, cx);
                p.set_status_for_test(status, window, cx);
                p
            });
            Host { width, panel }
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let card = vcx.debug_bounds("renodx-panel-card").expect("card bounds");
        let actions = vcx.debug_bounds("renodx-actions").expect("actions bounds");
        let install = vcx.debug_bounds("renodx-install").expect("renodx-install");
        let choose = vcx.debug_bounds("renodx-choose").expect("renodx-choose");
        let list = vcx.debug_bounds("renodx-list").expect("renodx-list");
        for (btn_id, btn) in [
            ("renodx-install", install),
            ("renodx-choose", choose),
            ("renodx-list", list),
            ("renodx-actions", actions),
        ] {
            assert!(
                btn.left() >= card.left()
                    && btn.right() <= card.right()
                    && btn.top() >= card.top()
                    && btn.bottom() <= card.bottom(),
                "width={width}rem: {btn_id} {btn:?} escaped card {card:?}"
            );
        }
        assert!(
            actions.top() >= install.bottom(),
            "width={width}rem: footer actions {actions:?} overlapped hero install CTA {install:?}"
        );
    }

    for width in [48.0_f32, 32.0_f32, 26.0_f32] {
        let status = RenodxStatus {
            catalog: Some(catalog.clone()),
            suggested: Vec::new(),
            match_kind: None,
            ..Default::default()
        };
        let (handle, _) = open_at(1024., 768., cx, move |window, cx| {
            let id = GameId::new(Runner::Sideload, "renodx-nomatch-layout-test");
            let panel = cx.new(|cx| {
                let mut p = crate::renodx::RenodxPanel::new(id, window, cx);
                p.set_status_for_test(status, window, cx);
                p
            });
            Host { width, panel }
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let card = vcx.debug_bounds("renodx-panel-card").expect("card bounds");
        let select = vcx
            .debug_bounds("renodx-select-wrap")
            .expect("select bounds");
        let actions = vcx.debug_bounds("renodx-actions").expect("actions bounds");
        let install = vcx.debug_bounds("renodx-install").expect("renodx-install");
        let choose = vcx.debug_bounds("renodx-choose").expect("renodx-choose");
        let list = vcx.debug_bounds("renodx-list").expect("renodx-list");
        for (btn_id, btn) in [
            ("renodx-select-wrap", select),
            ("renodx-install", install),
            ("renodx-choose", choose),
            ("renodx-list", list),
            ("renodx-actions", actions),
        ] {
            assert!(
                btn.left() >= card.left()
                    && btn.right() <= card.right()
                    && btn.top() >= card.top()
                    && btn.bottom() <= card.bottom(),
                "no-match width={width}rem: {btn_id} {btn:?} escaped card {card:?}"
            );
        }
        assert!(
            actions.top() >= select.bottom(),
            "no-match width={width}rem: actions {actions:?} overlapped select {select:?}"
        );
    }
}

#[gpui_kit::test]
fn reshade_panel_renders_config_controls_when_installed(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Sideload, "reshade-config-ui-test");
    let (handle, panel) = open_at(1024., 768., cx, move |window, cx| {
        crate::reshade::ReshadePanel::new(id, window, cx)
    });
    let manifest: irori_reshade::Manifest = serde_json::from_value(serde_json::json!({
        "version": "6.8.0",
        "exe": "/tmp/game/Game.exe",
        "machine": "x64",
        "api": "dxgi",
        "dll": "dxgi.dll",
        "dir": "/tmp/game",
        "enabled": true,
        "complete": true,
        "overrides": ["dxgi", "d3dcompiler_47"],
        "files": []
    }))
    .expect("manifest");
    let status = irori_services_media_tuning::ReshadeStatus {
        manifest: Some(manifest),
        latest: Some("6.8.0".to_string()),
        anticheat: Vec::new(),
        renodx: None,
        config: Some(irori_reshade::ReshadeConfig {
            overlay_key: irori_reshade::ReshadeKey::from_gpui_key("insert", false, false, false),
            effects_key: irori_reshade::ReshadeKey::from_gpui_key("f2", false, true, false),
            preset_path: Some("ReShadePreset.ini".to_string()),
            performance_mode: true,
            skip_tutorial: true,
            show_fps: false,
            show_clock: true,
        }),
        presets: vec!["ReShadePreset.ini".to_string(), "Vivid.ini".to_string()],
        target_exe: Some("Game.exe".to_string()),
    };
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn hex_patches_panel_renders_custom_and_restore_button(cx: &mut TestAppContext) {
    use irori_services_media_tuning::hex_patch::{
        HexBackupState, HexCandidateBinary, HexFileEntry, HexFileStatus, HexGameStatus,
        HexPatchMode, HexPatchRecord,
    };

    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Steam, "hex-ui-test");
    let (handle, panel) = open_at(1024., 768., cx, move |window, cx| {
        crate::hex_patches::HexPatchesPanel::new(id, window, cx)
    });
    let exe = std::path::PathBuf::from("/tmp/game/Binaries/Win64/Game-Win64-Shipping.exe");
    let status = HexGameStatus {
        game_root: std::path::PathBuf::from("/tmp/game"),
        candidates: vec![HexCandidateBinary {
            path: exe.clone(),
            rel_path: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
            size_bytes: 64 * 1024 * 1024,
            recommended: true,
        }],
        entries: vec![HexFileStatus {
            entry: HexFileEntry {
                rel_path: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
                abs_path: exe,
                backup_file: "0123456789abcdef-Game-Win64-Shipping.exe".into(),
                original_sha256: "0123456789abcdef0123456789abcdef".into(),
                patched_sha256: "fedcba9876543210fedcba9876543210".into(),
                patches: vec![HexPatchRecord {
                    id: "p1".into(),
                    label: "Aspect ratio 3440×1440".into(),
                    mode: HexPatchMode::FindReplace {
                        find: "39 8E E3 3F".into(),
                        replace: "8E E3 18 40".into(),
                    },
                    offsets: vec![0x24B810],
                    applied_at: "2026-12-07T00:00:00Z".into(),
                }],
            },
            state: HexBackupState::BackedUp,
            backup_exists: true,
        }],
        anticheat: Vec::new(),
    };
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |p, cx| p.set_status_for_test(status, window, cx));
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn frame_gen_and_vkbasalt_panels_render_cleanly(cx: &mut TestAppContext) {
    let _guard = crate::lock_test_settings();
    let id = GameId::new(Runner::Steam, "framegen-vkbasalt-ui-test");
    let id_vk = id.clone();
    let (h1, _fg) = open_at(1024., 768., cx, move |_, _| {
        crate::frame_gen::FrameGenPanel::new(id)
    });
    let mut vcx = VisualTestContext::from_window(h1, cx);
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    if cfg!(target_os = "linux") {
        assert!(vcx.debug_bounds("fg-method-none").is_some());
        assert!(vcx.debug_bounds("fg-method-lsfg").is_some());
        assert!(vcx.debug_bounds("fg-method-mako").is_some());
        let lsfg_center = vcx.debug_bounds("fg-method-lsfg").unwrap().center();
        vcx.simulate_click(lsfg_center, gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        assert!(vcx.debug_bounds("fg-lsfg-mult-0").is_some());
    }
    drop(vcx);

    let (h2, _vk) = open_at(1024., 768., cx, move |window, cx| {
        crate::vkbasalt_panel::VkBasaltPanel::new(id_vk, window, cx)
    });
    cx.update_window(h2, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .unwrap();
}
