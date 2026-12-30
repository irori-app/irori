//! The Emulators page ([`Route::Emulators`](irori_ui::Route::Emulators)):
//! a visual platform-first showcase of every console and retro computer Irori
//! supports.

mod bios_dialog;
mod card;
mod catalog_view;
mod catalogs_dialog;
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
mod source_dialog;
mod ui;
mod validation;
mod versions_dialog;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, Subscription, Task, Window, px, rems,
};
use irori_engines::bios::{SystemBios, SystemState};
use irori_engines::releases::Release;
use irori_engines::{EngineRef, systems};
use irori_services::EngineStatus;

use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::{backend, models};

use crate::common::notify_success;

#[cfg(test)]
pub(crate) use bios_dialog::open_bios_dialog;
pub use configure::open_engine_settings;
pub use custom::open_custom_engine_dialog;
pub use found::open_rom_sources_dialog;
pub use open::{OpenableEngine, open_engine, openable_engines};
use ops::{EngineOps, core_key, engine_key, engine_ops};
pub use ops::{InstallTarget, has_active_engine_ops, start_install};
#[cfg(test)]
pub(crate) use platform_dialog::open_platform_dialog;
pub use setup::open_emulation_setup;
pub use ui::choice_name;
#[cfg(test)]
pub(crate) use ui::{MakerFilter, can_install_engine, system_needs_attention};

/// Repaint interval while installs report progress.
pub(super) const PROGRESS_TICK: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EmulatorsTab {
    Platforms,
    Catalog,
}

/// Unified platform showcase and Obtainium-style catalog view for the Emulators route.
pub struct EmulatorsView {
    active_tab: EmulatorsTab,
    catalog_filter: catalog_view::CatalogFilter,
    checking_updates: bool,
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
    language: LanguageStamp,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EmulatorsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.emulators.search")));
        let (ops, settings, openable) = (
            engine_ops(cx),
            models(cx).settings.clone(),
            open::openable(cx),
        );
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
            active_tab: EmulatorsTab::Platforms,
            catalog_filter: catalog_view::CatalogFilter::All,
            checking_updates: false,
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
            language: LanguageStamp::new(),
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this.load_releases(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    pub(super) fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.counts = b.emulated_counts();
        let task = irori_ui::run(cx, async move {
            if let Err(err) = b.scan_emulators_folder().await {
                tracing::debug!(error = %err, "on-demand emulators folder scan failed");
            }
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

    pub(super) fn load_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let lists = b.all_engine_releases(false).await;
            Ok((
                lists,
                irori_core_io::github_releases::exhausted_until(irori_core::util::unix_now()),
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
        self._ticker = Some(ui::spawn_ops_ticker(self.ops.clone(), window, cx, |this| {
            this.ticking = false;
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
            .any(|c| ui::choice_installed(c, statuses));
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

    /// Manually sync remote/subscribed JSON catalogs and refresh all releases.
    pub(super) fn check_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking_updates {
            return;
        }
        self.checking_updates = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let report = b.sync_engine_catalogs(true).await;
            if let Some(err) = report.official_error {
                tracing::debug!("official catalog sync failed: {err}");
            }
            for (name, err) in report.failed_subscriptions {
                tracing::debug!("catalog sync {name}: {err}");
            }
            if let Err(err) = b.scan_emulators_folder().await {
                tracing::debug!("on-demand emulators folder scan failed: {err:#}");
            }
            let statuses = b.engine_statuses().await;
            let lists = b.all_engine_releases(true).await;
            let limited =
                irori_core_io::github_releases::exhausted_until(irori_core::util::unix_now());
            Ok((statuses, lists, limited))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.checking_updates = false;
                if let Ok((statuses, lists, limited)) = res {
                    open::remember(&statuses, cx);
                    this.retro.update(cx, |r, cx| r.set_engines(&statuses, cx));
                    this.statuses = Some(statuses);
                    this.limited_until = limited;
                    this.releases.extend(lists);
                    notify_success(t("manage.emulators.catalog.checked_notice"), window, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("emulators view closed before update check finished: {err:#}");
            }
        })
        .detach();
    }

    /// Start parallel updates for every outdated managed or adopted portable
    /// emulator (skipping track-only entries).
    pub(super) fn update_all_engines(&self, cx: &mut Context<Self>) {
        let Some(statuses) = &self.statuses else {
            return;
        };
        for st in statuses {
            if st.effective_track_only {
                continue;
            }
            if let Some(rel) = self.latest_update(st) {
                let target = if st.external_portable.is_some() && st.newest_managed().is_none() {
                    InstallTarget::ExternalPortable {
                        id: st.manifest.id.clone(),
                        release: Some(rel),
                    }
                } else {
                    InstallTarget::Engine {
                        id: st.manifest.id.clone(),
                        release: Some(rel),
                        make_default: true,
                    }
                };
                start_install(target, cx);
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
            (!needs_att, ui::showcase_rank(&sys.id))
        });
        all
    }
}

impl Render for EmulatorsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            let ph = t("manage.emulators.search");
            self.search
                .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }

        let metrics = self.compute_header_metrics(cx);
        if metrics.systems_attention == 0 && self.attention_only {
            self.attention_only = false;
        }
        let page_header = self.render_page_header(&metrics, window, cx);
        let tab_badge = (metrics.catalog_updates_count > 0)
            .then(|| metrics.catalog_updates_count.to_string().into());
        let mode_tabs = irori_ui::components::panels::emulator_tabs(
            t("manage.emulators.tab.platforms"),
            t("manage.emulators.tab.catalog"),
            usize::from(self.active_tab == EmulatorsTab::Catalog),
            tab_badge,
        )
        .on_click(cx.listener(|this, ix: &usize, _, cx| {
            this.active_tab = if *ix == 0 {
                EmulatorsTab::Platforms
            } else {
                EmulatorsTab::Catalog
            };
            cx.notify();
        }));

        let (toolbar, body) = match self.active_tab {
            EmulatorsTab::Platforms => {
                let (body, matches) = self.render_grid_body(window, cx);
                (self.render_filter_bar(metrics, matches, window, cx), body)
            }
            EmulatorsTab::Catalog => (
                self.render_catalog_toolbar(window, cx),
                self.render_catalog_body(window, cx),
            ),
        };

        use irori_ui::pack_theme::{scene, scenes::Dashboard};
        let plan = Dashboard::resolve(
            scene::desktop("desktop.emulators", cx),
            scene::facts(window),
            scene::safety(window, cx),
            false,
            1.,
        );
        let tabs = gpui_kit::component::h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(mode_tabs)
            .children(self.tool_shortcuts(cx))
            .into_any_element();
        let header = scene::animate(
            page_header,
            "emu-header",
            plan.summary,
            cx.theme().primary,
            true,
        );
        let tabs = scene::animate(tabs, "emu-tabs", plan.rows, cx.theme().primary, true);
        let banner =
            (self.active_tab == EmulatorsTab::Platforms).then(|| self.library_banner(window, cx));
        let top = if plan.split.is_some() {
            v_flex()
                .w_full()
                .gap_4()
                .child(irori_ui::components::panels::panel_pair(
                    plan.rows_first,
                    plan.gap,
                    plan.split.unwrap_or(false),
                    header,
                    tabs,
                ))
                .children(banner)
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(header)
                .children(banner)
                .child(tabs)
        };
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
                    .max_w(rems(160.))
                    .px_6()
                    .py_6()
                    .gap_4()
                    .child(top)
                    .when_some(
                        crate::common::github_rate_limit_banner_for_reset(
                            "emulators-rate-limit",
                            self.limited_until,
                            None,
                            cx,
                        ),
                        |col, b| col.child(b),
                    )
                    .child(toolbar)
                    .child(body),
            )
    }
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod tests;
