//! The Emulators page ([`Route::Emulators`](irori_ui::Route::Emulators)):
//! a visual platform-first showcase of every console and retro computer Irori
//! supports. Clicking any platform opens a focused launcher picker modal
//! ([`platform_dialog`]) with one-click installs, RetroArch cores, BIOS
//! checks, and ROM folder shortcuts; Add games, BIOS, RetroArch cores, and
//! RetroAchievements open in focused dialogs from the page header.

mod bios_dialog;
mod card;
mod configure;
mod cores;
mod custom;
mod found;
mod header;
mod open;
mod ops;
mod platform_dialog;
mod retro;
mod setup;
mod ui;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, Subscription, Task, Window, px,
};
use irori_engines::bios::{SystemBios, SystemState};
use irori_engines::releases::Release;
use irori_engines::{EngineRef, Host, systems};
use irori_services::EngineStatus;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

pub use configure::open_engine_settings;
pub use custom::open_custom_engine_dialog;
pub use found::open_rom_sources_dialog;
pub use open::{OpenableEngine, open_engine, openable_engines};
use ops::{EngineOps, core_key, engine_key, engine_ops};
pub use ops::{InstallTarget, has_active_engine_ops, start_install};
pub use setup::open_emulation_setup;
pub use ui::choice_name;
#[cfg(test)]
pub(crate) use ui::{MakerFilter, can_install_engine, system_needs_attention};

/// Translation keys of the built-in emulators' options.
#[cfg(test)]
pub(crate) fn option_keys() -> Vec<String> {
    configure::required_keys()
}

/// Repaint interval while installs report progress.
pub(super) const PROGRESS_TICK: Duration = Duration::from_millis(300);

/// Unified platform showcase view for the Emulators route.
pub struct EmulatorsView {
    statuses: Option<Vec<EngineStatus>>,
    bios: HashMap<String, SystemBios>,
    counts: BTreeMap<String, usize>,
    releases: HashMap<String, Vec<Release>>,
    limited_until: Option<u64>,
    maker_filter: ui::MakerFilter,
    installed_only: bool,
    attention_only: bool,
    grid_width: Rc<Cell<Pixels>>,
    card_handles: Vec<FocusHandle>,
    search: Entity<InputState>,
    ops: Entity<EngineOps>,
    retro: Entity<retro::RetroView>,
    seen_revision: u64,
    ticking: bool,
    placeholder_language: String,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EmulatorsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.emulators.search")));
        let ops = engine_ops(cx);
        let settings = models(cx).settings.clone();
        let openable = open::openable(cx);
        let retro = cx.new(|cx| retro::RetroView::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_in(&ops, window, |this, ops, window, cx| {
                let revision = ops.read(cx).revision;
                if revision != this.seen_revision {
                    this.seen_revision = revision;
                    this.load(window, cx);
                }
                this.ensure_ticker(window, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load(window, cx)
            }),
            cx.observe(&models(cx).library.clone(), |this, _, cx| {
                this.counts = backend(cx).emulated_counts();
                cx.notify();
            }),
            cx.observe(&openable, |_, _, cx| cx.notify()),
            cx.observe(&retro, |_, _, cx| cx.notify()),
        ];
        let seen_revision = ops.read(cx).revision;
        let mut this = Self {
            statuses: None,
            bios: HashMap::new(),
            counts: BTreeMap::new(),
            releases: HashMap::new(),
            limited_until: None,
            maker_filter: ui::MakerFilter::All,
            installed_only: false,
            attention_only: false,
            grid_width: Rc::new(Cell::new(px(0.))),
            card_handles: Vec::new(),
            search,
            ops,
            retro,
            seen_revision,
            ticking: false,
            placeholder_language: irori_ui::i18n::language(),
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this.load_releases(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.counts = b.emulated_counts();
        let task = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let bios = b.bios_statuses().await;
            Ok((statuses, bios))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                open::remember(&statuses, cx);
                this.retro.update(cx, |r, cx| r.set_engines(&statuses, cx));
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                cx.notify();
            });
        })
        .detach();
    }

    fn load_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = Host::current();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut out = Vec::new();
            for m in irori_engines::engines()
                .iter()
                .filter(|m| m.downloadable_on(host))
            {
                if let Ok(list) = b.engine_releases(&m.id, false).await {
                    out.push((m.id.clone(), list));
                }
            }
            Ok((
                out,
                irori_core::github_releases::exhausted_until(irori_core::util::unix_now()),
            ))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((lists, limited)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.limited_until = limited;
                this.releases.extend(lists);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || self.ops.read(cx).running.is_empty() {
            return;
        }
        self.ticking = true;
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let Ok(running) = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.ops.read(cx).running.is_empty()
                }) else {
                    return;
                };
                if !running {
                    let _ = this.update(cx, |this, _| this.ticking = false);
                    return;
                }
            }
        }));
    }

    pub(super) fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    pub(super) fn latest_update(&self, status: &EngineStatus) -> Option<Release> {
        ui::latest_update(&self.releases, status)
    }

    /// Standing of one console: (game count, active/recommended launcher, ready, bios warning).
    pub(super) fn system_standing(
        &self,
        sys_id: &str,
        statuses: &[EngineStatus],
        cx: &App,
    ) -> (usize, Option<EngineRef>, bool, bool) {
        let count = self.counts.get(sys_id).copied().unwrap_or(0);
        let chosen = backend(cx).system_engine(sys_id, statuses);
        let ready = irori_engines::choices_for(sys_id)
            .iter()
            .chain(chosen.iter())
            .any(|c| {
                statuses.iter().any(|st| {
                    st.manifest.id == c.engine
                        && st.is_installed()
                        && c.core.as_deref().is_none_or(|core| st.has_core(core))
                })
            });
        let bios_warn = self
            .bios
            .get(sys_id)
            .is_some_and(|b| matches!(b.state, SystemState::Missing | SystemState::Unrecognized));
        (count, chosen, ready, bios_warn)
    }

    /// Active download progress (0..=100) if any engine or core for `sys_id` is installing.
    pub(super) fn system_download_percent(&self, sys_id: &str, cx: &App) -> Option<f32> {
        let ops = self.ops.read(cx);
        if ops.running.is_empty() {
            return None;
        }
        for c in irori_engines::choices_for(sys_id) {
            if let Some(core) = c.core.as_deref()
                && let Some(op) = ops.running.get(&core_key(core))
            {
                return Some(op.snapshot().progress.and_then(|p| p.percent).unwrap_or(0.));
            }
            if let Some(op) = ops.running.get(&engine_key(&c.engine)) {
                return Some(op.snapshot().progress.and_then(|p| p.percent).unwrap_or(0.));
            }
        }
        None
    }

    /// Whether any installed standalone emulator for `sys_id` has a newer managed release.
    pub(super) fn system_has_update(&self, sys_id: &str, statuses: &[EngineStatus]) -> bool {
        irori_engines::choices_for(sys_id).iter().any(|c| {
            c.core.is_none()
                && statuses.iter().any(|st| {
                    st.manifest.id == c.engine
                        && st.is_installed()
                        && self.latest_update(st).is_some()
                })
        })
    }

    /// Start parallel updates for every outdated managed emulator.
    pub(super) fn update_all_engines(&self, cx: &mut Context<Self>) {
        let Some(statuses) = &self.statuses else {
            return;
        };
        for st in statuses {
            if let Some(rel) = self.latest_update(st) {
                start_install(
                    InstallTarget::Engine {
                        id: st.manifest.id.clone(),
                        release: Some(rel),
                        make_default: true,
                    },
                    cx,
                );
            }
        }
    }

    pub(super) fn ordered_systems(
        &self,
        statuses: &[EngineStatus],
        cx: &App,
    ) -> Vec<&'static systems::System> {
        let mut all: Vec<&'static systems::System> = systems::all().iter().collect();
        all.sort_by_key(|sys| {
            let (count, _, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
            let needs_att = ui::system_needs_attention(count, ready, bios_warn);
            let showcase_ix = ui::SHOWCASE_ORDER
                .iter()
                .position(|id| *id == sys.id)
                .unwrap_or(usize::MAX);
            (!needs_att, showcase_ix)
        });
        all
    }
}

impl Render for EmulatorsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            let placeholder = t("manage.emulators.search");
            self.search
                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        }

        let metrics = self.compute_header_metrics(cx);
        if metrics.systems_attention == 0 && self.attention_only {
            self.attention_only = false;
        }
        let page_header = self.render_page_header(&metrics, window, cx);
        let filter_bar = self.render_filter_bar(metrics, window, cx);
        let grid_body = self.render_grid_body(window, cx);

        v_flex()
            .id("emulators-page")
            .size_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .id("emulators-content")
                    .debug_selector(|| "emulators-content".into())
                    .w_full()
                    .px_6()
                    .py_6()
                    .gap_4()
                    .child(page_header)
                    .when_some(
                        crate::common::github_rate_limit_banner_for_reset(
                            "emulators-rate-limit",
                            self.limited_until,
                            None,
                            cx,
                        ),
                        |col, b| col.child(b),
                    )
                    .child(filter_bar)
                    .child(grid_body),
            )
    }
}

#[cfg(test)]
mod tests;
