//! Pass 2 behavioral UI tests for Big Picture (`irori-bigpicture`):
//!
//! - 10-foot (`1920x1080`) and Steam Deck (`1280x800`, above and below
//!   `COMPACT_BELOW = 40.0`) rendering and controller navigation.
//! - High-churn screens: `perf_studio`, `picker`, `mod_store` +
//!   `mod_store_detail`, `quick_access` + `overlay` (with `Role::Button` /
//!   `aria_label` verification via GPUI's rendered AccessKit tree).
//! - All 7 sheets (`install_sheet`, `manage_sheet`, `uninstall_sheet`,
//!   `power_menu`, `file_picker`, `editor`, `media_activity`) open/confirm/
//!   cancel lifecycles and the `F24` pointer-hide invariant.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use futures::future::BoxFuture;
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, AnyWindowHandle, AppContext as _, Bounds, Div, Element as _, Entity,
    IntoElement as _, Keystroke, Modifiers, MouseMoveEvent, PlatformInput, Role, Stateful,
    TestAppContext, VisualTestContext, WindowBounds, WindowOptions, accesskit, div, point, px,
    size,
};
use irori_core::{
    DlcInfo, DynStore, ExecutableCandidate, ExecutableSource, ExtraInfo, GameId, GameInfo,
    InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest,
    LoginFlow, OpContext, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::now_playing::{MediaPlayerInfo, NowPlayingState};
use irori_services::{Backend, Permission, PlayStatus, PowerAction, PowerSystem};
use irori_services_mods::mod_store::{
    ModStoreAction, ModStoreCard, StoreModEntry, StoreModProviderKind, StoreModSource,
};
use irori_services_mods::workshop::WorkshopCard;
use irori_ui::i18n::t;
use irori_ui::models;

use super::editor::EditorRow;
use super::file_picker::{FilePickerTarget, PickerRow};
use super::install_sheet::InstallRow;
use super::power_menu::PowerMenuItem;
use super::row_helpers::{
    bp_card_shell, bp_dialog_btn, bp_glyph_btn, bp_modal_shell, cycle_slice, slice_index,
};
use super::tests::wait_for;
use super::{BigPictureView, Colors, Overlay, Tab};
use irori_bp_overlay::quick_access::{QuickRow, QuickTab};
use irori_bp_store::media_activity::MediaActivityTab;
use irori_bp_store::mod_store::{
    InstalledModEntry, ModCardEntry, ModSourceTab, ModStoreFocus, ModStoreState,
};
use irori_bp_store::mod_store_detail::{ModDetailAction, detail_actions};
use irori_ui::gamepad;
use irori_ui_bigpicture::types::{
    PerfChoiceRow, PerfRow, PerfSliderRow, PerfTab, PickerKind, SyncMethod,
};

/// Mirrors `crate::layout::COMPACT_BELOW`.
const COMPACT_BELOW_REMS: f32 = 40.0;

struct Pass2Store {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
    install_dir: PathBuf,
}

#[async_trait]
impl Store for Pass2Store {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("unsupported")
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
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        Ok(InstallInfo {
            app_name: app_name.into(),
            title: app_name.into(),
            platform,
            download_size: 256 * 1024 * 1024,
            disk_size: 512 * 1024 * 1024,
            languages: vec!["en".into(), "ja".into()],
            branches: vec!["public".into(), "beta".into()],
            dlcs: vec![DlcInfo {
                app_name: "dlc_pack_1".into(),
                title: "Expansion Pack".into(),
                is_installed: false,
                owned: true,
            }],
            default_install_dir: Some(self.install_dir.clone()),
            ..Default::default()
        })
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        Ok(Outcome::Done)
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unsupported")
    }
}

#[derive(Default)]
struct RecordingPower {
    offers: Vec<PowerAction>,
    done: parking_lot::Mutex<Vec<PowerAction>>,
}

impl PowerSystem for RecordingPower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        let offers = self.offers.iter().map(|a| (*a, Permission::Yes)).collect();
        Box::pin(async move { offers })
    }

    fn perform(&self, action: PowerAction) -> BoxFuture<'_, Result<()>> {
        self.done.lock().push(action);
        Box::pin(async { Ok(()) })
    }
}

fn init_isolated_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root =
            std::env::temp_dir().join(format!("irori-bigpicture-pass2-{}", std::process::id()));
        Paths::init(Paths::under(&root));
    });
    let _ = super::welcome::mark_welcome_done();
}

fn mk_game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            is_installed: installed,
            installable: true,
            ..Default::default()
        }
        .finalize(),
    )
}

struct Pass2EnvGuard {
    _dir: tempfile::TempDir,
    backend: Backend,
    saved_app: irori_core::AppSettings,
    saved_alpha_status: Option<PlayStatus>,
    _settings_lock: parking_lot::RwLockWriteGuard<'static, ()>,
    _userdata_lock: parking_lot::RwLockWriteGuard<'static, ()>,
}

impl Pass2EnvGuard {
    fn dir(&self) -> &Path {
        self._dir.path()
    }
}

impl Drop for Pass2EnvGuard {
    fn drop(&mut self) {
        let saved_app = self.saved_app.clone();
        self.backend
            .settings
            .update_app(move |app| *app = saved_app);
        self.backend
            .userdata
            .set_play_status(&GameId::new(Runner::Gog, "a"), self.saved_alpha_status);
    }
}

fn start_pass2_backend(
    install_dir: PathBuf,
    power: Arc<RecordingPower>,
) -> (Backend, Arc<RecordingPower>) {
    init_isolated_paths();
    let backend = Backend::start_for_tests(move |_, _| {
        let gog_games = vec![
            mk_game(Runner::Gog, "a", "Alpha", true),
            mk_game(Runner::Gog, "b", "Bravo", false),
        ];
        let leg_games = vec![mk_game(Runner::Legendary, "c", "Charlie", true)];
        let gog: DynStore = Arc::new(Pass2Store {
            runner: Runner::Gog,
            games: gog_games,
            install_dir: install_dir.clone(),
        });
        let leg: DynStore = Arc::new(Pass2Store {
            runner: Runner::Legendary,
            games: leg_games,
            install_dir: install_dir.clone(),
        });
        vec![gog, leg]
    })
    .expect("pass2 backend starts");
    backend.set_power_system(power.clone());
    let deadline = Instant::now() + Duration::from_secs(15);
    while backend.library().len() != 3 {
        assert!(Instant::now() < deadline, "pass2 library did not load");
        std::thread::sleep(Duration::from_millis(10));
    }
    (backend, power)
}

fn open_at_size(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    power_offers: Vec<PowerAction>,
) -> (
    Pass2EnvGuard,
    Arc<RecordingPower>,
    AnyWindowHandle,
    Entity<BigPictureView>,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let power = Arc::new(RecordingPower {
        offers: power_offers,
        done: parking_lot::Mutex::new(Vec::new()),
    });
    let userdata_lock = super::tests::USERDATA_LOCK.write();
    let settings_lock = super::tests::SETTINGS_LOCK.write();
    let (backend, power) = start_pass2_backend(dir.path().to_path_buf(), power);
    let saved_app = (*backend.settings.app()).clone();
    let saved_alpha_status = backend
        .userdata
        .snapshot()
        .play_status(&GameId::new(Runner::Gog, "a").key());
    let guard = Pass2EnvGuard {
        _dir: dir,
        backend: backend.clone(),
        saved_app,
        saved_alpha_status,
        _settings_lock: settings_lock,
        _userdata_lock: userdata_lock,
    };
    cx.executor().allow_parking();
    cx.update(|cx| {
        irori_ui_bigpicture::enable_test_mode();
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_bp_overlay::quick_access::install_hooks(cx);
        irori_bp_tuning::init(cx);
        irori_bp_store::init(cx);
        crate::register_catalogs();
        crate::bind_keys(cx);
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(width), px(height)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| BigPictureView::new(window, cx)),
        )
        .expect("open pass2 big picture window")
    });
    cx.run_until_parked();
    (guard, power, handle, view)
}

fn draw_window(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .expect("draw window");
}

fn set_bp_scale(cx: &mut TestAppContext, handle: AnyWindowHandle, scale_pct: u32) {
    cx.update_window(handle, |_, window, cx| {
        let settings = models(cx).settings.clone();
        let ui = settings.update(cx, |s, cx| {
            let app = Arc::make_mut(&mut s.app);
            app.ui.big_picture_scale_auto = false;
            app.ui.big_picture_scale = scale_pct;
            cx.notify();
            app.ui.clone()
        });
        irori_ui::theme::apply(&ui, Some(window), cx);
    })
    .expect("apply big picture scale");
    draw_window(cx, handle);
    draw_window(cx, handle);
}

fn inspect_stateful_a11y(el: &Stateful<Div>) -> (Option<Role>, Option<String>, Option<bool>) {
    let role = el.a11y_role();
    let mut node = accesskit::Node::new(role.unwrap_or(Role::GenericContainer));
    el.write_a11y_info(&mut node);
    (role, node.label().map(str::to_owned), node.is_selected())
}

fn inspect_any_stateful_a11y(mut el: AnyElement) -> (Option<Role>, Option<String>, Option<bool>) {
    let stateful = el
        .downcast_mut::<Stateful<Div>>()
        .expect("element must be Stateful<Div>");
    inspect_stateful_a11y(stateful)
}

fn focused_title(view: &Entity<BigPictureView>, cx: &TestAppContext) -> String {
    cx.read(|cx| {
        view.read(cx)
            .focused_game()
            .map(|g| g.title.clone())
            .unwrap_or_default()
    })
}

fn sample_store_card(id: &str, name: &str, nexus_browser: bool, installed: bool) -> ModCardEntry {
    ModCardEntry::Store(Box::new(ModStoreCard {
        id: id.into(),
        provider: if nexus_browser {
            StoreModProviderKind::Nexus
        } else {
            StoreModProviderKind::Thunderstore
        },
        name: name.into(),
        author: "AuthorOne".into(),
        version: Some("1.2.0".into()),
        summary: format!("Offline test summary for {name}"),
        icon_url: None,
        page_url: (!nexus_browser).then(|| format!("https://example.invalid/mods/{id}")),
        downloads: 4200,
        likes: 128,
        updated_at: Some("2026-10-01".into()),
        categories: vec!["Gameplay".into()],
        dependencies: Vec::new(),
        installed_mod_id: installed.then(|| id.into()),
        installed_version: installed.then(|| "1.0.0".into()),
        has_update: installed,
        action: if nexus_browser {
            ModStoreAction::NexusBrowser {
                domain: "alpha".into(),
                mod_id: 99,
                files_url: "https://example.invalid/nexus/99".into(),
            }
        } else {
            ModStoreAction::DirectThunderstore {
                community: "alpha".into(),
                namespace: "AuthorOne".into(),
                name: name.into(),
                version: "1.2.0".into(),
                dep_count: 0,
            }
        },
    }))
}

fn sample_workshop_card(id: u64, title: &str, installed: bool) -> WorkshopCard {
    WorkshopCard {
        id,
        app_id: 420,
        title: title.into(),
        author: "WorkshopMaker".into(),
        summary: "Offline workshop item".into(),
        preview_url: None,
        page_url: format!("https://example.invalid/workshop/{id}"),
        file_size: 2 * 1024 * 1024,
        subscriptions: 350,
        votes_up: 90,
        tags: vec!["Visual".into()],
        subscribed: installed,
        installed,
        update_available: false,
    }
}

fn sample_local_installed_mod(id: &str, name: &str) -> InstalledModEntry {
    InstalledModEntry::Local {
        entry: Box::new(StoreModEntry {
            id: id.into(),
            name: name.into(),
            version: Some("2.0.0".into()),
            author: Some("LocalAuthor".into()),
            summary: Some("Local installed mod".into()),
            source: StoreModSource::Archive {
                file_name: "mod.zip".into(),
            },
            addon: false,
            enabled: true,
            installed_at: "2026-10-02T00:00:00Z".into(),
            size: 1024 * 1024,
            files: 4,
            dependencies: Vec::new(),
            deploy_to_root: false,
            root_strip_prefix: None,
        }),
        icon: None,
    }
}

#[gpui_kit::test]
fn viewport_1280x800_compact_threshold_and_1920x1080_navigation(cx: &mut TestAppContext) {
    // 1. Steam Deck 1280x800 (16:10): test above, at, and below COMPACT_BELOW = 40.0.
    let (_dir_deck, _power_deck, deck_handle, deck_view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    let mut vcx = VisualTestContext::from_window(deck_handle, cx);

    // Default rem (16px): 800 / 16 = 50.0 rem >= 40.0 -> non-compact.
    vcx.update(|window, cx| {
        window.set_rem_size(px(16.0));
        let m = deck_view.read(cx).metrics(window);
        assert!(
            m.height >= COMPACT_BELOW_REMS && !m.compact,
            "1280x800 at 16px rem must be non-compact (got h={}, compact={})",
            m.height,
            m.compact
        );
    });
    let _ = vcx.refresh();
    vcx.run_until_parked();

    // Controller navigation on non-compact 1280x800: DPad, LB/RB, Confirm, Back.
    assert_eq!(focused_title(&deck_view, cx), "Alpha");
    cx.dispatch_action(deck_handle, gamepad::Right);
    assert_eq!(focused_title(&deck_view, cx), "Charlie");
    cx.dispatch_action(deck_handle, gamepad::Left);
    assert_eq!(focused_title(&deck_view, cx), "Alpha");
    cx.dispatch_action(deck_handle, gamepad::NextPage);
    cx.read(|cx| assert_eq!(deck_view.read(cx).tab, Tab::Library));
    cx.dispatch_action(deck_handle, gamepad::Right);
    assert_eq!(focused_title(&deck_view, cx), "Bravo");
    cx.dispatch_action(deck_handle, gamepad::Confirm);
    cx.read(|cx| assert!(deck_view.read(cx).is_page_open()));
    draw_window(cx, deck_handle);
    cx.dispatch_action(deck_handle, gamepad::Back);
    cx.read(|cx| assert!(!deck_view.read(cx).is_page_open()));
    cx.dispatch_action(deck_handle, gamepad::PrevPage);
    cx.read(|cx| assert_eq!(deck_view.read(cx).tab, Tab::Home));

    // Exact boundary rem (20px -> 800 / 20 = 40.0 rem): height < COMPACT_BELOW is false.
    cx.update_window(deck_handle, |_, window, cx| {
        window.set_rem_size(px(20.0));
        let m = deck_view.read(cx).metrics(window);
        assert!(!m.compact, "exact 40.0 rem boundary must not be compact");
    })
    .expect("boundary check");

    // Below COMPACT_BELOW via real Big Picture zoom (175% -> ~24.5px..28px rem -> < 40.0 rem).
    set_bp_scale(cx, deck_handle, 175);
    cx.update_window(deck_handle, |_, window, cx| {
        let m = deck_view.read(cx).metrics(window);
        assert!(
            m.height < COMPACT_BELOW_REMS && m.compact,
            "1280x800 at 175% scale must render compact (got h={}, compact={})",
            m.height,
            m.compact
        );
    })
    .expect("compact check");

    // Controller navigation still works cleanly below COMPACT_BELOW.
    cx.dispatch_action(deck_handle, gamepad::Right);
    assert_eq!(focused_title(&deck_view, cx), "Charlie");
    cx.dispatch_action(deck_handle, gamepad::NextPage);
    draw_window(cx, deck_handle);
    cx.read(|cx| assert_eq!(deck_view.read(cx).tab, Tab::Library));
    cx.dispatch_action(deck_handle, gamepad::Confirm);
    draw_window(cx, deck_handle);
    cx.read(|cx| assert!(deck_view.read(cx).is_page_open()));
    cx.dispatch_action(deck_handle, gamepad::Back);
    cx.read(|cx| assert!(!deck_view.read(cx).is_page_open()));
    drop(_dir_deck);

    // 2. 10-foot 1920x1080 (16:9) at 1.25x zoom (20px rem -> 96.0 x 54.0 rem, non-compact).
    let (_dir_tv, _power_tv, tv_handle, tv_view) = open_at_size(cx, 1920.0, 1080.0, vec![]);
    cx.update_window(tv_handle, |_, window, cx| {
        window.set_rem_size(px(20.0));
        let m = tv_view.read(cx).metrics(window);
        assert!(
            m.height >= COMPACT_BELOW_REMS && !m.compact,
            "1920x1080 at 20px rem must be non-compact (got h={}, compact={})",
            m.height,
            m.compact
        );
        assert!(m.width >= 90.0);
    })
    .expect("1080p metrics");
    draw_window(cx, tv_handle);

    cx.dispatch_action(tv_handle, gamepad::Right);
    assert_eq!(focused_title(&tv_view, cx), "Charlie");
    cx.dispatch_action(tv_handle, gamepad::NextPage);
    draw_window(cx, tv_handle);
    cx.read(|cx| assert_eq!(tv_view.read(cx).tab, Tab::Library));
    cx.dispatch_action(tv_handle, gamepad::Up);
    cx.dispatch_action(tv_handle, gamepad::Down);
    cx.dispatch_action(tv_handle, gamepad::Confirm);
    draw_window(cx, tv_handle);
    cx.read(|cx| assert!(tv_view.read(cx).is_page_open()));
    cx.dispatch_action(tv_handle, gamepad::Back);
    cx.dispatch_action(tv_handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert!(!tv_view.read(cx).is_page_open());
        assert_eq!(tv_view.read(cx).tab, Tab::Home);
    });
}

#[gpui_kit::test]
fn perf_studio_tabs_sliders_steppers_toggles_and_apply(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1920.0, 1080.0, vec![]);

    // Open PerfStudio on Hud tab and verify live-only vs full tab visibility.
    assert_eq!(PerfTab::visible(true), &[PerfTab::Hud, PerfTab::System]);
    assert_eq!(PerfTab::visible(false).len(), 5);
    view.update(cx, |v, cx| v.open_perf_studio(PerfTab::Hud, cx));
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio));
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .map(|s| s.tab),
            Some(PerfTab::Hud)
        );
    });

    // Switch through all 5 tabs via RB (NextPage) and draw each one, then wrap back with LB.
    for expected in [
        PerfTab::FrameGen,
        PerfTab::PostFx,
        PerfTab::Upscaling,
        PerfTab::System,
        PerfTab::Hud,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        draw_window(cx, handle);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .perf_studio
                    .as_ref()
                    .map(|s| s.tab),
                Some(expected)
            );
        });
    }
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .map(|s| s.tab),
            Some(PerfTab::System)
        );
    });

    // Toggle BgMute on System tab via controller navigation + Confirm.
    let bg_mute_before = cx.read(|cx| view.read(cx).perf_snapshot(cx).bg_mute);
    let bg_mute_ix = cx.read(|cx| {
        view.read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio_rows(cx)
            .iter()
            .position(|r| *r == PerfRow::BgMute)
            .expect("BgMute row present on System tab")
    });
    for _ in 0..bg_mute_ix {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| {
        view.read(cx).perf_snapshot(cx).bg_mute != bg_mute_before
    });

    // Return to Hud tab and ensure HUD is enabled so sliders, presets, and toggles appear.
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio
                .as_ref()
                .map(|s| s.tab),
            Some(PerfTab::Hud)
        );
    });
    let hud_on = cx.read(|cx| view.read(cx).perf_snapshot(cx).hud_enabled);
    if !hud_on {
        let hud_ix = cx.read(|cx| {
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio_rows(cx)
                .iter()
                .position(|r| *r == PerfRow::HudEnabled)
                .expect("HudEnabled row present on Hud tab")
        });
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.ix = hud_ix;
                }
                cx.notify();
            });
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
    }
    wait_for(cx, |cx| view.read(cx).perf_snapshot(cx).hud_enabled);
    draw_window(cx, handle);

    // Stepper/Choice picker: select FpsLimit (Linux/macOS) or HudOrientation
    // (Windows, where Irori does not mutate external RTSS profiles for FPS
    // limits) -> Confirm opens PerfChoice -> pick next -> apply.
    if cfg!(target_os = "windows") {
        let rows = cx.read(|cx| view.read(cx).tuning_view().read(cx).perf_studio_rows(cx));
        assert!(rows.contains(&PerfRow::RtssStatus));
        assert!(!rows.contains(&PerfRow::FpsLimit));
        let initial_orientation =
            cx.read(|cx| view.read(cx).perf_snapshot(cx).hud_profile.orientation);
        let orient_ix = rows
            .iter()
            .position(|r| *r == PerfRow::HudOrientation)
            .expect("HudOrientation row present");
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.ix = orient_ix;
                }
                cx.notify();
            });
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        draw_window(cx, handle);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert!(matches!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .map(|p| &p.kind),
                Some(PickerKind::PerfChoice {
                    row: PerfChoiceRow::HudOrientation
                })
            ));
        });
        cx.dispatch_action(handle, gamepad::Down);
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio)));
        wait_for(cx, |cx| {
            view.read(cx).perf_snapshot(cx).hud_profile.orientation != initial_orientation
        });
    } else {
        let fps_ix = cx.read(|cx| {
            view.read(cx)
                .tuning_view()
                .read(cx)
                .perf_studio_rows(cx)
                .iter()
                .position(|r| *r == PerfRow::FpsLimit)
                .expect("FpsLimit row present")
        });
        view.update(cx, |v, cx| {
            v.tuning_view().update(cx, |t, cx| {
                if let Some(st) = t.perf_studio.as_mut() {
                    st.ix = fps_ix;
                }
                cx.notify();
            });
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        draw_window(cx, handle);
        cx.read(|cx| {
            assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
            assert!(matches!(
                view.read(cx)
                    .tuning_view()
                    .read(cx)
                    .picker
                    .as_ref()
                    .map(|p| &p.kind),
                Some(PickerKind::PerfChoice {
                    row: PerfChoiceRow::FpsLimit
                })
            ));
        });
        cx.dispatch_action(handle, gamepad::Down);
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio)));
        wait_for(cx, |cx| {
            view.read(cx)
                .perf_snapshot(cx)
                .hud_profile
                .fps_limit
                .is_some()
        });
    }

    // Slider modal: open FontScale slider, step coarse (+5 / -5) and fine (+1 / -1), then Confirm.
    let initial_font_scale =
        cx.read(|cx| PerfSliderRow::FontScale.current_value(&view.read(cx).perf_snapshot(cx)));
    let font_ix = cx.read(|cx| {
        view.read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio_rows(cx)
            .iter()
            .position(|r| *r == PerfRow::FontScale)
            .expect("FontScale row present")
    });
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, cx| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.ix = font_ix;
            }
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
        assert!(matches!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| &p.kind),
            Some(PickerKind::Slider {
                row: PerfSliderRow::FontScale
            })
        ));
    });
    cx.dispatch_action(handle, gamepad::Right); // +5
    cx.dispatch_action(handle, gamepad::NextPage); // +1
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio)));
    let (min, max) = PerfSliderRow::FontScale.bounds();
    let expected = (initial_font_scale + 6).clamp(min, max);
    wait_for(cx, |cx| {
        PerfSliderRow::FontScale.current_value(&view.read(cx).perf_snapshot(cx)) == expected
    });

    // Slider cancel restores original BgAlpha value.
    let initial_alpha =
        cx.read(|cx| PerfSliderRow::BgAlpha.current_value(&view.read(cx).perf_snapshot(cx)));
    let alpha_ix = cx.read(|cx| {
        view.read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio_rows(cx)
            .iter()
            .position(|r| *r == PerfRow::BgAlpha)
            .expect("BgAlpha row present")
    });
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, cx| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.ix = alpha_ix;
            }
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Left); // -5
    cx.dispatch_action(handle, gamepad::PrevPage); // -1
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Back); // cancel restores initial
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PerfStudio)));
    wait_for(cx, |cx| {
        PerfSliderRow::BgAlpha.current_value(&view.read(cx).perf_snapshot(cx)) == initial_alpha
    });

    // HudPreset wide preview renders cleanly on 1920x1080 and closes on Back.
    let preset_ix = cx.read(|cx| {
        view.read(cx)
            .tuning_view()
            .read(cx)
            .perf_studio_rows(cx)
            .iter()
            .position(|r| *r == PerfRow::HudPreset)
            .expect("HudPreset row present")
    });
    view.update(cx, |v, cx| {
        v.tuning_view().update(cx, |t, cx| {
            if let Some(st) = t.perf_studio.as_mut() {
                st.ix = preset_ix;
            }
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Back);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn picker_cycling_and_empty_or_missing_item_edge_cases(cx: &mut TestAppContext) {
    // 1. Direct slice_index / cycle_slice edge cases (empty list, missing item, wrap).
    let empty: [u32; 0] = [];
    assert_eq!(slice_index(&empty, &7), 0);
    assert_eq!(cycle_slice(&empty, 7, 1), 7);
    assert_eq!(cycle_slice(&empty, 7, -1), 7);

    let items = [10u32, 20, 30];
    assert_eq!(slice_index(&items, &99), 0);
    assert_eq!(cycle_slice(&items, 99, 1), 20);
    assert_eq!(cycle_slice(&items, 99, -1), 30);
    assert_eq!(cycle_slice(&items, 10, -1), 30);
    assert_eq!(cycle_slice(&items, 30, 1), 10);

    // 2. UI picker cycling, selection, empty list, and missing item edge cases.
    let (_dir, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    let alpha = GameId::new(Runner::Gog, "a");

    // PlayStatus picker: cycle down, clamp at end, confirm applies status.
    view.update(cx, |v, cx| {
        v.open_picker(PickerKind::PlayStatus { id: alpha.clone() }, cx);
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Up); // clamp at 0
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| p.ix),
            Some(0)
        )
    });
    cx.dispatch_action(handle, gamepad::Down); // ix = 1 -> PlayStatus::ALL[0]
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| p.ix),
            Some(1)
        )
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
    wait_for(cx, |cx| {
        models(cx).library.read(cx).user.play_status(&alpha.key()) == Some(PlayStatus::ALL[0])
    });
    // Reset Alpha's play status synchronously through the backend so later tests see None.
    cx.update(|cx| irori_ui::play_status::set(&alpha, None, cx));
    wait_for(cx, |cx| {
        models(cx)
            .library
            .read(cx)
            .user
            .play_status(&alpha.key())
            .is_none()
            && irori_ui::backend(cx)
                .userdata
                .snapshot()
                .play_status(&alpha.key())
                .is_none()
    });

    // SyncMethod picker renders and cancels without mutating overlay stack.
    view.update(cx, |v, cx| {
        v.open_picker(PickerKind::SyncMethod { id: alpha.clone() }, cx);
    });
    draw_window(cx, handle);
    for _ in 0..SyncMethod::ALL.len() + 2 {
        cx.dispatch_action(handle, gamepad::Down);
    }
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| p.ix),
            Some(SyncMethod::ALL.len().saturating_sub(1))
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Empty list edge case: RestoreList with zero backups renders & handles Up/Down/Confirm/Back safely.
    view.update(cx, |v, cx| {
        v.open_page(alpha.clone(), cx);
        v.open_picker(PickerKind::RestoreList { id: alpha.clone() }, cx);
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Missing item edge case: RestoreConfirm pointing past empty backups list.
    view.update(cx, |v, cx| {
        v.open_picker(
            PickerKind::RestoreConfirm {
                id: alpha.clone(),
                backup_ix: 99,
            },
            cx,
        );
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| p.ix),
            Some(1)
        )
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| p.ix),
            Some(0)
        )
    });
    // Back returns to RestoreList, second Back closes picker cleanly.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .map(|p| &p.kind),
            Some(PickerKind::RestoreList { .. })
        ));
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn mod_store_two_col_nav_osk_cards_and_detail(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1920.0, 1080.0, vec![]);

    // Open Mod Hub on 1920x1080 (non-compact -> 2 columns) with deterministic offline state
    // (no network requests spawned).
    let games: Vec<Arc<GameInfo>> = cx.read(|cx| {
        models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.is_installed)
            .cloned()
            .collect()
    });
    let items = || {
        vec![
            sample_store_card("ts:1", "Better HUD", false, false),
            sample_store_card("nexus:2", "HD Textures", true, false),
            sample_store_card("ts:3", "Quick Loot", false, true),
            ModCardEntry::Workshop(Box::new(sample_workshop_card(44, "Shaders Pack", false))),
        ]
    };
    let installed_items = || {
        vec![
            sample_local_installed_mod("local_1", "Installed Tweaks"),
            InstalledModEntry::Workshop(Box::new(sample_workshop_card(77, "Workshop Audio", true))),
        ]
    };
    // Closing the OSK reloads the catalog; with no game it stops before any request.
    let close_osk_offline = |cx: &mut TestAppContext| {
        view.update(cx, |v, cx| {
            v.store_view().update(cx, |s, _| {
                if let Some(ms) = s.mod_store.as_mut() {
                    ms.games.clear();
                }
            });
        });
        cx.dispatch_action(handle, gamepad::Back);
        view.update(cx, |v, cx| {
            v.store_view().update(cx, |s, _| {
                if let Some(ms) = s.mod_store.as_mut() {
                    ms.games = games.clone();
                    ms.items = items();
                    ms.installed_items = installed_items();
                    ms.page = 1;
                    ms.has_more = true;
                    ms.loading = false;
                    ms.clear_tasks();
                }
            });
        });
    };
    view.update(cx, |v, cx| {
        v.store_view().update(cx, |s, cx| {
            let mut ms = ModStoreState::default();
            ms.games = games.clone();
            ms.game_ix = 0;
            ms.focus = ModStoreFocus::Mods;
            ms.opened_from_menu = false;
            ms.tab = ModSourceTab::All;
            ms.page = 1;
            ms.has_more = true;
            ms.items = items();
            ms.installed_items = installed_items();
            ms.ix = 0;
            ms.loading = false;
            s.mod_store = Some(ms);
            cx.notify();
        });
        v.overlay = Some(Overlay::ModStore);
        cx.notify();
    });
    draw_window(cx, handle);

    // 2-column navigation: 0 -> Right(1) -> Down(3) -> Left(2) -> Down(4 = Load More) -> Up(3) -> Left(2) -> Left(Games).
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(1)
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(3)
        )
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(2)
        )
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .expect("mod store");
        assert_eq!(ms.ix, 4);
        assert!(ms.is_load_more_ix(ms.ix));
    });
    cx.dispatch_action(handle, gamepad::Up);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(3)
        )
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(2)
        )
    });
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.focus),
            Some(ModStoreFocus::Games)
        );
    });

    // OSK filter on Games rail and Mods grid.
    cx.dispatch_action(handle, gamepad::Search);
    draw_window(cx, handle);
    cx.read(|cx| {
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .expect("mod store");
        assert!(ms.osk.is_some());
        assert!(ms.osk_for_games);
    });
    close_osk_offline(cx);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .and_then(|m| m.osk.as_ref())
                .is_none()
        );
    });
    cx.dispatch_action(handle, gamepad::Right); // back to Mods
    cx.dispatch_action(handle, gamepad::Search);
    draw_window(cx, handle);
    cx.read(|cx| {
        let ms = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .expect("mod store");
        assert!(ms.osk.is_some());
        assert!(!ms.osk_for_games);
    });
    close_osk_offline(cx);

    // Mod detail modal: open for card 0 (has page_url -> 3 actions), cycle actions, close via Back.
    assert_eq!(
        detail_actions(true),
        vec![
            ModDetailAction::Primary,
            ModDetailAction::OpenPage,
            ModDetailAction::Back
        ]
    );
    assert_eq!(
        detail_actions(false),
        vec![ModDetailAction::Primary, ModDetailAction::Back]
    );
    view.update(cx, |v, cx| {
        v.store_view().update(cx, |s, cx| {
            if let Some(ms) = s.mod_store.as_mut() {
                ms.ix = 0;
            }
            cx.notify();
        });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        let detail = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .and_then(|m| m.detail.as_ref())
            .expect("detail opened");
        assert_eq!(detail.entry.title(), "Better HUD");
        assert_eq!(detail.action_ix, 0);
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        let detail = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .and_then(|m| m.detail.as_ref())
            .expect("detail");
        assert_eq!(detail.action_ix, 1);
    });
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        let detail = view
            .read(cx)
            .store_view()
            .read(cx)
            .mod_store
            .as_ref()
            .and_then(|m| m.detail.as_ref())
            .expect("detail");
        assert_eq!(detail.action_ix, 2);
    });
    // Confirm on Back action closes detail modal.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .and_then(|m| m.detail.as_ref())
                .is_none()
        );
    });

    // Installed tab rendering + remove-confirmation dialog navigation and cancel.
    view.update(cx, |v, cx| {
        v.store_view().update(cx, |s, cx| {
            if let Some(ms) = s.mod_store.as_mut() {
                ms.tab = ModSourceTab::Installed;
                ms.ix = 0;
                ms.confirm_remove = ms.installed_items.first().cloned();
                ms.confirm_remove_ix = 0;
            }
            cx.notify();
        });
        cx.notify();
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Right);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.confirm_remove_ix),
            Some(1)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .and_then(|m| m.confirm_remove.as_ref())
                .is_none()
        );
    });

    // Compact 1-column navigation check (< COMPACT_BELOW): 225% scale on 1080p -> < 40.0 rem.
    set_bp_scale(cx, handle, 225);
    view.update(cx, |v, cx| {
        v.store_view().update(cx, |s, cx| {
            if let Some(ms) = s.mod_store.as_mut() {
                assert_eq!(
                    ms.items.len(),
                    4,
                    "seeded mod store items must remain intact"
                );
                ms.tab = ModSourceTab::All;
                ms.focus = ModStoreFocus::Mods;
                ms.ix = 0;
            }
            cx.notify();
        });
        cx.notify();
    });
    draw_window(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(
            view.read(cx).metrics(window).compact,
            "225% scale on 1920x1080 must be compact"
        );
    })
    .expect("compact mod store check");
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .mod_store
                .as_ref()
                .map(|m| m.ix),
            Some(1)
        )
    });
}

#[gpui_kit::test]
fn quick_access_and_overlay_media_controls_and_a11y(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);

    // Seed an offline active media player in the UI model so top pill and Quick Access Audio render.
    cx.update(|cx| {
        let np = models(cx).now_playing.clone();
        np.update(cx, |m, cx| {
            m.state = NowPlayingState {
                players: vec![MediaPlayerInfo {
                    id: "org.mpris.MediaPlayer2.ytm-rs".into(),
                    identity: "ytm-rs".into(),
                    title: "Synthwave Suite".into(),
                    artist: "Arcade Driver".into(),
                    album: "Night Run".into(),
                    art_url: None,
                    art_rev: 0,
                    playing: true,
                    volume_percent: Some(65),
                    duration_secs: 240,
                }],
                selected: Some("org.mpris.MediaPlayer2.ytm-rs".into()),
                ytm_rs_installed: true,
            };
            cx.notify();
        });
    });

    // Verify top-bar media pill and shared row_helpers/overlay elements preserve Role and aria_label.
    draw_window(cx, handle);
    let metrics = cx
        .update_window(handle, |_, window, cx| view.read(cx).metrics(window))
        .expect("read metrics");
    view.update(cx, |v, cx| {
        let c = Colors::base(cx);
        let top_pill = irori_ui_bigpicture::media::render_top_media_pill(
            c,
            c.background,
            c.border,
            Box::new(|_, _, _| {}),
            cx,
        )
        .expect("top media pill renders when active player exists");
        let (role, label, _) = inspect_any_stateful_a11y(top_pill);
        assert_eq!(role, Some(Role::Button));
        assert_eq!(label.as_deref(), Some("Synthwave Suite"));

        let _g = v.enter_bridge_read(cx);
        let mut card = v
            .qa()
            .update(cx, |qa, cx| qa.render_quick_media_card(c, cx))
            .expect("quick media card renders");
        assert!(card.downcast_mut::<Stateful<Div>>().is_some());

        let mut transport = v
            .qa()
            .update(cx, |qa, cx| qa.render_quick_media_transport(0, true, c, cx));
        assert!(transport.downcast_mut::<Stateful<Div>>().is_some());

        let glyph_btn = bp_glyph_btn(
            "test-glyph-btn",
            div().into_any_element(),
            t("bigpicture.hint.select"),
            true,
            c,
            Box::new(|_, _, _| {}),
        );
        assert_eq!(inspect_any_stateful_a11y(glyph_btn).0, Some(Role::Button));

        let dialog_btn = bp_dialog_btn(
            "test-dialog-btn",
            t("bigpicture.uninstall.cancel"),
            false,
            false,
            c,
            Box::new(|_, _, _| {}),
        );
        assert_eq!(inspect_any_stateful_a11y(dialog_btn).0, Some(Role::Button));

        let shell = bp_modal_shell(
            "test-modal-shell",
            Role::AlertDialog,
            "Confirm Action".into(),
            32.0,
            metrics,
            c.popover,
            c,
        );
        let (s_role, s_label, _) = inspect_stateful_a11y(&shell);
        assert_eq!(s_role, Some(Role::AlertDialog));
        assert_eq!(s_label.as_deref(), Some("Confirm Action"));

        let card_shell = bp_card_shell("test-card-shell".into(), true, c);
        assert_eq!(inspect_stateful_a11y(&card_shell).0, Some(Role::MenuItem));

        let row = BigPictureView::simple_row(
            "test-overlay-row".into(),
            IconName::Play,
            "bin/game.exe".into(),
            true,
            c,
            |_, _, _| {},
            cx,
        );
        let (r_role, r_label, r_sel) = inspect_any_stateful_a11y(row);
        assert_eq!(r_role, Some(Role::MenuItem));
        assert_eq!(r_label.as_deref(), Some("bin/game.exe"));
        assert_eq!(r_sel, Some(true));
    });

    // Open Quick Access and step through all 5 tabs with LB/RB, drawing each.
    cx.dispatch_action(handle, gamepad::Menu);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(view.read(cx).quick_tab(cx), QuickTab::Menu);
    });
    for expected in [
        QuickTab::Performance,
        QuickTab::Audio,
        QuickTab::Controllers,
        QuickTab::System,
        QuickTab::Menu,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        draw_window(cx, handle);
        cx.read(|cx| assert_eq!(view.read(cx).quick_tab(cx), expected));
    }

    // Switch to Audio tab and draw media controls (playing and paused states).
    view.update(cx, |v, cx| v.open_quick_access(QuickTab::Audio, cx));
    draw_window(cx, handle);
    cx.update(|cx| {
        let np = models(cx).now_playing.clone();
        np.update(cx, |m, cx| {
            if let Some(p) = m.state.players.first_mut() {
                p.playing = false;
            }
            cx.notify();
        });
    });
    draw_window(cx, handle);

    // Activate MediaVolume row in Quick Access -> opens Slider picker at 65%, Back returns to Menu.
    let vol_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == QuickRow::MediaVolume)
            .expect("MediaVolume row present on Audio tab")
    });
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::Menu { ix: vol_ix });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Picker));
        assert_eq!(
            view.read(cx)
                .tuning_view()
                .read(cx)
                .picker
                .as_ref()
                .and_then(|p| p.slider.as_ref())
                .map(|s| s.value),
            Some(65)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert!(matches!(view.read(cx).overlay, Some(Overlay::Menu { .. }))));

    // Toggle HidePointer shortcut on Controllers tab.
    view.update(cx, |v, cx| v.open_quick_access(QuickTab::Controllers, cx));
    draw_window(cx, handle);
    let hide_ix = cx.read(|cx| {
        view.read(cx)
            .quick_rows(cx)
            .iter()
            .position(|r| *r == QuickRow::HidePointer)
            .expect("HidePointer row present on Controllers tab")
    });
    let hide_before = cx.read(|cx| models(cx).settings.read(cx).app.controller.hide_pointer);
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::Menu { ix: hide_ix });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| {
        models(cx).settings.read(cx).app.controller.hide_pointer != hide_before
    });

    // Overlay dialogs: Power confirm_dialog + ChooseExecutable render and navigate cleanly.
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::Power {
            action: PowerAction::Restart,
            choice: 0,
        });
        cx.notify();
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    let alpha = GameId::new(Runner::Gog, "a");
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::ChooseExecutable {
            id: alpha.clone(),
            title: "Alpha".into(),
            candidates: vec![
                ExecutableCandidate {
                    rel_path: PathBuf::from("bin/game.exe"),
                    platform: InstallPlatform::Windows,
                    score: 100,
                    source: ExecutableSource::Manifest,
                    signals: Vec::new(),
                    size: 1024,
                    depth: 1,
                },
                ExecutableCandidate {
                    rel_path: PathBuf::from("bin/config.exe"),
                    platform: InstallPlatform::Windows,
                    score: 50,
                    source: ExecutableSource::Manifest,
                    signals: Vec::new(),
                    size: 512,
                    depth: 1,
                },
            ],
            loading: false,
            ix: 0,
            retry_verbose: None,
        });
        cx.notify();
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).overlay,
            Some(Overlay::ChooseExecutable { ix: 1, .. })
        ));
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn sheets_install_manage_uninstall_open_confirm_cancel(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    let alpha = GameId::new(Runner::Gog, "a");
    let bravo_id = GameId::new(Runner::Gog, "b");
    let bravo_game = cx.read(|cx| {
        models(cx)
            .library
            .read(cx)
            .snapshot
            .enriched(&bravo_id)
            .expect("Bravo in library")
    });

    // 1. InstallSheet: open, load InstallInfo, toggle DLC, pick language/branch, cancel, then confirm.
    view.update(cx, |v, cx| {
        v.open_install_sheet(bravo_game.clone(), None, cx)
    });
    wait_for(cx, |cx| {
        view.read(cx)
            .install_sheet
            .as_ref()
            .is_some_and(|s| !s.loading && s.info.is_some())
    });
    draw_window(cx, handle);

    let rows = cx.read(|cx| {
        view.read(cx)
            .install_sheet
            .as_ref()
            .expect("install sheet")
            .rows()
    });
    assert!(rows.contains(&InstallRow::Language));
    assert!(rows.contains(&InstallRow::Branch));
    assert!(rows.contains(&InstallRow::Dlc(0)));

    // Toggle DLC 0 on.
    let dlc_ix = rows
        .iter()
        .position(|r| *r == InstallRow::Dlc(0))
        .expect("dlc row");
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::InstallSheet { ix: dlc_ix });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .install_sheet
                .as_ref()
                .expect("sheet")
                .selected_dlcs
                .contains("dlc_pack_1")
        );
    });

    // Pick Language index 1 ("ja") via Picker and verify return to InstallSheet.
    let lang_ix = rows
        .iter()
        .position(|r| *r == InstallRow::Language)
        .expect("lang row");
    view.update(cx, |v, cx| {
        v.overlay = Some(Overlay::InstallSheet { ix: lang_ix });
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    cx.dispatch_action(handle, gamepad::Down);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).overlay,
            Some(Overlay::InstallSheet { .. })
        ));
        assert_eq!(
            view.read(cx).install_sheet.as_ref().map(|s| s.language_ix),
            Some(1)
        );
    });

    // Cancel InstallSheet with Back.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).install_sheet.is_none());
    });

    // Reopen InstallSheet and Confirm on InstallRow::Confirm (index 0).
    view.update(cx, |v, cx| {
        v.open_install_sheet(bravo_game.clone(), None, cx)
    });
    wait_for(cx, |cx| {
        view.read(cx)
            .install_sheet
            .as_ref()
            .is_some_and(|s| !s.loading && s.info.is_some())
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).install_sheet.is_none());
    });
    wait_for(cx, |cx| {
        models(cx).downloads.read(cx).queue.active.is_empty()
    });

    // 2. ManageSheet: open for installed Alpha, navigate, open PlayStatus picker, cancel back.
    view.update(cx, |v, cx| v.open_manage_sheet(alpha.clone(), cx));
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::ManageGame {
                id: alpha.clone(),
                ix: 0
            })
        );
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::ManageGame {
                id: alpha.clone(),
                ix: 1
            })
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // 3. UninstallSheet: open, toggle RemoveArgs options, cancel via Back/choice 0, then confirm choice 1.
    view.update(cx, |v, cx| v.open_uninstall_sheet(alpha.clone(), cx));
    draw_window(cx, handle);
    let initial_delete = cx.read(|cx| view.read(cx).uninstall_opts.delete_files);
    assert!(initial_delete);
    // Navigate down to first option (choice = 2 -> DeleteFiles) and toggle off.
    cx.dispatch_action(handle, gamepad::Down); // 1 (Confirm)
    cx.dispatch_action(handle, gamepad::Down); // 2 (DeleteFiles)
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert!(!view.read(cx).uninstall_opts.delete_files));
    // Back closes without uninstalling.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Reopen, Confirm on choice 0 (Cancel) closes cleanly.
    view.update(cx, |v, cx| v.open_uninstall_sheet(alpha.clone(), cx));
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));

    // Reopen, select Confirm (choice 1) and confirm.
    view.update(cx, |v, cx| v.open_uninstall_sheet(alpha.clone(), cx));
    cx.dispatch_action(handle, gamepad::Right); // choice = 1
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

#[gpui_kit::test]
fn sheets_power_file_picker_editor_media_activity_open_confirm_cancel(cx: &mut TestAppContext) {
    let (dir, power, handle, view) = open_at_size(
        cx,
        1280.0,
        800.0,
        vec![PowerAction::Sleep, PowerAction::Restart],
    );

    // 1. PowerMenu: wait for permissions, open, 2D navigate, confirm -> Power dialog -> cancel, then confirm.
    wait_for(cx, |cx| view.read(cx).power.len() == 2);
    view.update(cx, |v, cx| v.open_power_menu(cx));
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::PowerMenu { ix: usize::MAX })
        );
        let items = view.read(cx).power_menu_items();
        assert!(items.contains(&PowerMenuItem::System(PowerAction::Sleep)));
        assert!(items.contains(&PowerMenuItem::Cancel));
    });
    // Step from Cancel to Sleep above Restart.
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Up);
    // Right crosses to Irori column, Left returns to System column.
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Left);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::PowerMenu { ix: 0 })));
    // Activate Sleep -> opens Overlay::Power confirm dialog.
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).overlay,
            Some(Overlay::Power {
                action: PowerAction::Sleep,
                choice: 0
            })
        );
    });
    // Cancel does not call PowerSystem::perform.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
    assert!(power.done.lock().is_empty());

    // Reopen, pick Sleep, confirm (choice = 1) -> PowerSystem::perform records Sleep.
    view.update(cx, |v, cx| v.open_power_menu(cx));
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Up);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |_| *power.done.lock() == vec![PowerAction::Sleep]);

    // 2. FilePicker: create temp subdirs, open, navigate into subdir & back to parent, cancel, then confirm for InstallSheet.
    let sub_a = dir.dir().join("alpha_dir");
    let sub_b = dir.dir().join("beta_dir");
    std::fs::create_dir_all(&sub_a).expect("create alpha_dir");
    std::fs::create_dir_all(&sub_b).expect("create beta_dir");
    let alpha_id = GameId::new(Runner::Gog, "a");

    view.update(cx, |v, cx| {
        v.open_file_picker(
            "Pick folder".into(),
            dir.dir().to_path_buf(),
            FilePickerTarget::MoveInstall(alpha_id.clone()),
            cx,
        );
    });
    wait_for(cx, |cx| {
        view.read(cx)
            .file_picker
            .as_ref()
            .is_some_and(|fp| !fp.loading && fp.subdirs.len() == 2)
    });
    draw_window(cx, handle);
    let subdir_ix = cx.read(|cx| {
        view.read(cx)
            .file_picker
            .as_ref()
            .expect("file picker")
            .rows()
            .iter()
            .position(|r| matches!(r, PickerRow::Subdir { path, .. } if path == &sub_a))
            .expect("alpha_dir row")
    });
    view.update(cx, |v, cx| {
        if let Some(fp) = v.file_picker.as_mut() {
            fp.ix = subdir_ix;
        }
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    wait_for(cx, |cx| {
        view.read(cx)
            .file_picker
            .as_ref()
            .is_some_and(|fp| !fp.loading && fp.current == sub_a)
    });
    // Cancel FilePicker cleanly.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).file_picker.is_none());
    });

    // Open InstallSheet + FilePickerTarget::InstallDir -> Confirm SelectCurrent updates install path and returns to InstallSheet.
    let bravo_id = GameId::new(Runner::Gog, "b");
    let bravo_game = cx.read(|cx| {
        models(cx)
            .library
            .read(cx)
            .snapshot
            .enriched(&bravo_id)
            .expect("Bravo in library")
    });
    view.update(cx, |v, cx| v.open_install_sheet(bravo_game, None, cx));
    wait_for(cx, |cx| {
        view.read(cx)
            .install_sheet
            .as_ref()
            .is_some_and(|s| !s.loading)
    });
    view.update(cx, |v, cx| {
        v.open_file_picker(
            "Install folder".into(),
            sub_b.clone(),
            FilePickerTarget::InstallDir,
            cx,
        );
    });
    wait_for(cx, |cx| {
        view.read(cx)
            .file_picker
            .as_ref()
            .is_some_and(|fp| !fp.loading)
    });
    cx.dispatch_action(handle, gamepad::Confirm); // row 0 is SelectCurrent
    cx.read(|cx| {
        assert!(matches!(
            view.read(cx).overlay,
            Some(Overlay::InstallSheet { .. })
        ));
        assert_eq!(
            view.read(cx)
                .install_sheet
                .as_ref()
                .map(|s| s.current_path()),
            Some(sub_b.clone())
        );
    });
    cx.dispatch_action(handle, gamepad::Back);

    // 3. Editor: open Appearance editor, navigate rows, open picker, apply, undo/redo, close.
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |v, cx| v.open_editor(cx));
    })
    .expect("open editor");
    draw_window(cx, handle);
    cx.read(|cx| {
        assert!(view.read(cx).look.editor.is_some());
    });
    cx.read(|cx| {
        let ed = view.read(cx).look.editor.as_ref().expect("editor");
        assert_eq!(ed.ix, 0);
        assert_eq!(ed.rows()[ed.ix], EditorRow::Layout);
    });
    let layout_before = cx.read(|cx| view.read(cx).look.editor.as_ref().expect("editor").layout);
    cx.dispatch_action(handle, gamepad::Confirm); // opens EditorChoice picker
    draw_window(cx, handle);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    let layout_after = cx.read(|cx| view.read(cx).look.editor.as_ref().expect("editor").layout);
    assert_ne!(layout_after, layout_before);
    // Undo (LB) restores previous draft layout; Redo (RB) reapplies.
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).look.editor.as_ref().map(|e| e.layout),
            Some(layout_before)
        );
    });
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).look.editor.as_ref().map(|e| e.layout),
            Some(layout_after)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).look.editor.is_none());
        assert_eq!(view.read(cx).look.layout, layout_after);
    });

    // 4. MediaActivity: open, switch all 4 tabs, cycle filter/scope, open/close OSK, close.
    view.update(cx, |v, cx| v.open_media_activity(cx));
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::MediaActivity));
        assert_eq!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .map(|m| m.tab),
            Some(MediaActivityTab::Activity)
        );
    });
    cx.dispatch_action(handle, gamepad::Alt); // cycle period
    cx.dispatch_action(handle, gamepad::Search); // cycle activity scope
    for expected in [
        MediaActivityTab::Media,
        MediaActivityTab::Achievements,
        MediaActivityTab::JournalBacklog,
        MediaActivityTab::Activity,
    ] {
        cx.dispatch_action(handle, gamepad::NextPage);
        draw_window(cx, handle);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx)
                    .store_view()
                    .read(cx)
                    .media_activity
                    .as_ref()
                    .map(|m| m.tab),
                Some(expected)
            );
        });
    }
    // On Media tab, Search opens OSK and Back closes OSK before closing MediaActivity.
    cx.dispatch_action(handle, gamepad::NextPage); // Media
    cx.dispatch_action(handle, gamepad::Search);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .and_then(|m| m.osk.as_ref())
                .is_some()
        );
    });
    cx.dispatch_action(handle, gamepad::Back); // close OSK
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::MediaActivity));
        assert!(
            view.read(cx)
                .store_view()
                .read(cx)
                .media_activity
                .as_ref()
                .and_then(|m| m.osk.as_ref())
                .is_none()
        );
    });
    cx.dispatch_action(handle, gamepad::Back); // close MediaActivity
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert!(view.read(cx).store_view().read(cx).media_activity.is_none());
    });
}

#[gpui_kit::test]
fn f24_rule_preserved_across_all_sheets_and_overlays(cx: &mut TestAppContext) {
    let (dir, _power, handle, view) = open_at_size(
        cx,
        1280.0,
        800.0,
        vec![PowerAction::Sleep, PowerAction::Restart],
    );
    let alpha = GameId::new(Runner::Gog, "a");
    let bravo_id = GameId::new(Runner::Gog, "b");
    let bravo_game = cx.read(|cx| {
        models(cx)
            .library
            .read(cx)
            .snapshot
            .enriched(&bravo_id)
            .expect("Bravo in library")
    });
    let f24 = Keystroke::parse("f24").expect("parse f24 keystroke");

    let assert_f24_inert = |cx: &mut TestAppContext,
                            expected_overlay: Option<Overlay>,
                            expect_editor: bool,
                            label: &str| {
        draw_window(cx, handle);
        // Move mouse so last_input_was_keyboard() resets to false before testing pointer::hide.
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(120.0), px(120.0)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
            assert!(
                !window.last_input_was_keyboard(),
                "{label}: mouse move must clear keyboard flag"
            );
            irori_bp_overlay::gamepad::pointer::hide(true, window, cx);
            assert!(
                window.last_input_was_keyboard(),
                "{label}: pointer::hide must mark last input as keyboard via f24"
            );
        })
        .expect("pointer hide check");

        // Dispatch a direct f24 keystroke as well: must never close or mutate the open sheet.
        cx.dispatch_keystroke(handle, f24.clone());
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).overlay,
                expected_overlay,
                "{label}: f24 must not close or mutate overlay"
            );
            assert_eq!(
                view.read(cx).look.editor.is_some(),
                expect_editor,
                "{label}: f24 must not close or mutate editor"
            );
        });
    };

    // 1. InstallSheet
    view.update(cx, |v, cx| v.open_install_sheet(bravo_game, None, cx));
    assert_f24_inert(
        cx,
        Some(Overlay::InstallSheet { ix: 0 }),
        false,
        "install_sheet",
    );
    cx.dispatch_action(handle, gamepad::Back);

    // 2. ManageSheet
    view.update(cx, |v, cx| v.open_manage_sheet(alpha.clone(), cx));
    assert_f24_inert(
        cx,
        Some(Overlay::ManageGame {
            id: alpha.clone(),
            ix: 0,
        }),
        false,
        "manage_sheet",
    );
    cx.dispatch_action(handle, gamepad::Back);

    // 3. UninstallSheet
    view.update(cx, |v, cx| v.open_uninstall_sheet(alpha.clone(), cx));
    assert_f24_inert(
        cx,
        Some(Overlay::Uninstall {
            id: alpha.clone(),
            choice: 0,
        }),
        false,
        "uninstall_sheet",
    );
    cx.dispatch_action(handle, gamepad::Back);

    // 4. PowerMenu
    view.update(cx, |v, cx| v.open_power_menu(cx));
    assert_f24_inert(
        cx,
        Some(Overlay::PowerMenu { ix: usize::MAX }),
        false,
        "power_menu",
    );
    cx.dispatch_action(handle, gamepad::Back);

    // 5. FilePicker
    view.update(cx, |v, cx| {
        v.open_file_picker(
            "Folder".into(),
            dir.dir().to_path_buf(),
            FilePickerTarget::MoveInstall(alpha.clone()),
            cx,
        );
    });
    assert_f24_inert(cx, Some(Overlay::FilePicker), false, "file_picker");
    cx.dispatch_action(handle, gamepad::Back);

    // 6. Editor
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |v, cx| v.open_editor(cx));
    })
    .expect("open editor");
    assert_f24_inert(cx, None, true, "editor");
    cx.dispatch_action(handle, gamepad::Back);

    // 7. MediaActivity
    view.update(cx, |v, cx| v.open_media_activity(cx));
    assert_f24_inert(cx, Some(Overlay::MediaActivity), false, "media_activity");
    cx.dispatch_action(handle, gamepad::Back);

    // 8. Quick Access Menu & Picker
    cx.dispatch_action(handle, gamepad::Menu);
    assert_f24_inert(cx, Some(Overlay::Menu { ix: 0 }), false, "quick_access");
    cx.dispatch_action(handle, gamepad::Back);

    view.update(cx, |v, cx| {
        v.open_picker(PickerKind::PlayStatus { id: alpha }, cx);
    });
    assert_f24_inert(cx, Some(Overlay::Picker), false, "picker");
    cx.dispatch_action(handle, gamepad::Back);
}

#[gpui_kit::test]
fn mod_store_advanced_tools_and_collections_across_four_aspect_ratios(cx: &mut TestAppContext) {
    use irori_services_mods::{
        CollectionSummary, ModTool, ModToolPrefixStatus, ModToolPreset, ModsView,
    };

    let sample_tool = ModTool {
        id: "pandora-1".into(),
        name: "Pandora".into(),
        preset: ModToolPreset::Pandora,
        executable: "Pandora/Pandora Behaviour Engine+.exe".into(),
        args: Vec::new(),
        working_dir: None,
        required_verbs: Vec::new(),
    };
    let sample_coll = CollectionSummary {
        slug: "gate-to-sovngarde".into(),
        domain: "skyrimspecialedition".into(),
        name: "Gate to Sovngarde".into(),
        author: "JaySerpa".into(),
        summary: "Immersive Skyrim collection".into(),
        mods: 1200,
        endorsements: 42_000,
        downloads: 180_000,
        image: None,
        revision: 12,
        size_bytes: 0,
        adult: false,
    };

    for (vw, vh) in [
        (1280.0_f32, 800.0_f32),  // 16:10
        (1920.0_f32, 1080.0_f32), // 16:9
        (2560.0_f32, 1080.0_f32), // 21:9 ultrawide
        (3840.0_f32, 1080.0_f32), // 32:9 super-ultrawide
    ] {
        let (_dir, _power, handle, view) = open_at_size(cx, vw, vh, vec![]);
        let games: Vec<Arc<GameInfo>> = cx.read(|cx| {
            models(cx)
                .library
                .read(cx)
                .snapshot
                .games
                .iter()
                .filter(|g| g.is_installed)
                .cloned()
                .collect()
        });

        let mut mv = ModsView {
            plugins_sorted: Some(true),
            overlay_available: true,
            written_files: 3,
            ..Default::default()
        };
        mv.list.tools.push(sample_tool.clone());

        let mut prefix_map = std::collections::HashMap::new();
        prefix_map.insert(
            sample_tool.id.clone(),
            ModToolPrefixStatus {
                prefix_exists: true,
                is_steam: false,
                required_verbs: vec!["dotnetdesktop8".into(), "vcrun2022".into()],
                missing_verbs: vec!["dotnetdesktop8".into()],
                protontricks_missing: false,
            },
        );

        view.update(cx, |v, cx| {
            v.store_view().update(cx, |s, cx| {
                let mut ms = ModStoreState::default();
                ms.games = games.clone();
                ms.game_ix = 0;
                ms.focus = ModStoreFocus::Mods;
                ms.tab = ModSourceTab::Installed;
                ms.installed_items = vec![sample_local_installed_mod("local_1", "SkyUI")];
                ms.mods_view = Some(mv);
                ms.collections = vec![sample_coll.clone()];
                ms.nexus_is_premium = false;
                ms.tool_prefix_status = prefix_map;
                ms.tool_output = Some(("Pandora".into(), 3));
                ms.ix = 0;
                ms.loading = false;
                s.mod_store = Some(ms);
                cx.notify();
            });
            v.overlay = Some(Overlay::ModStore);
            cx.notify();
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });

        let check_bounds = |vcx: &mut VisualTestContext, sel: &'static str| {
            let b = vcx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{sel} rendered at {vw}x{vh}"));
            assert!(
                b.size.width > px(0.) && b.size.height > px(0.),
                "{sel} empty at {vw}x{vh}: {b:?}"
            );
            assert!(
                b.right() <= px(vw + 2.0) && b.bottom() <= px(vh + 2.0),
                "{sel} overflows {vw}x{vh}: {b:?}"
            );
        };

        check_bounds(&mut vcx, "bp-mod-store");
        check_bounds(&mut vcx, "bp-mods-installed-bar");

        // Gamepad-only: Up from mod row 0 enters InstalledBar(0), Right x2 -> Advanced, Confirm opens Advanced sheet.
        cx.dispatch_action(handle, gamepad::Up);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx)
                    .store_view()
                    .read(cx)
                    .mod_store
                    .as_ref()
                    .map(|m| m.focus),
                Some(ModStoreFocus::InstalledBar(0))
            );
        });
        cx.dispatch_action(handle, gamepad::Right); // LootSort
        cx.dispatch_action(handle, gamepad::Right); // Advanced
        cx.dispatch_action(handle, gamepad::Confirm);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        check_bounds(&mut vcx, "bp-mod-advanced-sheet");

        // Close Advanced sheet via Back, move Right to Mod Tools, open Tools sheet.
        cx.dispatch_action(handle, gamepad::Back);
        cx.dispatch_action(handle, gamepad::Right);
        cx.dispatch_action(handle, gamepad::Confirm);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        check_bounds(&mut vcx, "bp-mod-tools-sheet");
        check_bounds(&mut vcx, "bp-tool-promote-row");

        // Down to tool row, Confirm opens launch confirmation dialog, Back dismisses.
        cx.dispatch_action(handle, gamepad::Down);
        cx.dispatch_action(handle, gamepad::Confirm);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        check_bounds(&mut vcx, "bp-mod-tool-confirm");
        cx.dispatch_action(handle, gamepad::Back);
        cx.dispatch_action(handle, gamepad::Back);

        // Switch to Collections tab and open Collection sheet (Free account -> Desktop notice).
        view.update(cx, |v, cx| {
            v.store_view().update(cx, |s, cx| {
                if let Some(ms) = s.mod_store.as_mut() {
                    ms.tab = ModSourceTab::Collections;
                    ms.focus = ModStoreFocus::Mods;
                    ms.ix = 0;
                }
                cx.notify();
            });
            cx.notify();
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        cx.dispatch_action(handle, gamepad::Confirm);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        check_bounds(&mut vcx, "bp-mod-collection-sheet");
        cx.dispatch_action(handle, gamepad::Back);
    }
}

#[gpui_kit::test]
fn backdrop_blur_and_opacity_controls_preview_cancel_commit_and_render_across_views(
    cx: &mut TestAppContext,
) {
    use irori_ui_bigpicture::backdrop_style::BackdropBlur;

    let (_dir, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);

    // Open Appearance editor and verify BackdropBlur and BackdropOpacity rows exist.
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |v, cx| v.open_editor(cx));
    })
    .expect("open editor");
    draw_window(cx, handle);

    let (blur_ix, opacity_ix) = cx.read(|cx| {
        let rows = view.read(cx).look.editor.as_ref().expect("editor").rows();
        (
            rows.iter()
                .position(|r| *r == EditorRow::BackdropBlur)
                .expect("BackdropBlur row"),
            rows.iter()
                .position(|r| *r == EditorRow::BackdropOpacity)
                .expect("BackdropOpacity row"),
        )
    });

    // 1. BackdropBlur visual drawer: live preview on Right, cancel restores Auto, then confirm Soft.
    view.update(cx, |v, cx| {
        if let Some(ed) = v.look.editor.as_mut() {
            ed.ix = blur_ix;
        }
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));

    cx.dispatch_action(handle, gamepad::Right); // Off (live preview)
    cx.dispatch_action(handle, gamepad::Right); // Standard (live preview)
    cx.read(|cx| {
        assert_eq!(view.read(cx).look.backdrop_blur(), BackdropBlur::Standard);
    });
    // Back cancels visual picker and restores Auto.
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert_eq!(view.read(cx).look.backdrop_blur(), BackdropBlur::Auto);
    });

    // Reopen, move 3 steps right to Soft, Confirm.
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert_eq!(view.read(cx).look.backdrop_blur(), BackdropBlur::Soft);
    });

    // 2. BackdropOpacity visual drawer: preview 50%, then adjust by +5 and +1 points before confirming.
    view.update(cx, |v, cx| {
        if let Some(ed) = v.look.editor.as_mut() {
            ed.ix = opacity_ix;
        }
        cx.notify();
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::Right); // 0%
    cx.dispatch_action(handle, gamepad::Right); // 25%
    cx.dispatch_action(handle, gamepad::Right); // 50%
    cx.read(|cx| assert_eq!(view.read(cx).look.backdrop_opacity(), Some(50)));
    cx.dispatch_action(handle, gamepad::Down); // enter slider at 50%
    cx.dispatch_action(handle, gamepad::Right); // 55%
    cx.dispatch_action(handle, gamepad::NextPage); // 56%
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, None);
        assert_eq!(view.read(cx).look.backdrop_opacity(), Some(56));
    });

    // Undo (LB) reverts opacity to None, Redo (RB) reapplies Some(56).
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| assert_eq!(view.read(cx).look.backdrop_opacity(), None));
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| assert_eq!(view.read(cx).look.backdrop_opacity(), Some(56)));

    // Close editor -> persists to BigPicturePrefs and renders cleanly across Home, Library, and Game Details.
    cx.dispatch_action(handle, gamepad::Back);
    wait_for(cx, |cx| {
        let bp = &irori_ui::backend(cx).settings.app().big_picture;
        bp.backdrop_blur.as_deref() == Some("soft") && bp.backdrop_opacity == Some(56)
    });

    // Render Home, Library, and Game Details with the persisted blur/opacity settings.
    draw_window(cx, handle); // Home
    view.update(cx, |v, cx| v.set_tab(Tab::Library, cx));
    draw_window(cx, handle); // Library
    view.update(cx, |v, cx| v.open_page(GameId::new(Runner::Gog, "a"), cx));
    draw_window(cx, handle);
    cx.read(|cx| assert!(view.read(cx).page.is_some(), "Game Details must render"));
}

#[gpui_kit::test]
fn quick_access_mouse_tab_click_switches_tab_without_double_lease_panic(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);

    // Open Quick Access on Menu tab.
    cx.dispatch_action(handle, gamepad::Menu);
    cx.read(|cx| {
        assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 }));
        assert_eq!(view.read(cx).quick_tab(cx), QuickTab::Menu);
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    };

    // Wait for the drawer slide-in animation (`bp-menu-in`) to settle on-screen.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut prev_bounds: Option<Bounds<_>> = None;
    loop {
        draw(&mut vcx);
        let cur = vcx.debug_bounds("bp-qa-tab-Performance");
        if let Some(b) = cur
            && b.size.width > px(0.0)
            && b.size.height > px(0.0)
            && b.left() >= px(0.0)
            && b.right() <= px(1280.0)
            && b.top() >= px(0.0)
            && b.bottom() <= px(800.0)
            && prev_bounds == Some(b)
        {
            break;
        }
        prev_bounds = cur;
        assert!(
            Instant::now() < deadline,
            "timed out waiting for #bp-qa-tab-Performance to settle on-screen"
        );
        std::thread::sleep(Duration::from_millis(30));
    }

    let click_tab = |vcx: &mut VisualTestContext, tab: QuickTab| {
        draw(vcx);
        let sel = match tab {
            QuickTab::Menu => "bp-qa-tab-Menu",
            QuickTab::Performance => "bp-qa-tab-Performance",
            QuickTab::Audio => "bp-qa-tab-Audio",
            QuickTab::Controllers => "bp-qa-tab-Controllers",
            QuickTab::System => "bp-qa-tab-System",
        };
        let bounds = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("missing rendered bounds for {sel}"));
        assert!(
            bounds.size.width > px(0.0)
                && bounds.size.height > px(0.0)
                && bounds.right() <= px(1280.0)
                && bounds.bottom() <= px(800.0),
            "{sel} not on-screen: {bounds:?}"
        );
        vcx.simulate_click(bounds.center(), Modifiers::none());
        vcx.run_until_parked();
        draw(vcx);
    };

    // Click each visible tab with the mouse: Performance first (reproduces #1081 double lease),
    // then Audio, Controllers, System, and back to Menu.
    for expected in [
        QuickTab::Performance,
        QuickTab::Audio,
        QuickTab::Controllers,
        QuickTab::System,
        QuickTab::Menu,
    ] {
        click_tab(&mut vcx, expected);
        cx.read(|cx| {
            assert_eq!(view.read(cx).quick_tab(cx), expected);
            assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 }));
        });
    }

    // Double-click the currently active tab (Menu): idempotent, no panic, stays on Menu ix 0.
    click_tab(&mut vcx, QuickTab::Menu);
    click_tab(&mut vcx, QuickTab::Menu);
    cx.read(|cx| {
        assert_eq!(view.read(cx).quick_tab(cx), QuickTab::Menu);
        assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 0 }));
    });

    // Focus must remain on BigPictureView so gamepad actions keep working immediately after mouse clicks.
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Menu { ix: 1 })));
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, None));
}

struct StubAddonView;

impl gpui_kit::Render for StubAddonView {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::InteractiveElement::id(div(), "stub-bp-addon-view")
    }
}

#[gpui_kit::test]
fn extension_shelves_and_packs_pane_navigate_and_respect_safe_mode(cx: &mut TestAppContext) {
    use irori_ui::hooks::{AddonBpShelf, AddonBpShelfEntry, AddonsHooks, Hooks};

    let (_guard, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);

    // Baseline without hooks: only Installed shelf, zero extension shelves.
    cx.read(|cx| {
        assert!(!irori_ui_bigpicture::pack_runtime::has_bigpicture_shelf_extension(cx));
        let kinds: Vec<crate::model::RowKind> =
            view.read(cx).rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, vec![crate::model::RowKind::Installed]);
    });

    // Install AddonsHooks supplying a bigpicture_shelf, bp_packs_panel, and trial_bar_view.
    cx.update(|cx| {
        let mut hooks = cx.try_global::<Hooks>().cloned().unwrap_or_default();
        hooks.addons = AddonsHooks {
            packs_settings_panel: Some(Arc::new(|_, cx| cx.new(|_| StubAddonView).into())),
            bp_extension_shelves: Some(Arc::new(|_| {
                vec![AddonBpShelf {
                    extension_id: "community.hltb".into(),
                    title: "Short Games".into(),
                    entries: vec![AddonBpShelfEntry {
                        runner: "gog".into(),
                        app_name: "b".into(),
                        subtitle: Some("3h".into()),
                    }],
                }]
            })),
            bp_packs_panel: Some(Arc::new(|_, cx| cx.new(|_| StubAddonView).into())),
            trial_bar_view: Some(Arc::new(|_, cx| Some(cx.new(|_| StubAddonView).into()))),
            ..Default::default()
        };
        cx.set_global(hooks);
    });

    // Render updates extension shelves reactively without blocking.
    draw_window(cx, handle);
    cx.read(|cx| {
        let kinds: Vec<crate::model::RowKind> =
            view.read(cx).rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                crate::model::RowKind::Installed,
                crate::model::RowKind::ExtensionShelf {
                    extension_id: "community.hltb".into(),
                    title: "Short Games".into(),
                },
            ]
        );
    });

    // Controller trigger steps cleanly onto the extension shelf and focuses Bravo; LB/RB tabs still work.
    cx.dispatch_action(handle, gamepad::NextTrigger);
    assert_eq!(focused_title(&view, cx), "Bravo");
    cx.dispatch_action(handle, gamepad::NextPage);
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Library));
    cx.dispatch_action(handle, gamepad::PrevPage);
    cx.read(|cx| assert_eq!(view.read(cx).tab, Tab::Home));

    // Compact 1280x800 (< COMPACT_BELOW = 40.0) renders extension shelves and Appearance Packs pane cleanly.
    set_bp_scale(cx, handle, 175);
    view.update(cx, |v, cx| v.open_editor(cx));
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::NextTrigger);
    draw_window(cx, handle);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(
            v.look.editor.as_ref().map(|e| e.pane),
            Some(super::editor::EditorPane::Packs)
        );
        assert!(v.packs.bp_packs_panel.is_some());
    });
    cx.dispatch_action(handle, gamepad::Down);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).look.editor.as_ref().map(|e| e.packs_ix),
            Some(1)
        );
    });
    cx.dispatch_action(handle, gamepad::PrevTrigger);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).look.editor.as_ref().map(|e| e.pane),
            Some(super::editor::EditorPane::Settings)
        );
    });
    cx.dispatch_action(handle, gamepad::Back);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.look.editor.is_none());
        assert!(v.packs.bp_packs_panel.is_none());
    });

    // Safe-mode suppression immediately clears extension shelves and suppresses new ones.
    cx.update(|cx| {
        irori_ui::backend(cx).ext_host.set_suppressed(true);
    });
    draw_window(cx, handle);
    cx.read(|cx| {
        let kinds: Vec<crate::model::RowKind> =
            view.read(cx).rows.iter().map(|r| r.kind.clone()).collect();
        assert_eq!(kinds, vec![crate::model::RowKind::Installed]);
    });
    cx.update(|cx| {
        irori_ui::backend(cx).ext_host.set_suppressed(false);
    });
}

#[gpui_kit::test]
fn packs_tab_hidden_when_no_packs_or_slots_exist(cx: &mut TestAppContext) {
    use irori_ui::hooks::{AddonsHooks, Hooks};

    let (_guard, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    // Even if packs_settings_panel / bp_packs_panel hooks are registered, no
    // installed packs, trial bar, or pack slots means the Packs tab stays hidden.
    cx.update(|cx| {
        let mut hooks = cx.try_global::<Hooks>().cloned().unwrap_or_default();
        hooks.addons = AddonsHooks {
            packs_settings_panel: Some(Arc::new(|_, cx| cx.new(|_| StubAddonView).into())),
            bp_packs_panel: Some(Arc::new(|_, cx| cx.new(|_| StubAddonView).into())),
            ..Default::default()
        };
        cx.set_global(hooks);
    });

    view.update(cx, |v, cx| v.open_editor(cx));
    draw_window(cx, handle);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.packs.show_packs_tab(cx));
        assert_eq!(
            v.look.editor.as_ref().map(|e| e.pane),
            Some(super::editor::EditorPane::Settings)
        );
    });
    // NextTrigger must NOT switch to an empty Packs pane.
    cx.dispatch_action(handle, gamepad::NextTrigger);
    draw_window(cx, handle);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).look.editor.as_ref().map(|e| e.pane),
            Some(super::editor::EditorPane::Settings)
        );
    });
}

#[gpui_kit::test]
fn cover_shape_changes_tile_aspect_across_showcase_dock_cinema_crossbar(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    use crate::theme::CoverShape;

    let (_guard, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    let mut vcx = VisualTestContext::from_window(handle, cx);

    let measure_ratio = |vcx: &mut VisualTestContext,
                         layout: HomeLayout,
                         shape: CoverShape,
                         sel: &'static str|
     -> f32 {
        view.update(vcx, |v, cx| {
            v.look.layout = layout;
            v.look.layout_explicit = true;
            v.look.theme.covers.shape = shape;
            cx.notify();
        });
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let b = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("missing rendered bounds for {sel} in {layout:?}/{shape:?}"));
        assert!(b.size.width > px(0.0) && b.size.height > px(0.0));
        f32::from(b.size.height) / f32::from(b.size.width)
    };

    for (layout, sel, auto_expected) in [
        (HomeLayout::Showcase, "bp-showcase-tile-0", 0.5625_f32),
        (HomeLayout::Dock, "bp-dock-tile-ix-0", 1.0_f32),
        (HomeLayout::Cinema, "bp-cover-focused", 0.5625_f32),
        (HomeLayout::Crossbar, "bp-crossbar-thumb-0", 1.5_f32),
    ] {
        let r_auto = measure_ratio(&mut vcx, layout, CoverShape::Auto, sel);
        let r_portrait = measure_ratio(&mut vcx, layout, CoverShape::Portrait, sel);
        let r_square = measure_ratio(&mut vcx, layout, CoverShape::Square, sel);
        let r_landscape = measure_ratio(&mut vcx, layout, CoverShape::Landscape, sel);

        assert!(
            r_portrait > r_square * 1.2,
            "{layout:?}: Portrait ({r_portrait}) should be taller than Square ({r_square})"
        );
        assert!(
            r_square > r_landscape * 1.2,
            "{layout:?}: Square ({r_square}) should be taller than Landscape ({r_landscape})"
        );
        assert!(
            (r_auto - auto_expected).abs() < 0.2,
            "{layout:?}: Auto ({r_auto}) should match layout default ({auto_expected})"
        );
    }
}

#[gpui_kit::test]
fn appearance_reset_to_defaults_stays_within_editor_bounds_when_focused(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (w, h) in [
        (800., 540.),
        (1280., 720.),
        (1280., 800.),
        (1366., 768.),
        (1920., 1080.),
        (2560., 720.),
    ] {
        cx.simulate_window_resize(handle, size(px(w), px(h)));
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            let settings = irori_ui::models(cx).settings.clone();
            settings.update(cx, |s, cx| {
                let mut app = (*s.app).clone();
                app.ui.reduce_motion = true;
                s.app = Arc::new(app);
                cx.notify();
            });
            view.update(cx, |v, cx| {
                v.open_editor(cx);
                if let Some(ed) = v.look.editor.as_mut() {
                    let last = ed.rows().len().saturating_sub(1);
                    ed.ix = last;
                }
                cx.notify();
            });
            w.refresh();
            let _ = w.draw(cx);
        });
        let container = vcx
            .debug_bounds("bp-editor-rows")
            .expect("bp-editor-rows container rendered");
        let focused = vcx
            .debug_bounds("bp-editor-row-focused")
            .expect("focused Reset to defaults row rendered");
        assert!(
            focused.bottom() <= container.bottom() + px(1.0),
            "Reset to defaults row ({focused:?}) clipped below editor container ({container:?})"
        );
    }
}

#[gpui_kit::test]
fn preview_video_backdrop_restricted_to_home_tab_only(cx: &mut TestAppContext) {
    let (_guard, _power, _handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);

    // Home tab allows widescreen backdrop preview video.
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.tab, super::Tab::Home);
        assert!(v.page.is_none());
        assert!(v.backdrop_allows_video(true));
    });

    // Library tab disallows backdrop preview video.
    view.update(cx, |v, cx| {
        v.set_tab(super::Tab::Library, cx);
    });
    cx.read(|cx| {
        assert!(!view.read(cx).backdrop_allows_video(true));
    });

    // Game Page disallows backdrop preview video even when opened from Home.
    view.update(cx, |v, cx| {
        v.set_tab(super::Tab::Home, cx);
        let id = v.tab_game().unwrap().id();
        v.open_page(id, cx);
    });
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(v.page.is_some());
        assert!(!v.backdrop_allows_video(true));
    });
}

#[gpui_kit::test]
fn game_page_tabs_render_inside_top_bar_without_overlapping_clock(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280.0, 800.0, vec![]);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let id = v.tab_game().unwrap().id();
            v.open_page(id, cx);
            if let Some(p) = v.page.as_mut() {
                p.extras.achievements = Some(irori_services::GameAchievements {
                    unlocked: 12,
                    total: 26,
                    ..Default::default()
                });
                p.extras.news = Some(irori_services_discover::GameNewsResult {
                    items: vec![irori_services_discover::SteamNewsItem {
                        gid: "n1".into(),
                        appid: 1234,
                        title: "Update 1.0".into(),
                        url: String::new(),
                        is_external_url: false,
                        author: String::new(),
                        contents: "Patch details".into(),
                        feedlabel: String::new(),
                        feedname: String::new(),
                        date: 1_700_000_000,
                        tags: Vec::new(),
                        kind: irori_services_discover::NewsKind::PatchNotes,
                    }],
                    ..Default::default()
                });
            }
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    let top_bar = vcx.debug_bounds("bp-top-bar").expect("top bar rendered");
    let tabs = vcx
        .debug_bounds("bp-hero-tab-bar")
        .expect("hero tabs rendered in top bar");
    let clock = vcx.debug_bounds("bp-clock").expect("clock rendered");
    assert!(
        tabs.top() >= top_bar.top() - px(1.0) && tabs.bottom() <= top_bar.bottom() + px(1.0),
        "hero tabs ({tabs:?}) must sit inside top bar ({top_bar:?})"
    );
    assert!(
        tabs.right() <= clock.left() + px(1.0),
        "hero tabs ({tabs:?}) must not overlap clock ({clock:?})"
    );
}

#[gpui_kit::test]
fn appearance_live_preview_replaces_the_editor_instead_of_stacking(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 800., 540., vec![]);
    draw_window(cx, handle);
    assert!(
        VisualTestContext::from_window(handle, cx)
            .debug_bounds("bp-home-tabs")
            .is_some()
    );
    view.update(cx, |v, cx| v.open_editor(cx));
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| assert!(view.read(cx).look.visual_picker_snapshot.is_some()));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    assert!(vcx.debug_bounds("bp-editor-rows").is_none());
    assert!(vcx.debug_bounds("bp-home-tabs").is_none());
    cx.dispatch_action(handle, gamepad::Back);
    cx.dispatch_action(handle, gamepad::Back);
    draw_window(cx, handle);
    assert!(
        VisualTestContext::from_window(handle, cx)
            .debug_bounds("bp-home-tabs")
            .is_some()
    );
}

#[gpui_kit::test]
fn appearance_dismissing_preview_restores_the_draft_and_redo(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    view.update(cx, |v, cx| v.open_editor(cx));
    let layout =
        |cx: &TestAppContext| cx.read(|cx| view.read(cx).look.editor.as_ref().unwrap().layout);
    let original = layout(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Confirm);
    let chosen = layout(cx);
    assert_ne!(chosen, original);
    cx.dispatch_action(handle, gamepad::PrevPage);
    assert_eq!(layout(cx), original);
    for outside in [false, true] {
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.dispatch_action(handle, gamepad::Right);
        assert_ne!(layout(cx), original);
        if outside {
            view.update(cx, |v, cx| v.close_picker(cx));
        } else {
            cx.dispatch_action(handle, gamepad::Back);
        }
        assert_eq!(layout(cx), original);
        cx.read(|cx| {
            let look = &view.read(cx).look;
            assert!(look.visual_picker_snapshot.is_none());
            let ed = look.editor.as_ref().unwrap();
            assert_eq!((ed.history.len(), ed.undone.len()), (0, 1));
            assert_eq!(ed.rows().get(ed.ix), Some(&EditorRow::Layout));
        });
    }
    cx.dispatch_action(handle, gamepad::NextPage);
    assert_eq!(layout(cx), chosen);
}

#[gpui_kit::test]
fn appearance_preview_cannot_evict_the_oldest_undo_step(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    view.update(cx, |v, cx| {
        v.open_editor(cx);
        let ed = v.look.editor.as_mut().unwrap();
        assert_eq!(ed.rows()[ed.ix], EditorRow::Layout);
        for _ in 0..100 {
            ed.record(false, |s| s.expand_focused_cover = !s.expand_focused_cover);
        }
    });
    let history = |cx: &TestAppContext| {
        cx.read(|cx| view.read(cx).look.editor.as_ref().unwrap().history.clone())
    };
    let original = history(cx);
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::Right);
    cx.dispatch_action(handle, gamepad::Back);
    assert!(history(cx) == original);
}

#[gpui_kit::test]
fn appearance_eight_layouts_fit_and_return_to_the_same_row(cx: &mut TestAppContext) {
    use crate::layout::HomeLayout;
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    cx.update(|cx| cx.set_reduce_motion(true));
    view.update(cx, |v, cx| {
        v.open_editor(cx);
        v.look.editor.as_mut().unwrap().layout = HomeLayout::Cinema;
    });
    for (w, h) in [
        (800., 540.),
        (1280., 800.),
        (1920., 1080.),
        (2520., 1080.),
        (2560., 720.),
        (3840., 2160.),
    ] {
        cx.simulate_window_resize(handle, size(px(w), px(h)));
        cx.dispatch_action(handle, gamepad::Confirm);
        for (idx, expected) in HomeLayout::VISIBLE.into_iter().enumerate() {
            if idx > 0 {
                cx.dispatch_action(handle, gamepad::Right);
            }
            draw_window(cx, handle);
            cx.read(|cx| assert_eq!(view.read(cx).look.layout(), expected));
            let mut vcx = VisualTestContext::from_window(handle, cx);
            let panel = vcx.debug_bounds("bp-visual-picker").expect("drawer");
            let card = vcx
                .debug_bounds("bp-editor-choice-focused")
                .expect("focused sample");
            assert!(
                panel.top() >= px(0.) && panel.bottom() <= px(h + 1.),
                "{w} {panel:?}"
            );
            assert!(
                panel.left() >= px(0.) && panel.right() <= px(w + 1.),
                "{w} {panel:?}"
            );
            assert!(
                card.left() >= panel.left()
                    && card.right() <= panel.right()
                    && card.top() >= panel.top()
                    && card.bottom() <= panel.bottom(),
                "{w} {idx} {card:?} {panel:?}"
            );
        }
        cx.dispatch_action(handle, gamepad::Back);
        cx.read(|cx| {
            let ed = view.read(cx).look.editor.as_ref().unwrap();
            assert_eq!(ed.layout, HomeLayout::Cinema);
            assert_eq!(ed.rows()[ed.ix], EditorRow::Layout);
            assert!(ed.history.is_empty());
        });
    }
}

#[gpui_kit::test]
fn small_game_pages_reserve_a_second_row_and_follow_horizontal_rarity_controls(
    cx: &mut TestAppContext,
) {
    for (width, height) in [(800., 540.), (960., 540.), (1024., 576.)] {
        let (_guard, _power, handle, view) = open_at_size(cx, width, height, vec![]);
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.update(|w, cx| {
            view.update(cx, |v, cx| {
                let id = v.tab_game().unwrap().id();
                v.open_page_at(id, true, cx);
                let page = v.page.as_mut().unwrap();
                page.achievement_task = None;
                page.extras.achievement_list = Some(Arc::new(vec![irori_core::Achievement {
                    visible: true,
                    ..Default::default()
                }]));
                page.sync_ach_cache();
                cx.notify();
            });
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let tabs = visual.debug_bounds("bp-hero-tab-bar").unwrap();
        let top = visual.debug_bounds("bp-top-bar").unwrap();
        assert!(tabs.top() >= top.bottom() && tabs.right() <= px(width));
        use irori_ui::gamepad;
        cx.dispatch_action(handle, gamepad::Up);
        cx.dispatch_action(handle, gamepad::Right);
        cx.read(|cx| {
            let p = view.read(cx).page.as_ref().unwrap();
            assert_eq!(p.ach_focus, super::AchFocus::Rail);
            assert_eq!(p.ach_rail_ix, 1);
        });
        cx.dispatch_action(handle, gamepad::Down);
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).page.as_ref().unwrap().ach_focus,
                super::AchFocus::Grid
            )
        });
    }
}

#[path = "community_tests.rs"]
mod community_tests;
