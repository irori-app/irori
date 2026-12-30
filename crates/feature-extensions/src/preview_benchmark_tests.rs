//! Manual Linux comparison of catalog preview, redraw and discard. See docs/BENCHMARKS.md.
use super::*;
use irori_core::{
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo,
    async_trait,
};
use irori_settings_schema::{DynStore, GameSettings, LaunchRequest, OpContext};
use std::{
    path::Path,
    time::{Duration, Instant},
};
struct SampleStore {
    games: Vec<Arc<GameInfo>>,
}

#[async_trait]
impl Store<GameSettings> for SampleStore {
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
    async fn achievements(&self, _: &str, _: &str) -> anyhow::Result<Vec<irori_core::Achievement>> {
        Ok(Vec::new())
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

fn make_game(app_name: &str, title: &str) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: app_name.into(),
            title: title.into(),
            developer: Some("Studio Alpha".into()),
            publisher: Some("Publisher Beta".into()),
            installable: true,
            platforms: vec![InstallPlatform::Windows],
            ..Default::default()
        }
        .finalize(),
    )
}

#[derive(Clone, Copy)]
struct Resources {
    rss_kib: u64,
    anonymous_kib: u64,
    file_kib: u64,
    descriptors: usize,
    children: usize,
    ticks: u64,
}

impl Resources {
    fn metrics(self) -> serde_json::Value {
        serde_json::json!({
            "rss_kib":self.rss_kib, "anonymous_kib":self.anonymous_kib,
            "file_kib":self.file_kib, "descriptors":self.descriptors,
            "children":self.children
        })
    }
}

fn process() -> Resources {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kib = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let descriptors = std::fs::read_dir("/proc/self/fd").unwrap().count();
    let children = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("children")).ok())
        .map(|s| s.split_whitespace().count())
        .sum();
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    // comm can contain spaces and parentheses. utime + stime are fields 14 and 15.
    let ticks = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .skip(11)
        .take(2)
        .map(|s| s.parse::<u64>().unwrap())
        .sum();
    Resources {
        rss_kib: kib("VmRSS:"),
        anonymous_kib: kib("RssAnon:"),
        file_kib: kib("RssFile:"),
        descriptors,
        children,
        ticks,
    }
}

fn percentiles(mut values: Vec<u128>) -> [u128; 2] {
    assert_eq!(values.len(), 30);
    values.sort_unstable();
    [values[14], values[28]]
}

#[gpui_kit::test]
#[ignore = "manual Linux 30-cycle measurement"]
fn preview_cycle_timings(cx: &mut TestAppContext) {
    let count = std::env::var("IRORI_SAMPLE_GAMES")
        .unwrap_or_else(|_| "300".into())
        .parse::<usize>()
        .unwrap();
    assert!(matches!(count, 0 | 300 | 1000));
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let games: Vec<_> = (0..count)
        .map(|i| make_game(&format!("fiction-{i}"), &format!("Library sample {i}")))
        .collect();
    let backend = Backend::start_for_tests(move |_, _| {
        vec![Arc::new(SampleStore {
            games: games.clone(),
        }) as DynStore]
    })
    .unwrap();
    for _ in 0..500 {
        if backend.library().len() == count {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(backend.library().len(), count);
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
    });

    let verified = signed_catalog();
    let installed = vec![InstalledAddonRef {
        id: "community.revoked-pack".into(),
        version: "1.0.0".into(),
        kind: AddonKind::Pack,
    }];
    let mut state = CatalogState::default();
    state.apply_verified_catalog(&verified, None, &installed);

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(800.)),
            cx,
        ))),
        ..Default::default()
    });
    let verified_for_view = Arc::clone(&verified);
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view =
                cx.new(|_| CatalogBrowserView::new(state).with_verified_catalog(verified_for_view));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("open catalog test window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    let mut down_us = Vec::new();
    let mut up_us = Vec::new();
    let mut click_us = Vec::new();
    let mut frame_us = Vec::new();
    let mut close_us = Vec::new();
    let mut before = process();
    let mut halfway = before;
    // Optionally observe whether allocations stabilize beyond the first 30 cycles.
    let extra = if std::env::var("IRORI_PREVIEW_SOAK").as_deref() == Ok("1") {
        300
    } else {
        0
    };
    for i in 0..35 + extra {
        let target = vcx
            .debug_bounds("catalog-peek-community.ember-dusk")
            .unwrap()
            .center();
        let start = Instant::now();
        vcx.simulate_mouse_down(target, gpui_kit::MouseButton::Left, Modifiers::default());
        let down = start.elapsed().as_micros();
        let release = Instant::now();
        vcx.simulate_mouse_up(target, gpui_kit::MouseButton::Left, Modifiers::default());
        let up = release.elapsed().as_micros();
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            assert_eq!(
                crate::trial_bar::current_trial_state(cx).mode,
                TrialBarMode::SeedPeek
            );
            w.refresh();
            let _ = w.draw(cx);
        });
        let click = start.elapsed().as_micros();
        let draw = Instant::now();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let frame = draw.elapsed().as_micros();
        let start = Instant::now();
        vcx.update(|w, cx| {
            crate::trial_bar::trigger_discard_trial(PackApplyCallbacks::default(), w, cx)
        });
        loop {
            vcx.run_until_parked();
            if vcx.update(|_, cx| crate::trial_bar::current_trial_state(cx).mode)
                == TrialBarMode::None
            {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        let close = start.elapsed().as_micros();
        vcx.executor().advance_clock(Duration::from_secs(6));
        vcx.run_until_parked();
        if extra > 0 && i >= 4 && (i - 4) % 30 == 0 {
            eprintln!("IRORI_SOAK {} {}", i - 4, process().metrics());
        }
        if i == 4 + extra {
            before = process();
        }
        if i == 19 + extra {
            halfway = process();
        }
        if i >= 5 + extra {
            down_us.push(down);
            up_us.push(up);
            click_us.push(click);
            frame_us.push(frame);
            close_us.push(close);
        }
    }
    let after = process();
    std::thread::sleep(Duration::from_secs(1));
    let idle_ticks = process().ticks - after.ticks;
    let data = serde_json::json!({
        "games":count,"extra_cycles":extra,"down_us":percentiles(down_us),"release_us":percentiles(up_us),
        "click_us":percentiles(click_us),"draw_us":percentiles(frame_us),
        "discard_us":percentiles(close_us),"before":before.metrics(),"halfway":halfway.metrics(),
        "after":after.metrics(),"idle_ticks":idle_ticks
    });
    eprintln!("IRORI_PREVIEW {data}");
}
