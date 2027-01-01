use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions};
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, Paths, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_services::Backend;
use irori_settings_schema::{DynStore, LaunchRequest, OpContext, settings::ThemePreference};

use super::banner_style::hero_banner_style;
use crate::GamePage;

#[test]
fn hero_banner_style_curve_is_monotonic_and_lifts_light_theme() {
    assert_eq!(hero_banner_style(true, 0), None);
    assert_eq!(hero_banner_style(false, 0), None);

    let dark_def = hero_banner_style(true, 70).unwrap();
    assert!((dark_def.opacity - 0.64).abs() < 1e-4);
    assert!((dark_def.top_veil - 0.22).abs() < 1e-4);
    assert!((dark_def.mid_veil - 0.65).abs() < 1e-4);

    let light_def = hero_banner_style(false, 70).unwrap();
    assert!(
        light_def.opacity > 0.60,
        "light theme banner opacity ({}) must be well above legacy 0.26",
        light_def.opacity
    );
    assert!(
        light_def.top_veil < 0.25 && light_def.mid_veil < 0.65,
        "light theme gradient veils must let banner art shine: {light_def:?}"
    );

    for is_dark in [true, false] {
        let mut prev = hero_banner_style(is_dark, 10).unwrap();
        for strength in [25, 50, 70, 85, 100] {
            let cur = hero_banner_style(is_dark, strength).unwrap();
            assert!(cur.opacity > prev.opacity, "is_dark={is_dark} s={strength}");
            assert!(
                cur.top_veil < prev.top_veil,
                "is_dark={is_dark} s={strength}"
            );
            assert!(
                cur.mid_veil < prev.mid_veil,
                "is_dark={is_dark} s={strength}"
            );
            prev = cur;
        }
        assert_eq!(
            hero_banner_style(is_dark, 150),
            hero_banner_style(is_dark, 100),
            "strength past 100 clamps"
        );
    }
}

struct ArtFixtureStore {
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for ArtFixtureStore {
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

fn fixture_root() -> &'static Path {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("tempdir").keep();
        let _ = Paths::init(Paths::under(&root));
        let _ = irori_core_io::json_store::write(
            &Paths::get().settings_file(),
            &serde_json::json!({ "checkForUpdatesOnStartup": false }),
        );
        root
    })
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn write_png(path: &Path, w: u32, h: u32, color: [u8; 4]) -> String {
    let mut row = Vec::with_capacity(w as usize * 4 + 1);
    row.push(0);
    for _ in 0..w {
        row.extend_from_slice(&color);
    }
    let mut raw = Vec::with_capacity(row.len() * h as usize);
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        zlib.push(u8::from(chunks.peek().is_none()));
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png).expect("save png");
    format!("file://{}", path.display())
}

fn pump_until(
    vcx: &mut VisualTestContext,
    pred: impl Fn(&mut VisualTestContext) -> bool,
    desc: impl Fn(&mut VisualTestContext) -> String,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
        if pred(vcx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {}",
            desc(vcx)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn hero_logos_show_in_light_theme_with_scrim_and_honor_toggles(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = fixture_root();
    let art_dir = tempfile::tempdir_in(root).expect("art dir").keep();
    let hero_url = write_png(&art_dir.join("hero.png"), 640, 360, [50, 90, 150, 255]);
    let white_logo_url = write_png(
        &art_dir.join("white-logo.png"),
        320,
        100,
        [250, 250, 252, 255],
    );
    let dark_logo_url = write_png(&art_dir.join("dark-logo.png"), 320, 100, [16, 18, 22, 255]);

    let white_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "hero-white-logo".into(),
            title: "Bright Wordmark".into(),
            art_background: Some(hero_url.clone()),
            art_logo: Some(white_logo_url),
            ..Default::default()
        }
        .finalize(),
    );
    let dark_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: "hero-dark-logo".into(),
            title: "Shadow Wordmark".into(),
            art_background: Some(hero_url),
            art_logo: Some(dark_logo_url),
            ..Default::default()
        }
        .finalize(),
    );
    let white_id = white_game.id();
    let dark_id = dark_game.id();
    let games = vec![white_game, dark_game];
    let backend =
        Backend::start_for_tests(move |_, _| vec![Arc::new(ArtFixtureStore { games }) as DynStore])
            .expect("backend");
    for _ in 0..200 {
        if backend.library().get(&white_id).is_some() && backend.library().get(&dark_id).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Light theme + default settings (showHeroLogos=true, heroBannerStrength=70)
    backend.settings.update_app(|s| {
        s.ui.theme = ThemePreference::Light;
        s.ui.show_hero_logos = true;
        s.ui.hero_banner_strength = 70;
    });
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
        let ui = backend.settings.app().ui.clone();
        irori_ui::theme::apply(&ui, None, cx);
    });

    let (handle, _page) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(white_id.clone(), window, cx))
        })
        .expect("open light window")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let expect_banner = !vcx.read(irori_ui::theme::reduce_transparency);
    pump_until(
        &mut vcx,
        |vcx| {
            vcx.debug_bounds("game-hero-logo").is_some()
                && vcx.debug_bounds("logo-backdrop-dark-scrim").is_some()
                && (!expect_banner || vcx.debug_bounds("game-hero-banner-art").is_some())
        },
        |vcx| {
            format!(
                "light theme white logo with dark scrim and hero banner art \
                 (logo={}, dark_scrim={}, banner_art={}, expect_banner={expect_banner})",
                vcx.debug_bounds("game-hero-logo").is_some(),
                vcx.debug_bounds("logo-backdrop-dark-scrim").is_some(),
                vcx.debug_bounds("game-hero-banner-art").is_some(),
            )
        },
    );

    if expect_banner {
        for hide in [true, false] {
            vcx.update(|w, cx| {
                irori_ui::pack_theme::stage_active_pack(
                    hide.then(|| {
                        irori_ui::pack_theme::LoadedDesktopPack{
                    dir:Default::default(),discovered:Default::default(),parts:None,is_dev:true,
                    manifest:serde_json::from_value(serde_json::json!({
                        "manifest_version":2,"name":"No hero","version":"1.0.0","id":"demo.flat",
                        "desktop":{"hero":{"backdrop":"none"}}
                    })).unwrap()
                }
                    }),
                    cx,
                );
                w.refresh();
                let _ = w.draw(cx);
            });
            vcx.run_until_parked();
            assert_eq!(vcx.debug_bounds("game-hero-banner-art").is_none(), hide);
            assert!(vcx.debug_bounds("game-hero-logo").is_some());
        }
    }

    // Turning off showHeroLogos falls back to plain title text; strength 0 hides banner art.
    backend.settings.update_app(|s| {
        s.ui.show_hero_logos = false;
        s.ui.hero_banner_strength = 0;
    });
    vcx.update(|w, cx| {
        let app = backend.settings.app();
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |m, cx| {
            m.app = app;
            cx.notify();
        });
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("game-hero-logo").is_none());
    assert!(vcx.debug_bounds("game-hero-title").is_some());
    assert!(vcx.debug_bounds("game-hero-banner-art").is_none());

    // Dark theme + dark logo gets light halo when showHeroLogos is re-enabled.
    backend.settings.update_app(|s| {
        s.ui.theme = ThemePreference::Dark;
        s.ui.show_hero_logos = true;
        s.ui.hero_banner_strength = 70;
    });
    let (dark_handle, _dark_page) = vcx.update(|_, cx| {
        let app = backend.settings.app();
        let settings = irori_ui::models(cx).settings.clone();
        settings.update(cx, |m, cx| {
            m.app = app.clone();
            cx.notify();
        });
        irori_ui::theme::apply(&app.ui, None, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| GamePage::new(dark_id.clone(), window, cx))
        })
        .expect("open dark window")
    });
    let mut dark_vcx = VisualTestContext::from_window(dark_handle, cx);
    pump_until(
        &mut dark_vcx,
        |vcx| {
            vcx.debug_bounds("game-hero-logo").is_some()
                && vcx.debug_bounds("logo-backdrop-light-halo").is_some()
        },
        |vcx| {
            format!(
                "dark theme dark logo with light halo (logo={}, light_halo={})",
                vcx.debug_bounds("game-hero-logo").is_some(),
                vcx.debug_bounds("logo-backdrop-light-halo").is_some(),
            )
        },
    );
}
