//! Offline GPUI tests for `irori-onboarding`.

use crate::onboarding::{DriveChoice, OnboardingStep};
use crate::{OnboardingEvent, OnboardingView, should_show_onboarding};
use anyhow::bail;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, Keystroke, ParentElement as _, Render, Styled as _,
    Window, WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, RemoveArgs, Runner, Store, StoreAccount,
    UpdateRequest, UserInfo, async_trait,
};
use irori_settings_schema::{LaunchRequest, OpContext};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use irori_core::Paths;
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_settings_schema::DynStore;

struct FakePower;

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async {
            vec![
                (PowerAction::Sleep, Permission::Yes),
                (PowerAction::PowerOff, Permission::Yes),
            ]
        })
    }

    fn perform(&self, _: PowerAction) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

static SHARED_SETTINGS_LOCK: RwLock<()> = RwLock::new(());

pub(crate) fn write_settings_lock() -> std::sync::RwLockWriteGuard<'static, ()> {
    SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    setup_with(cx, Vec::new);
}

pub(crate) fn setup_with(cx: &mut TestAppContext, stores: impl FnOnce() -> Vec<DynStore>) {
    cx.executor().allow_parking();
    static PATHS: Once = Once::new();
    PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&dir));
    });
    let backend = {
        let _guard = SHARED_SETTINGS_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Backend::start_for_tests(|_, _| stores()).expect("backend starts")
    };
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        irori_ui::hooks::install(
            irori_ui::hooks::Hooks {
                open_emulation_setup: Some(Arc::new(|window, cx| {
                    window.open_dialog(cx, |dialog, _, _| dialog.title("Emulation setup"));
                })),
                ..irori_ui::hooks::Hooks::default()
            },
            cx,
        );
    });
}

struct TestStore {
    runner: Runner,
    accounts: Vec<StoreAccount>,
    user: Option<UserInfo>,
}

impl TestStore {
    /// A store nobody is signed in to.
    fn signed_out(runner: Runner) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: Vec::new(),
            user: None,
        })
    }

    /// A store with one signed-in account.
    fn signed_in(runner: Runner, name: &str) -> DynStore {
        Arc::new(Self {
            runner,
            accounts: vec![StoreAccount {
                slot: MAIN_ACCOUNT.into(),
                account_id: "1".into(),
                display_name: name.into(),
                signed_in: true,
                games: 8,
                ..Default::default()
            }],
            user: None,
        })
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for TestStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        self.user.clone().or_else(|| {
            self.accounts
                .iter()
                .find(|a| a.signed_in)
                .map(|a| UserInfo {
                    account_id: a.account_id.clone(),
                    display_name: a.display_name.clone(),
                })
        })
    }
    fn accounts(&self) -> Vec<StoreAccount> {
        self.accounts.clone()
    }
    fn can_add_account(&self) -> bool {
        !self.accounts.is_empty()
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("unused")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        Vec::new()
    }
    fn game(&self, _: &str) -> Option<Arc<GameInfo>> {
        None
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
        bail!("unused")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("unused")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("unused")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("unused")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("unused")
    }
}

struct RootShell {
    child: Option<gpui_kit::AnyView>,
}

impl Render for RootShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full();
        if let Some(child) = &self.child {
            root = root.child(child.clone());
        }
        root
    }
}

fn open_root_window<V: Render + 'static>(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (VisualTestContext, Entity<V>) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let mut inner: Option<Entity<V>> = None;
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let child = cx.new(|cx| build(window, cx));
            inner = Some(child.clone());
            let shell = cx.new(|_| RootShell {
                child: Some(child.into()),
            });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("root window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    (vcx, inner.expect("child entity created"))
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    draw(vcx);
}

fn assert_within_viewport(
    vcx: &mut VisualTestContext,
    selector: &'static str,
    max_w: f32,
    max_h: f32,
) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} must be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{selector} has empty bounds: {bounds:?}"
    );
    assert!(
        bounds.right() <= px(max_w + 2.0),
        "{selector} overflows right edge ({max_w}): {bounds:?}"
    );
    assert!(
        bounds.bottom() <= px(max_h + 2.0),
        "{selector} overflows bottom edge ({max_h}): {bounds:?}"
    );
}

#[gpui_kit::test]
fn onboarding_walks_to_the_library(cx: &mut TestAppContext) {
    setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&view, move |_, e: &OnboardingEvent, _| {
            sink.borrow_mut().push(*e)
        })
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| should_show_onboarding(cx)));

    let expected = [
        OnboardingStep::Sources,
        OnboardingStep::InstallFolder,
        OnboardingStep::Done,
    ];
    for step in expected {
        assert_eq!(vcx.update(|_, cx| view.read(cx).step()), step);
        click(&mut vcx, "onboarding-next");
    }
    assert_eq!(*events.borrow(), vec![OnboardingEvent::Finished]);
    assert!(!vcx.update(|_, cx| should_show_onboarding(cx)));
}

#[gpui_kit::test]
fn onboarding_selects_detected_drive(cx: &mut TestAppContext) {
    setup(cx);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut v = OnboardingView::with_heroic(false, window, cx);
                v.set_drives(vec![
                    crate::onboarding::DriveChoice {
                        label: "/ · System".into(),
                        path: "/home/test/Games/Irori".into(),
                        free: Some(100 * 1024 * 1024 * 1024),
                        total: Some(500 * 1024 * 1024 * 1024),
                        is_default: true,
                    },
                    crate::onboarding::DriveChoice {
                        label: "/mnt/Games".into(),
                        path: "/mnt/Games/Games/Irori".into(),
                        free: Some(400 * 1024 * 1024 * 1024),
                        total: Some(1000 * 1024 * 1024 * 1024),
                        is_default: false,
                    },
                ]);
                v
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::InstallFolder
    );
    click(&mut vcx, "onboarding-drive-1");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).install_path.clone()),
        "/mnt/Games/Games/Irori"
    );
}

#[gpui_kit::test]
fn onboarding_step2_shows_all_stores_rom_shortcut_and_steam_local_as_logged_out(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    // Steam local sentinel: account_id = "local", display_name = "", no signed-in account.
    let steam_local_sentinel: DynStore = Arc::new(TestStore {
        runner: Runner::Steam,
        accounts: Vec::new(),
        user: Some(UserInfo {
            account_id: "local".into(),
            display_name: String::new(),
        }),
    });
    setup_with(cx, move || {
        vec![
            steam_local_sentinel,
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
        ]
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Onboarding opens directly on Sources (Step 1).
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::Sources
    );

    // Item 1: Steam local sentinel must NOT appear as "Signed in"; Log in stays visible.
    assert!(
        vcx.debug_bounds("login-steam").is_some(),
        "Steam local sentinel must keep the Log in button in Step 2"
    );
    assert!(
        vcx.debug_bounds("onboarding-steam-signed-in").is_none(),
        "Steam local sentinel must not display the Signed in tag"
    );

    // Item 2: Both enabled and opt-in stores appear directly without a collapsed "More stores" toggle.
    assert!(
        vcx.debug_bounds("onboarding-more-stores").is_none(),
        "More stores toggle should be removed"
    );
    assert!(
        vcx.debug_bounds("login-gog").is_some(),
        "GOG should appear directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("login-zoom").is_some(),
        "ZOOM Platform should appear directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("login-itch").is_some(),
        "itch.io should appear enabled directly in Step 2"
    );
    assert!(
        vcx.debug_bounds("enable-login-xbox").is_some(),
        "opt-in Xbox should appear directly in Step 2"
    );

    // Item 5: Emulation / ROM setup shortcut renders even when no ROM folders are detected.
    assert_eq!(vcx.update(|_, cx| view.read(cx).rom_systems), 0);
    assert!(
        vcx.debug_bounds("onboarding-emulation-setup").is_some(),
        "ROM/emulation setup shortcut should render even with zero auto-detected ROMs"
    );
    click(&mut vcx, "onboarding-emulation-setup");
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking emulation shortcut should open the emulation setup dialog"
    );
    vcx.update(|window, cx| window.close_dialog(cx));
    vcx.run_until_parked();

    // Advance to Done (Step 4) without finishing (avoid writing onboarding-done marker)
    // and verify Steam local sentinel is not counted as signed in.
    click(&mut vcx, "onboarding-next");
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step()),
        OnboardingStep::Done
    );
    assert!(
        vcx.update(|_, cx| {
            crate::onboarding::signed_in_store_names(&view.read(cx).stores).is_empty()
        }),
        "Steam local sentinel must not appear as signed in on Step 4"
    );
}

#[gpui_kit::test]
fn onboarding_keeps_footer_visible_and_scrolls_body_in_compact_windows(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};

    setup(cx);
    for (label, width, height) in [("compact-wide", 1024., 500.), ("window-min", 800., 540.)] {
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.set_rem_size(px(18.));
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
        };
        draw(&mut vcx);

        let next = vcx
            .debug_bounds("onboarding-next")
            .unwrap_or_else(|| panic!("{label}: onboarding-next rendered"));
        let skip = vcx
            .debug_bounds("onboarding-skip")
            .unwrap_or_else(|| panic!("{label}: onboarding-skip rendered"));
        let body = vcx
            .debug_bounds("onboarding-body")
            .unwrap_or_else(|| panic!("{label}: onboarding-body rendered"));
        let title_bar_h = 2.55 * 18.;
        let content_h = height - title_bar_h;
        assert!(
            f32::from(next.bottom()) <= content_h + 0.5,
            "{label}: onboarding-next clipped below content area ({next:?}, content_h {content_h})"
        );
        assert!(
            f32::from(skip.bottom()) <= content_h + 0.5,
            "{label}: onboarding-skip clipped below content area ({skip:?}, content_h {content_h})"
        );
        assert!(
            body.bottom() <= next.top(),
            "{label}: onboarding-body must stay above footer ({body:?} vs {next:?})"
        );

        // Step 1 (Sources) overflows compact windows and must scroll
        // cleanly down to Emulation & ROMs and Locate launcher.
        for _ in 0..12 {
            vcx.simulate_event(ScrollWheelEvent {
                position: body.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-160.))),
                ..Default::default()
            });
            draw(&mut vcx);
        }
        let emu_after = vcx
            .debug_bounds("onboarding-emulation-setup")
            .unwrap_or_else(|| panic!("{label}: step 1 emulation button rendered"));
        let locate_after = vcx
            .debug_bounds("onboarding-locate-launcher")
            .unwrap_or_else(|| panic!("{label}: step 1 locate launcher button rendered"));
        assert!(
            f32::from(emu_after.bottom()) <= f32::from(body.bottom()) + 2.,
            "{label}: scrolling must bring emulation setup fully inside body ({emu_after:?} vs {body:?})"
        );
        assert!(
            f32::from(locate_after.bottom()) <= f32::from(body.bottom()) + 2.,
            "{label}: scrolling must bring locate launcher fully inside body ({locate_after:?} vs {body:?})"
        );
    }

    // Large desktop default (1600x1000, ~960px visible after 20px Linux CSD margins)
    // with Heroic detected: Step 1 (Sources) must fit Emulation & ROMs and Locate
    // launcher without clipping or needing to scroll.
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1560.), px(960.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
    };
    draw(&mut vcx);
    let body = vcx
        .debug_bounds("onboarding-body")
        .expect("1600x1000: onboarding-body rendered");
    let emu = vcx
        .debug_bounds("onboarding-emulation-setup")
        .expect("1600x1000: onboarding-emulation-setup rendered");
    let locate = vcx
        .debug_bounds("onboarding-locate-launcher")
        .expect("1600x1000: onboarding-locate-launcher rendered");
    let next = vcx
        .debug_bounds("onboarding-next")
        .expect("1600x1000: onboarding-next rendered");
    assert!(
        f32::from(emu.bottom()) <= f32::from(body.bottom()) + 1.,
        "1600x1000 with Heroic: Emulation & ROMs must not clip below onboarding-body ({emu:?} vs {body:?})"
    );
    assert!(
        f32::from(locate.bottom()) <= f32::from(body.bottom()) + 1.,
        "1600x1000 with Heroic: Locate launcher must not clip below onboarding-body ({locate:?} vs {body:?})"
    );
    assert!(
        f32::from(next.bottom()) <= 960. - 2.55 * 18. + 0.5,
        "1600x1000 with Heroic: footer must stay inside content area ({next:?})"
    );
}

#[gpui_kit::test]
fn getting_started_clicking_default_grid_or_comfortable_marks_look_done(cx: &mut TestAppContext) {
    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::onboarding::hub::GettingStarted::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    // Start from default UiPrefs (Grid + Comfortable) and unconfirmed HubState.
    vcx.update(|window, cx| {
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(!vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look));
    assert!(
        vcx.debug_bounds("hub-look-done").is_some(),
        "Keep defaults button should be visible before confirming look"
    );

    // Clicking Keep defaults marks state.look = true and hides the button.
    click(&mut vcx, "hub-look-done");
    assert!(
        vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look),
        "clicking Keep defaults must mark state.look = true"
    );
    assert!(
        vcx.debug_bounds("hub-look-done").is_none(),
        "Keep defaults button hides once look is confirmed"
    );

    assert!(vcx.debug_bounds("hub-open-view").is_none());
    click(&mut vcx, "hub-look-toggle");
    assert!(vcx.debug_bounds("hub-open-view").is_some());
    click(&mut vcx, "hub-look-toggle");
    assert!(vcx.debug_bounds("hub-open-view").is_none());
    assert!(vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look));

    // Reset HubState and verify clicking Library view also marks state.look = true.
    vcx.update(|window, cx| {
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    assert!(!vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look));
    click(&mut vcx, "hub-open-view");
    assert!(
        vcx.read(|cx| crate::onboarding::hub::hub_state_for_tests(cx).look),
        "opening Library view from Getting started must mark state.look = true"
    );
}

#[gpui_kit::test]
fn getting_started_dialog_scrolls_all_sections_and_expands_at_smaller_interface_size(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Context, IntoElement, Render, Styled as _, Window, div};

    struct EmptyHost;
    impl Render for EmptyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    setup(cx);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(760.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _host) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| EmptyHost)).expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    };

    let ui_100 = irori_settings_schema::settings::UiPrefs {
        font_size: 16.0,
        ..Default::default()
    };
    vcx.update(|window, cx| {
        cx.set_reduce_motion(true);
        irori_ui::theme::apply(&ui_100, None, cx);
        crate::onboarding::hub::reset_hub_state_for_tests(cx);
        crate::open_getting_started(window, cx);
    });
    draw(&mut vcx);

    assert!(
        vcx.debug_bounds("hub-steps-viewport").is_some(),
        "steps viewport must render"
    );
    let tour_100 = vcx
        .debug_bounds("hub-tour")
        .expect("Guided tour footer button must render");
    let close_100 = vcx
        .debug_bounds("hub-close")
        .expect("Done button must render");
    let dialog_100 = vcx
        .debug_bounds("dialog-0")
        .expect("Getting started dialog must render");
    assert!(
        close_100.bottom() <= dialog_100.bottom() && tour_100.bottom() <= dialog_100.bottom(),
        "footer buttons must stay inside dialog bounds: tour={tour_100:?}, close={close_100:?}, dialog={dialog_100:?}"
    );
    assert!(
        dialog_100.bottom() <= px(760.),
        "Getting started dialog must stay inside window height: dialog={dialog_100:?}"
    );

    // All 3 flat sections are visible immediately without expanding/collapsing.
    let viewport_100 = vcx
        .debug_bounds("hub-steps-viewport")
        .expect("steps viewport must render");
    let play_100 = vcx
        .debug_bounds("hub-play")
        .expect("While you play section must render");
    assert!(
        vcx.debug_bounds("hub-play-done").is_some(),
        "While you play confirmation must be visible immediately"
    );
    assert!(
        play_100.bottom() <= viewport_100.bottom() + px(1.),
        "flat 3-step Getting started must fit inside viewport: play={play_100:?}, viewport={viewport_100:?}"
    );

    // Reduce interface size to 88% (14 px base) and reopen the dialog:
    // the dialog remains cleanly inside the window with all 3 rows reachable.
    let mut ui_88 = ui_100.clone();
    ui_88.font_size = 14.0;
    vcx.update(|window, cx| {
        window.close_dialog(cx);
        irori_ui::theme::apply(&ui_88, None, cx);
        crate::open_getting_started(window, cx);
    });
    draw(&mut vcx);

    let dialog_88 = vcx
        .debug_bounds("dialog-0")
        .expect("Getting started dialog must render at 88%");
    assert!(
        dialog_88.bottom() <= px(760.),
        "dialog at 88% must stay inside window height: dialog={dialog_88:?}"
    );
    let viewport_88 = vcx
        .debug_bounds("hub-steps-viewport")
        .expect("steps viewport must render at 88%");
    let play_88 = vcx
        .debug_bounds("hub-play")
        .expect("While you play section must render at 88%");
    assert!(
        play_88.bottom() <= viewport_88.bottom() + px(1.),
        "While you play must remain inside viewport at 88%: play={play_88:?}, viewport={viewport_88:?}"
    );
}

#[gpui_kit::test]
fn onboarding_step2_supports_steam_opt_in_and_store_disconnect(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_in(Runner::Gog, "Alice"),
            TestStore::signed_out(Runner::Legendary),
        ]
    });
    let _settings_guard = SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    cx.update(|cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = false);
    });
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(false, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("onboarding-steam-connect").is_some(),
        "Step 1 exposes 1-click Connect for Steam when steam_local is off"
    );
    assert!(
        vcx.debug_bounds("login-steam").is_some(),
        "Step 2 keeps Log in for Steam when steam_local is off"
    );
    assert!(
        vcx.debug_bounds("onboarding-disconnect-gog").is_some(),
        "signed-in store exposes Disconnect in Step 2"
    );
    assert!(
        vcx.debug_bounds("onboarding-disconnect-all").is_some(),
        "Step 2 exposes Disconnect all when at least one store is connected"
    );

    // Restore shared test setting so parallel tests keep default steam_local = true.
    vcx.update(|_, cx| {
        irori_ui::backend(cx)
            .settings
            .update_app(|s| s.steam_local = true);
    });
}

#[gpui_kit::test]
fn onboarding_step2_keeps_footer_visible_on_compact_window(cx: &mut TestAppContext) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::Xbox),
        ]
    });

    // Non-maximized compact window height (640 px) with Heroic row shown:
    // Skip / Back / Continue must remain inside the viewport without scrolling.
    let compact_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(640.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(compact_opts, cx, |window, cx| {
            cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let skip = vcx.debug_bounds("onboarding-skip").expect("skip button");
    let next = vcx.debug_bounds("onboarding-next").expect("next button");
    assert!(
        skip.bottom() <= px(640.) && next.bottom() <= px(640.),
        "onboarding footer must stay visible without scrolling on compact window: skip={skip:?}, next={next:?}"
    );

    // Tall / maximized window height (1200 px): footer sits right below the card.
    vcx.simulate_resize(size(px(1400.), px(1200.)));
    vcx.run_until_parked();
    let card = vcx
        .debug_bounds("onboarding-card")
        .expect("onboarding card");
    let next_tall = vcx.debug_bounds("onboarding-next").expect("next button");
    assert!(
        next_tall.top() >= card.bottom() && next_tall.top() - card.bottom() < px(64.),
        "on tall windows, footer stays close below the card: card={card:?}, next={next_tall:?}"
    );

    // Step 1 store tiles sit in a 2-column grid (Epic and GOG share the same row).
    let epic = vcx
        .debug_bounds("login-legendary")
        .expect("Epic login button");
    let gog = vcx.debug_bounds("login-gog").expect("GOG login button");
    assert_eq!(
        epic.top(),
        gog.top(),
        "Epic and GOG sit side by side in the 2-column grid"
    );

    // Clicking the named stepper jumps directly to Step 3 (Done).
    click(&mut vcx, "onboarding-step-2");
    assert!(vcx.debug_bounds("onboarding-take-tour").is_some());
    assert!(vcx.debug_bounds("onboarding-getting-started").is_some());
}

#[gpui_kit::test]
fn onboarding_sources_shows_only_detected_launchers_and_locate_button(cx: &mut TestAppContext) {
    use crate::onboarding::launchers::Launcher;

    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
        ]
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                OnboardingView::with_launchers(
                    vec![Launcher::Heroic, Launcher::Faugus, Launcher::Lutris],
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("onboarding-launcher-heroic").is_some());
    assert!(vcx.debug_bounds("onboarding-launcher-faugus").is_some());
    assert!(vcx.debug_bounds("onboarding-launcher-lutris").is_some());
    assert!(
        vcx.debug_bounds("onboarding-launcher-bottles").is_none(),
        "undetected launchers stay hidden so onboarding does not look bloated"
    );
    assert!(
        vcx.debug_bounds("onboarding-locate-launcher").is_some(),
        "discreet locate button is available for custom/portable installs"
    );
}

#[gpui_kit::test]
fn onboarding_revamp_fits_steam_deck_without_scroll_and_spans_orphan_emulation_tile(
    cx: &mut TestAppContext,
) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::GameJolt),
            TestStore::signed_out(Runner::Xbox),
            TestStore::signed_out(Runner::BattleNet),
            TestStore::signed_out(Runner::Psn),
        ]
    });
    // Steam Deck 1280x800 (16:10, ~1240x760 visible after Linux CSD margins) with
    // 2 detected launchers + local Steam + Emulators & ROMs + all 9 stores must fit
    // inside onboarding-body without needing vertical scroll.
    let deck_opts = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let (deck_handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(deck_opts, cx, |window, cx| {
            cx.new(|cx| {
                OnboardingView::with_launchers(
                    vec![
                        crate::onboarding::launchers::Launcher::Heroic,
                        crate::onboarding::launchers::Launcher::Lutris,
                    ],
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut deck = VisualTestContext::from_window(deck_handle, cx);
    deck.update(|window, cx| {
        window.set_rem_size(px(18.));
        window.refresh();
        let _ = window.draw(cx);
    });
    deck.run_until_parked();
    let body = deck
        .debug_bounds("onboarding-body")
        .expect("1280x800: onboarding-body rendered");
    let emu_tile = deck
        .debug_bounds("onboarding-emulation-tile")
        .expect("1280x800: onboarding-emulation-tile rendered");
    let steam_login = deck
        .debug_bounds("login-steam")
        .expect("1280x800: login-steam rendered in Stores grid");
    let psn_login = deck
        .debug_bounds("enable-login-psn")
        .expect("1280x800: enable-login-psn rendered in Stores grid");
    assert!(
        f32::from(emu_tile.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: emulation card must fit without scroll ({emu_tile:?} vs {body:?})"
    );
    assert!(
        f32::from(steam_login.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: Steam store chip must fit without scroll ({steam_login:?} vs {body:?})"
    );
    assert!(
        f32::from(psn_login.bottom()) <= f32::from(body.bottom()) + 1.,
        "1280x800: final store chip (PSN) must fit without scroll ({psn_login:?} vs {body:?})"
    );

    // Desktop 1600x1000 with an odd local-card count (Heroic + Steam + Emulators = 3):
    // Emulators and ROMs must span the full row width (no half-width orphan gap).
    for (w, h) in [(1600., 1000.), (1920., 1080.), (2560., 1080.), (960., 600.)] {
        let opts = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _v) = cx.update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| OnboardingView::with_heroic(true, window, cx))
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let b = vcx
            .debug_bounds("onboarding-body")
            .expect("onboarding-body rendered");
        let emu = vcx
            .debug_bounds("onboarding-emulation-tile")
            .expect("onboarding-emulation-tile rendered");
        assert!(
            f32::from(emu.size.width) >= f32::from(b.size.width) * 0.85,
            "{w}x{h}: trailing emulation tile must span full width, not half ({emu:?} vs {b:?})"
        );
        assert!(
            f32::from(emu.right()) <= f32::from(b.right()) + 1.,
            "{w}x{h}: emulation tile must not overflow horizontally ({emu:?} vs {b:?})"
        );
    }
}

#[gpui_kit::test]
fn found_sources_revamp_has_unique_launcher_ids_all_stores_and_spans_trailing_card(
    cx: &mut TestAppContext,
) {
    setup_with(cx, || {
        vec![
            TestStore::signed_out(Runner::Steam),
            TestStore::signed_out(Runner::Legendary),
            TestStore::signed_out(Runner::Gog),
            TestStore::signed_out(Runner::Nile),
            TestStore::signed_out(Runner::Zoom),
            TestStore::signed_out(Runner::Itch),
            TestStore::signed_out(Runner::GameJolt),
            TestStore::signed_out(Runner::Xbox),
            TestStore::signed_out(Runner::BattleNet),
            TestStore::signed_out(Runner::Psn),
        ]
    });

    for (w, h) in [
        (1280., 800.),
        (1600., 1000.),
        (1920., 1080.),
        (2560., 1080.),
        (960., 600.),
    ] {
        let opts = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(w), px(h)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _view) = cx.update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| {
                    crate::onboarding::found::FoundSourcesView::with_state(
                        vec![
                            crate::onboarding::launchers::Launcher::Heroic,
                            crate::onboarding::launchers::Launcher::Lutris,
                            crate::onboarding::launchers::Launcher::Faugus,
                        ],
                        Some(crate::onboarding::found::Looked {
                            rom_systems: 0,
                            engines: 2,
                        }),
                        window,
                        cx,
                    )
                })
            })
            .expect("window opens")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            window.set_rem_size(px(18.));
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let card = vcx
            .debug_bounds("found-sources-card")
            .expect("found-sources-card rendered");
        let heroic = vcx
            .debug_bounds("found-importer-heroic")
            .expect("Heroic card has unique ID");
        let lutris = vcx
            .debug_bounds("found-importer-lutris")
            .expect("Lutris card has unique ID");
        let faugus = vcx
            .debug_bounds("found-importer-faugus")
            .expect("Faugus card has unique ID");
        let emu = vcx
            .debug_bounds("found-emulation")
            .expect("Emulators and ROMs card rendered");
        let gamejolt = vcx
            .debug_bounds("found-enable-login-gamejolt")
            .expect("Game Jolt included in Stores grid");
        let battlenet = vcx
            .debug_bounds("found-login-battlenet")
            .expect("Battle.net included in Stores grid");
        let pc = vcx
            .debug_bounds("found-pc-launchers")
            .expect("PC launchers footer strip rendered");

        assert!(
            heroic.origin != lutris.origin && lutris.origin != faugus.origin,
            "{w}x{h}: launcher cards must render at distinct positions ({heroic:?}, {lutris:?}, {faugus:?})"
        );
        assert!(
            f32::from(emu.size.width) >= f32::from(card.size.width) * 0.85,
            "{w}x{h}: odd trailing emulation card must span full row ({emu:?} vs {card:?})"
        );
        assert!(
            f32::from(gamejolt.right()) <= f32::from(card.right()) + 1.,
            "{w}x{h}: Game Jolt store chip must stay within card ({gamejolt:?} vs {card:?})"
        );
        assert!(
            f32::from(battlenet.right()) <= f32::from(card.right()) + 1.,
            "{w}x{h}: Battle.net store chip must stay within card ({battlenet:?} vs {card:?})"
        );
        assert!(
            f32::from(pc.right()) <= f32::from(card.right()) + 1.,
            "{w}x{h}: PC launchers strip must stay within card ({pc:?} vs {card:?})"
        );
    }
}

#[gpui_kit::test]
fn pass2_onboarding_all_steps_clicks_and_visible_footer_narrow_960x600(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();

    let (mut vcx, view) = open_root_window(cx, 960., 600., |window, cx| {
        let mut v = OnboardingView::with_heroic(true, window, cx);
        v.seed_drives_for_test(
            vec![
                DriveChoice {
                    label: "/ · System".into(),
                    path: "/tmp/irori-sys".into(),
                    free: Some(120 * 1024 * 1024 * 1024),
                    total: Some(500 * 1024 * 1024 * 1024),
                    is_default: true,
                },
                DriveChoice {
                    label: "/mnt/Games".into(),
                    path: "/tmp/irori-games".into(),
                    free: Some(600 * 1024 * 1024 * 1024),
                    total: Some(1000 * 1024 * 1024 * 1024),
                    is_default: false,
                },
            ],
            cx,
        );
        v
    });

    let finished = Rc::new(std::cell::Cell::new(false));
    let finished_sink = Rc::clone(&finished);
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &OnboardingEvent, _| {
            if *e == OnboardingEvent::Finished {
                finished_sink.set(true);
            }
        })
    });

    // Step 1: Sources — card and footer controls fit inside 960x600.
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Sources
    );
    assert!(vcx.debug_bounds("onboarding-launcher-heroic").is_some());
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-skip", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);

    // Advance to Step 2: InstallFolder — select secondary drive and verify Back + Next stay visible.
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::InstallFolder
    );
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-back", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-drive-1", 960., 600.);
    click(&mut vcx, "onboarding-drive-1");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).install_path_for_test().to_string()),
        "/tmp/irori-games"
    );

    // Back returns to Sources, then Next -> Next walks to Done.
    click(&mut vcx, "onboarding-back");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Sources
    );
    click(&mut vcx, "onboarding-next");
    click(&mut vcx, "onboarding-next");
    assert_eq!(
        vcx.update(|_, cx| view.read(cx).step_for_test()),
        OnboardingStep::Done
    );
    assert_within_viewport(&mut vcx, "onboarding-body", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-back", 960., 600.);
    assert_within_viewport(&mut vcx, "onboarding-next", 960., 600.);

    // Finish emits OnboardingEvent::Finished (also verify keyboard Enter works or click Next).
    let marker = irori_core::Paths::get().state_dir().join("onboarding-done");
    let had_marker = marker.exists();
    let _ = Keystroke::parse("enter");
    click(&mut vcx, "onboarding-next");
    assert!(
        finished.get(),
        "finishing onboarding emits OnboardingEvent::Finished"
    );
    if !had_marker {
        let _ = std::fs::remove_file(&marker);
    }
}

#[gpui_kit::test]
fn onboarding_gdrive_step_hides_without_oauth_and_applies_safe_defaults(cx: &mut TestAppContext) {
    use irori_settings_schema::{CopyMode, CopyPrefs, SyncMode};

    setup(cx);
    let _lock = write_settings_lock();
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.sync.mode = SyncMode::Off;
            s.sync.copies = CopyPrefs::default();
            s.game.ludusavi_auto_backup = false;
        });
    });

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(800.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let mut out: Option<Entity<OnboardingView>> = None;
        let (h, _) = gpui_kit::open_window(options, cx, |window, cx| {
            let v = cx.new(|cx| OnboardingView::with_launchers(Vec::new(), window, cx));
            out = Some(v.clone());
            cx.new(|cx| Root::new(v, window, cx))
        })
        .expect("open onboarding window");
        (h, out.expect("view"))
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
    };

    // 1. Without OAuth credentials, Onboarding keeps the existing 3-step flow
    //    and skips GoogleDrive completely.
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_gdrive_oauth_configured_for_test(false, cx)
        });
    });
    draw(&mut vcx);
    assert_eq!(vcx.read(|cx| view.read(cx).steps().len()), 3);
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.next(cx); // -> InstallFolder
            v.next(cx); // -> Done
        });
    });
    assert_eq!(
        vcx.read(|cx| view.read(cx).step_for_test()),
        OnboardingStep::Done
    );
    draw(&mut vcx);
    assert!(vcx.debug_bounds("onboarding-summary-gdrive").is_none());

    // 2. With OAuth credentials configured, GoogleDrive appears before Done.
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_gdrive_oauth_configured_for_test(true, cx);
            v.set_gdrive_signed_in_for_test(None, cx);
        });
    });
    assert_eq!(vcx.read(|cx| view.read(cx).steps().len()), 4);
    assert_eq!(
        vcx.read(|cx| view.read(cx).step_for_test()),
        OnboardingStep::GoogleDrive
    );
    draw(&mut vcx);

    // Before login: read-only preview shown, zero live controls, no duplicate footer Skip.
    assert!(vcx.debug_bounds("onboarding-gdrive-step").is_some());
    assert!(vcx.debug_bounds("onboarding-gdrive-signed-out").is_some());
    assert!(vcx.debug_bounds("onboarding-gdrive-preview").is_some());
    assert!(vcx.debug_bounds("onboarding-gdrive-controls").is_none());
    assert!(vcx.debug_bounds("onboarding-skip").is_none());

    // After sign-in succeeds: switches to live controls (Backups Active, Saves/Screenshots Off).
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.set_gdrive_signed_in_for_test(Some("gamer@example.com".into()), cx);
        });
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("onboarding-gdrive-connected").is_some());
    assert!(vcx.debug_bounds("onboarding-gdrive-controls").is_some());
    assert!(vcx.debug_bounds("onboarding-gdrive-preview").is_none());

    // Continuing to Done persists SyncMode::GoogleDrive + copies.backups = Automatic
    // while keeping saves and screenshots Off.
    vcx.update(|_, cx| {
        view.update(cx, |v, cx| v.next(cx));
    });
    assert_eq!(
        vcx.read(|cx| view.read(cx).step_for_test()),
        OnboardingStep::Done
    );
    draw(&mut vcx);
    assert!(vcx.debug_bounds("onboarding-summary-gdrive").is_some());
    vcx.read(|cx| {
        let app = irori_ui::backend(cx).settings.app();
        assert_eq!(app.sync.mode, SyncMode::GoogleDrive);
        assert_eq!(app.sync.copies.backups, CopyMode::Automatic);
        assert_eq!(app.sync.copies.saves, CopyMode::Off);
        assert_eq!(app.sync.copies.screenshots, CopyMode::Off);
        assert!(!app.game.ludusavi_auto_backup);
    });

    // Reset global settings for sibling tests.
    cx.update(|cx| {
        irori_ui::backend(cx).settings.update_app(|s| {
            s.sync.mode = SyncMode::Off;
            s.sync.copies = CopyPrefs::default();
            s.game.ludusavi_auto_backup = false;
        });
    });
}
