//! Offline GPUI tests for `irori-feature-mods`.

use crate::mod_store::{
    CatalogViewMode, HERO_LEFT_SCRIM_STOP, HERO_RIGHT_SCRIM_STOP, ModStoreSection,
};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use irori_core::{GameInfo, Runner};
use irori_services_mods::{
    ModStoreAction, ModStoreCard, StoreModEntry, StoreModProviderKind, StoreModSource,
    StoreNexusUser,
};
use irori_services_mods::{ModStoreSearchPage, ModsView};

use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
use irori_core::{DynStore, Paths};
use irori_services::{Backend, Permission, PowerAction, PowerSystem};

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
    });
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

fn press_escape(vcx: &mut VisualTestContext) {
    vcx.simulate_keystrokes("escape");
    draw(vcx);
}

#[gpui_kit::test]
fn mod_detail_header_renders_selected_game_banner_backdrop(cx: &mut TestAppContext) {
    use irori_services_mods::{ModStoreAction, ModStoreCard, StoreModProviderKind};

    setup(cx);
    let tmp = tempfile::tempdir().expect("temp dir");
    let hero_path = tmp.path().join("hero.png");
    let img = image::RgbaImage::from_pixel(64, 32, image::Rgba([24, 96, 180, 255]));
    img.save(&hero_path).expect("write test hero png");
    let hero_str = hero_path.to_string_lossy().into_owned();

    let game = GameInfo {
        app_name: "3241660".into(),
        title: "R.E.P.O.".into(),
        runner: Some(Runner::Steam),
        is_installed: true,
        art_background: Some(hero_str),
        ..GameInfo::default()
    };

    let card = ModStoreCard {
        id: "ts:Zehs-REPOLib".into(),
        name: "REPOLib".into(),
        author: "Zehs".into(),
        summary: "Library for adding content to R.E.P.O.".into(),
        version: Some("4.5.1".into()),
        downloads: 12_800_000,
        likes: 150,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["Mods".into(), "Libraries".into()],
        dependencies: Vec::new(),
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Zehs".into(),
            name: "REPOLib".into(),
            version: "4.5.1".into(),
            dep_count: 0,
        },
        installed_mod_id: Some("repolib".into()),
        installed_version: Some("4.5.1".into()),
        has_update: false,
    };

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1440.), px(900.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::mod_store::ModStoreSection::new(None, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.seed_detail_for_test(Arc::new(game), card);
            cx.notify();
        });
    });

    // Draw once to kick off local hero decode, then settle and redraw.
    for _ in 0..4 {
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        if vcx.debug_bounds("mod-hero-backdrop").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    let header = vcx
        .debug_bounds("mod-detail-header")
        .expect("mod detail header renders");
    let backdrop = vcx
        .debug_bounds("mod-hero-backdrop")
        .expect("mod detail header renders the selected game's banner backdrop");
    assert!(
        backdrop.size.width >= header.size.width - px(4.)
            && backdrop.size.height >= header.size.height - px(4.),
        "mod detail backdrop must fill the header banner: header={header:?}, backdrop={backdrop:?}"
    );
}

#[gpui_kit::test]
fn pass2_mod_store_filters_cards_nexus_connect_and_dep_remove_modal(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();

    let game = Arc::new(GameInfo {
        app_name: "3241660".into(),
        title: "R.E.P.O.".into(),
        runner: Some(Runner::Steam),
        is_installed: true,
        ..GameInfo::default()
    });
    let card_lib = ModStoreCard {
        id: "ts:Zehs-REPOLib".into(),
        name: "REPOLib".into(),
        author: "Zehs".into(),
        summary: "Library for adding content".into(),
        version: Some("4.5.1".into()),
        downloads: 12_000_000,
        likes: 200,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["Libraries".into()],
        dependencies: Vec::new(),
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Zehs".into(),
            name: "REPOLib".into(),
            version: "4.5.1".into(),
            dep_count: 0,
        },
        installed_mod_id: Some("repolib".into()),
        installed_version: Some("4.5.1".into()),
        has_update: false,
    };
    let card_ui = ModStoreCard {
        id: "ts:Team-BetterHUD".into(),
        name: "BetterHUD".into(),
        author: "Team".into(),
        summary: "Compact HUD improvements".into(),
        version: Some("1.2.0".into()),
        downloads: 450_000,
        likes: 90,
        icon_url: None,
        page_url: None,
        updated_at: None,
        categories: vec!["UI".into()],
        dependencies: vec!["Zehs-REPOLib".into()],
        provider: StoreModProviderKind::Thunderstore,
        action: ModStoreAction::DirectThunderstore {
            community: "repo".into(),
            namespace: "Team".into(),
            name: "BetterHUD".into(),
            version: "1.2.0".into(),
            dep_count: 1,
        },
        installed_mod_id: None,
        installed_version: None,
        has_update: false,
    };

    let (mut vcx, section) = open_root_window(cx, 1280., 800., |window, cx| {
        ModStoreSection::new(None, window, cx)
    });
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_catalog_for_test(
                Arc::clone(&game),
                ModStoreSearchPage {
                    cards: vec![card_lib, card_ui],
                    total: 2,
                    has_more: false,
                    thunderstore_community: Some("repo".into()),
                    gamebanana_game_id: None,
                    nexus_domain: None,
                    workshop_next_cursor: None,
                    warnings: Vec::new(),
                },
                cx,
            );
        });
    });
    draw(&mut vcx);

    // Verify Mod Store hero directional scrims leave center artwork clear (no center overlap).
    assert!(
        (HERO_LEFT_SCRIM_STOP - 0.42).abs() < f32::EPSILON
            && (HERO_RIGHT_SCRIM_STOP - 0.34).abs() < f32::EPSILON
            && HERO_LEFT_SCRIM_STOP + HERO_RIGHT_SCRIM_STOP < 1.0,
        "mod store hero scrims must leave the center unobstructed: left={HERO_LEFT_SCRIM_STOP}, right={HERO_RIGHT_SCRIM_STOP}"
    );

    // Category filter & Grid/List view mode toggle update cached filtered cards cleanly.
    let categories = vcx.update(|_, cx| section.read(cx).categories_for_test());
    assert!(categories.iter().any(|c| c == "Libraries"));
    assert!(categories.iter().any(|c| c == "UI"));
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).filtered_card_count_for_test()),
        2
    );

    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.select_category_for_test(Some("UI".into()), cx);
            s.set_view_mode_for_test(CatalogViewMode::List, cx);
        });
    });
    draw(&mut vcx);
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).filtered_card_count_for_test()),
        1
    );
    assert_eq!(
        vcx.update(|_, cx| section.read(cx).view_mode_for_test()),
        CatalogViewMode::List
    );

    // Open nexus_connect modal in disconnected state and dismiss with Escape.
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| s.open_nexus_connect_for_test(window, cx));
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Open nexus_connect modal in connected state (open_modal_shell) at 960x600.
    vcx.simulate_resize(size(px(960.), px(600.)));
    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.set_nexus_user_for_test(
                Some(StoreNexusUser {
                    name: "ModderOne".into(),
                    is_premium: true,
                }),
                cx,
            );
            s.open_nexus_connect_for_test(window, cx);
        });
    });
    draw(&mut vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));

    // Installed row rendering + dependency-removal confirmation modal (open_confirm_modal).
    let mut installed_view = ModsView::default();
    installed_view.list.mods = vec![
        StoreModEntry {
            id: "repolib".into(),
            name: "REPOLib".into(),
            version: Some("4.5.1".into()),
            author: Some("Zehs".into()),
            summary: Some("Core library".into()),
            addon: false,
            enabled: true,
            source: StoreModSource::Thunderstore {
                community: "repo".into(),
                namespace: "Zehs".into(),
                name: "REPOLib".into(),
            },
            size: 1024,
            files: 1,
            installed_at: "2026-01-01T00:00:00Z".into(),
            dependencies: Vec::new(),
        },
        StoreModEntry {
            id: "betterhud".into(),
            name: "BetterHUD".into(),
            version: Some("1.2.0".into()),
            author: Some("Team".into()),
            summary: None,
            addon: false,
            enabled: true,
            source: StoreModSource::Archive {
                file_name: "betterhud.zip".into(),
            },
            size: 512,
            files: 1,
            installed_at: "2026-01-02T00:00:00Z".into(),
            dependencies: vec!["repolib".into()],
        },
    ];
    vcx.update(|_, cx| {
        section.update(cx, |s, cx| {
            s.seed_installed_for_test(Arc::clone(&game), installed_view, cx);
        });
    });
    draw(&mut vcx);

    vcx.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.open_dep_remove_for_test(
                "repolib".into(),
                "REPOLib".into(),
                vec!["BetterHUD".into()],
                window,
                cx,
            );
        });
    });
    draw(&mut vcx);
    assert!(
        vcx.update(|window, cx| window.has_active_dialog(cx)),
        "installed/row dep remove confirm modal opens"
    );
    press_escape(&mut vcx);
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
}
