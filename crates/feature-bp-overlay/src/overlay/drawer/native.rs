//! The Performance tab and the independent popup share a single meter. The
//! last consumer leaving cancels the worker.
#[cfg(windows)]
use super::DrawerGlobal;
use super::{OverlayDrawerView, panel::settings};
use gpui_kit::{App, Context, Global, Task, WeakEntity};
use irori_core::GameId;
use irori_services_media_tuning::performance::{LiveMeter, Reading};
use irori_settings_schema::settings::{NativeHud, PanelStyle};
use std::time::{Duration, Instant};
mod popup;

#[derive(Default)]
struct Active {
    route: Option<(GameId, Instant)>,
    sampling: Option<Task<()>>,
    drawer: Option<(GameId, WeakEntity<OverlayDrawerView>)>,
    popup: Option<popup::Panel>,
    failed: Option<(GameId, Instant)>,
    history: super::monitor::History,
    last: Reading,
}
impl Global for Active {}

pub(in crate::overlay) fn install(cx: &mut App) {
    let Some(m) = cx.try_global::<irori_ui::Models>() else {
        return;
    };
    let (statuses, settings, library) = (m.statuses.clone(), m.settings.clone(), m.library.clone());
    cx.observe(&statuses, |_, cx| reconcile(cx)).detach();
    cx.observe(&settings, |_, cx| reconcile(cx)).detach();
    cx.observe(&library, |_, cx| reconcile(cx)).detach();
    reconcile(cx);
}

pub(super) fn failed(id: &GameId, cx: &App) -> bool {
    cx.try_global::<Active>()
        .and_then(|a| a.failed.as_ref())
        .is_some_and(|(g, _)| g == id)
}

pub(super) fn watch(
    view: &mut OverlayDrawerView,
    enabled: bool,
    cx: &mut Context<OverlayDrawerView>,
) {
    if view.sampling == enabled || cfg!(test) || irori_ui_bigpicture::is_test_mode() {
        return;
    }
    view.sampling = enabled;
    if enabled {
        let state = cx.default_global::<Active>();
        if state
            .route
            .as_ref()
            .is_some_and(|(id, _)| id == &view.game_id)
        {
            view.sample = state.last.system.clone();
            view.history = state.history.clone();
        }
        let weak = cx.entity().downgrade();
        cx.default_global::<Active>().drawer = Some((view.game_id.clone(), weak));
    } else {
        cx.default_global::<Active>().drawer = None;
        view.reset_samples();
    }
    reconcile(cx)
}

pub(super) fn released(cx: &mut App) {
    if let Some(active) = cx.try_global::<Active>()
        && active
            .drawer
            .as_ref()
            .is_some_and(|(_, w)| w.upgrade().is_none())
    {
        cx.default_global::<Active>().drawer = None;
        reconcile(cx)
    }
}

fn wanted(panel: NativeHud, enabled: bool, drawer: bool, failed: bool) -> bool {
    !panel.compatibility && (drawer || (enabled && panel.style != PanelStyle::Off && !failed))
}

fn reconcile(cx: &mut App) {
    if cfg!(test) || irori_ui_bigpicture::is_test_mode() {
        return;
    }
    let active = cx.default_global::<Active>();
    let drawer = active.drawer.as_ref().map(|(id, _)| id.clone());
    let backend = irori_ui::backend(cx);
    let enabled = irori_ui::models(cx).settings.read(cx).app.overlay.enabled;
    let id = drawer
        .clone()
        .or_else(|| enabled.then(|| super::super::running_game(cx)).flatten());
    let pair = id.and_then(|g| Some((g.clone(), backend.session_started(&g)?)));
    let panel = pair
        .as_ref()
        .map(|(g, _)| settings(g, cx))
        .unwrap_or_default();
    let state = cx.default_global::<Active>();
    if pair != state.failed || panel.style == PanelStyle::Off {
        state.failed = None
    }
    let failed = state.failed.is_some();
    let next = pair.filter(|_| wanted(panel, enabled, drawer.is_some(), failed));
    if next != state.route || !enabled || panel.style == PanelStyle::Off || panel.compatibility {
        popup::close(cx);
    }
    let state = cx.default_global::<Active>();
    if state.route == next {
        return;
    }
    state.sampling = None;
    state.route = next.clone();
    state.history = Default::default();
    state.last = Default::default();
    let Some((id, started)) = next else {
        return;
    };
    #[cfg(windows)]
    let target = cx
        .try_global::<DrawerGlobal>()
        .and_then(|g| g.open.as_ref())
        .and_then(|o| o.native.as_ref())
        .map(|s| s.target.clone())
        .filter(|t| t.game() == &id);
    let mut meter = LiveMeter::default();
    #[cfg(windows)]
    meter.bind(target);
    let worker = cx.spawn(async move |cx| {
        loop {
            let session = id.clone();
            let source = backend.clone();
            let result = backend
                .spawn_blocking(move || {
                    #[cfg(windows)]
                    let reading = meter.tick(&source, &session);
                    #[cfg(target_os = "linux")]
                    let reading = meter.tick(
                        &source,
                        &session,
                        irori_services_media_tuning::performance::sample_system(),
                    );
                    (meter, reading)
                })
                .await;
            let Ok((next, reading)) = result else {
                cx.update(|cx| failure(&id, started, cx));
                return;
            };
            meter = next;
            if !cx.update(|cx| {
                if backend.session_started(&id) != Some(started) {
                    popup::close(cx);
                    return false;
                }
                publish(&id, started, reading, cx)
            }) {
                return;
            }
            cx.background_executor()
                .timer(Duration::from_millis(880))
                .await;
        }
    });
    cx.default_global::<Active>().sampling = Some(worker);
}

fn failure(id: &GameId, started: Instant, cx: &mut App) {
    popup::close(cx);
    cx.default_global::<Active>().failed = Some((id.clone(), started));
    if let Some((_, weak)) = cx.default_global::<Active>().drawer.clone()
        && let Err(e) = weak.update(cx, |_, cx| cx.notify())
    {
        tracing::debug!(?e, "drawer closed");
    }
}

fn publish(id: &GameId, started: Instant, reading: Reading, cx: &mut App) -> bool {
    let panel = settings(id, cx);
    let state = cx.default_global::<Active>();
    state.history.push(&reading);
    state.last = reading.clone();
    let history = state.history.clone();
    let failed = state.failed.is_some();
    if let Some((_, weak)) = state.drawer.clone()
        && let Err(e) = weak.update(cx, |view, cx| {
            view.sample = reading.system.clone();
            view.history = history.clone();
            cx.notify();
        })
    {
        tracing::debug!(?e, "drawer closed");
    }
    let enabled = irori_ui::models(cx).settings.read(cx).app.overlay.enabled;
    if !wanted(panel, enabled, false, failed) {
        popup::close(cx);
        return cx.default_global::<Active>().drawer.is_some();
    }
    if let Err(e) = popup::sync(panel, reading, history, cx) {
        tracing::warn!(?e, "native HUD unavailable for this session");
        failure(id, started, cx);
        return cx.default_global::<Active>().drawer.is_some();
    }
    true
}

#[test]
fn disabled_or_guarded_never_starts_passive_collection() {
    let mut panel = NativeHud::default();
    assert!(!wanted(panel, true, false, false));
    assert!(wanted(panel, true, true, false));
    panel.style = PanelStyle::Full;
    assert!(wanted(panel, true, false, false));
    assert!(!wanted(panel, false, false, false));
    assert!(!wanted(panel, true, false, true));
    panel.compatibility = true;
    assert!(!wanted(panel, true, true, false));
}
