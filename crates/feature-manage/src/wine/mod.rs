//! The Wine manager ([`Route::WineManager`](irori_ui::Route::WineManager)):
//! a 2-view workspace with a unified `Builds` view (quick defaults and
//! integrations, installed & system builds, and downloadable Proton/Wine
//! sources) plus a dedicated virtualized `Prefixes` view.

mod installed;
mod installed_pane;
mod prefixes;
mod sources;
mod ui;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, canvas, div, px,
    rems,
};
use irori_core::{Event, Paths, WineInstallation};
use irori_runtime::manager::{self, Release, ReleaseKind};
use irori_runtime::release_checks;
use irori_ui::components::{CapsuleTab, CapsuleTabs, EmptyState};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{backend_op, info_tip, notify_error, notify_success, plain_tooltip};
use crate::format;
use installed::{OriginFilter, WineOrigin, exclude_managed, group, natural_desc};
use irori_ui::wine_installs::{WineOps, cancel_install, release_key, start_install, wine_ops};
use ui::{
    PillTone, capsule_card, capsule_columns, capsule_grid, choice_pill, control_switch_capsule,
    eid, icon_tile, muted_color, muted_xs, page_scroll_wrap, pane_shell, pill, render_op,
    seg_button, seg_group,
};

const PROGRESS_TICK: Duration = Duration::from_millis(300);
const SPLIT_MIN_WIDTH_REM: f32 = 58.;
const SPLIT_MIN_HEIGHT_REM: f32 = 34.;
const CONTROL_CAPSULE_MIN_REM: f32 = 16.;
const CATALOG_CAPSULE_MIN_REM: f32 = 19.5;
const CATALOG_CAPSULE_MAX_COLS: u16 = 5;

fn source_label(kind: ReleaseKind) -> &'static str {
    kind.type_str()
}

/// Why a check didn't reach GitHub, and in how long it can.
fn rate_limited_text(limited: release_checks::RateLimited, now: u64) -> SharedString {
    t_args(
        "manage.wine.rate_limited",
        &[("minutes", &limited.minutes_left(now).to_string())],
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WineTab {
    Builds,
    Prefixes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NarrowPane {
    Installed,
    Download,
}

#[derive(Clone)]
enum ListState {
    Loading,
    Loaded(Vec<Release>),
    Failed {
        message: SharedString,
        github_token_hint: bool,
    },
}

#[derive(Clone)]
pub(super) enum SystemState {
    Loading,
    Loaded {
        managed: Vec<Release>,
        detected: Vec<(WineOrigin, Vec<WineInstallation>)>,
        all_installs: Vec<WineInstallation>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DefaultBuildChoice {
    value: SharedString,
    title: SharedString,
}

impl SelectItem for DefaultBuildChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub(super) fn release_is_default(release: &Release, default_bin: &str) -> bool {
    !default_bin.is_empty()
        && (release.installation().is_some_and(|w| w.bin == default_bin)
            || release
                .install_dir
                .as_deref()
                .is_some_and(|d| !d.is_empty() && default_bin.starts_with(d)))
}

/// Unified Wine manager view: 2 top-level screens (`Builds` and `Prefixes`).
pub struct WineManagerView {
    active_tab: WineTab,
    narrow_pane: NarrowPane,
    selected_source: Option<ReleaseKind>,
    more_sources_open: bool,
    show_older: HashSet<ReleaseKind>,
    lists: HashMap<ReleaseKind, ListState>,
    refreshing: bool,
    /// GitHub's API budget is used up until this unix time.
    limited_until: Option<u64>,
    search: Entity<InputState>,
    pub(super) installed_search: Entity<InputState>,
    prefix_search: Entity<InputState>,
    pub(super) origin_filter: OriginFilter,
    pub(super) collapsed_origins: HashSet<WineOrigin>,
    prefix_filter: prefixes::PrefixFilter,
    default_select: Entity<SelectState<Vec<DefaultBuildChoice>>>,
    viewport_size: Rc<Cell<Size<Pixels>>>,
    catalog_grid_width: Rc<Cell<Pixels>>,
    pub(super) system: Option<SystemState>,
    prefixes: Option<prefixes::PrefixState>,
    pub(super) ops: Entity<WineOps>,
    seen_revision: u64,
    ticking: bool,
    placeholder_language: String,
    _ticker: Option<Task<()>>,
    list_tasks: HashMap<ReleaseKind, Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl WineManagerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_inner(None, window, cx)
    }

    #[cfg(test)]
    pub(crate) fn new_with_releases_for_test(
        kind: ReleaseKind,
        releases: Vec<Release>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_inner(Some((kind, releases)), window, cx)
    }

    fn new_inner(
        initial_releases: Option<(ReleaseKind, Vec<Release>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.search")));
        let installed_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.installed.search")));
        let prefix_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.prefixes.search")));
        let default_select =
            cx.new(|cx| SelectState::new(Vec::<DefaultBuildChoice>::new(), None, window, cx));
        let ops = wine_ops(cx);
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&installed_search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&prefix_search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh_prefix_filter(cx);
                }
            }),
            cx.subscribe_in(
                &default_select,
                window,
                |this, _, event: &SelectEvent<Vec<DefaultBuildChoice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(bin)) = event
                        && let Some(wine) = this.find_installation_by_bin(bin.as_ref())
                    {
                        this.set_default_wine(wine, window, cx);
                    }
                },
            ),
            cx.observe_in(&ops, window, |this, ops, window, cx| {
                let revision = ops.read(cx).revision;
                if revision != this.seen_revision {
                    this.seen_revision = revision;
                    this.reload_after_change(window, cx);
                }
                this.ensure_ticker(window, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load_system(window, cx);
                if this.prefixes.is_some() {
                    this.load_prefixes(window, cx);
                }
            }),
            cx.observe_in(
                &models(cx).library.clone(),
                window,
                |this, _, window, cx| {
                    if this.prefixes.is_some() {
                        this.load_prefixes(window, cx);
                    }
                },
            ),
            cx.observe(&models(cx).components.clone(), |_, _, cx| cx.notify()),
        ];
        let seen_revision = ops.read(cx).revision;
        let selected_source = initial_releases
            .as_ref()
            .map(|(k, _)| *k)
            .or_else(|| ReleaseKind::available().first().copied());
        let mut lists = HashMap::new();
        let seeded = initial_releases.is_some();
        if let Some((kind, releases)) = initial_releases {
            lists.insert(kind, ListState::Loaded(releases));
        }
        let mut this = Self {
            active_tab: WineTab::Builds,
            narrow_pane: NarrowPane::Installed,
            selected_source,
            more_sources_open: false,
            show_older: HashSet::new(),
            lists,
            refreshing: false,
            limited_until: None,
            search,
            installed_search,
            prefix_search,
            origin_filter: OriginFilter::All,
            collapsed_origins: HashSet::new(),
            prefix_filter: prefixes::PrefixFilter::All,
            default_select,
            viewport_size: Rc::new(Cell::new(Size::default())),
            catalog_grid_width: Rc::new(Cell::new(px(0.))),
            system: None,
            prefixes: None,
            ops,
            seen_revision,
            ticking: false,
            placeholder_language: irori_ui::i18n::language(),
            _ticker: None,
            list_tasks: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.load_system(window, cx);
        if !seeded && let Some(kind) = selected_source {
            this.load_list(kind, false, window, cx);
        }
        this.load_prefixes(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    fn select_tab(&mut self, tab: WineTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        self.more_sources_open = false;
        if tab == WineTab::Prefixes && self.prefixes.is_none() {
            self.load_prefixes(window, cx);
        }
        cx.notify();
    }

    fn select_source(&mut self, kind: ReleaseKind, window: &mut Window, cx: &mut Context<Self>) {
        self.more_sources_open = false;
        if self.selected_source != Some(kind) {
            self.selected_source = Some(kind);
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        if !self.lists.contains_key(&kind) {
            self.load_list(kind, false, window, cx);
        }
        cx.notify();
    }

    fn toggle_older(&mut self, kind: ReleaseKind, cx: &mut Context<Self>) {
        if !self.show_older.remove(&kind) {
            self.show_older.insert(kind);
        }
        cx.notify();
    }

    fn reload_after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kinds: Vec<ReleaseKind> = self.lists.keys().copied().collect();
        for kind in kinds {
            self.load_list(kind, false, window, cx);
        }
        self.load_system(window, cx);
    }

    fn find_installation_by_bin(&self, bin: &str) -> Option<WineInstallation> {
        let Some(SystemState::Loaded {
            managed,
            all_installs,
            ..
        }) = &self.system
        else {
            return None;
        };
        all_installs
            .iter()
            .find(|w| w.bin == bin)
            .cloned()
            .or_else(|| {
                managed
                    .iter()
                    .filter_map(Release::installation)
                    .find(|w| w.bin == bin)
            })
    }

    pub(super) fn set_default_wine(
        &mut self,
        wine: WineInstallation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if models(cx).settings.read(cx).app.game.wine_version.bin == wine.bin {
            return;
        }
        let name = wine.name.clone();
        backend_op(cx, move |b| {
            b.settings.update_app(move |s| s.game.wine_version = wine);
            b.bus.emit(Event::WineVersionsChanged);
        });
        notify_success(
            t_args("manage.wine.controls.default_changed", &[("name", &name)]),
            window,
            cx,
        );
    }

    fn sync_default_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(SystemState::Loaded {
            managed, detected, ..
        }) = &self.system
        else {
            return;
        };
        let default_bin = models(cx)
            .settings
            .read(cx)
            .app
            .game
            .wine_version
            .bin
            .clone();
        let (mut items, mut seen) = (Vec::new(), HashSet::new());
        for r in managed {
            if let Some(w) = r.installation()
                && seen.insert(w.bin.clone())
            {
                items.push(DefaultBuildChoice {
                    value: w.bin.into(),
                    title: format!("{} (Irori)", r.version).into(),
                });
            }
        }
        for (origin, list) in detected {
            let label = origin.label();
            for w in list {
                if seen.insert(w.bin.clone()) {
                    items.push(DefaultBuildChoice {
                        value: w.bin.clone().into(),
                        title: format!("{} ({label})", w.name).into(),
                    });
                }
            }
        }
        let ix = items
            .iter()
            .position(|i| i.value.as_ref() == default_bin)
            .map(|r| IndexPath::default().row(r));
        self.default_select.update(cx, |sel, cx| {
            sel.set_items(items, window, cx);
            sel.set_selected_index(ix, window, cx);
        });
    }

    fn load_list(
        &mut self,
        kind: ReleaseKind,
        fetch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lists.entry(kind).or_insert(ListState::Loading);
        if fetch {
            self.refreshing = true;
        }
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let list = async {
                if fetch {
                    manager::update_releases(true, &[kind]).await?;
                }
                manager::available_releases(kind).await
            }
            .await;
            let now = irori_core::util::unix_now();
            Ok((list, release_checks::exhausted_until(now)))
        });
        let handle = cx.spawn_in(window, async move |this, cx| {
            let Ok((result, limited_until)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if fetch {
                    this.refreshing = false;
                }
                this.limited_until = limited_until;
                match result {
                    Ok(list) => {
                        this.lists.insert(kind, ListState::Loaded(list));
                        this.load_system(window, cx);
                    }
                    Err(e) => {
                        let now = irori_core::util::unix_now();
                        let limited = release_checks::rate_limited(&e);
                        let bad_token = release_checks::invalid_token(&e);
                        let message = match limited {
                            Some(l) => rate_limited_text(l, now),
                            None if bad_token => format!("{e:#}").into(),
                            None => {
                                t_args("manage.wine.fetch_failed", &[("error", &format!("{e:#}"))])
                            }
                        };
                        if let Some(l) = limited {
                            this.limited_until = Some(l.reset);
                        }
                        match this.lists.get(&kind) {
                            Some(ListState::Loaded(_)) if limited.is_some() || bad_token => {
                                let title = t_args(
                                    "manage.wine.refresh_failed",
                                    &[("source", source_label(kind))],
                                );
                                let note = if bad_token {
                                    Notification::error(message).title(title)
                                } else {
                                    Notification::warning(message).title(title)
                                }
                                .action(|_, _, cx| {
                                    Button::new("wine-rate-limit-add-token")
                                        .small()
                                        .ghost()
                                        .label(t("manage.github.add_token"))
                                        .on_click(cx.listener(|note, _, window, cx| {
                                            cx.stop_propagation();
                                            crate::common::open_github_token_settings(cx);
                                            note.dismiss(window, cx);
                                        }))
                                });
                                window.push_notification(note, cx);
                            }
                            Some(ListState::Loaded(_)) => notify_error(
                                t_args(
                                    "manage.wine.refresh_failed",
                                    &[("source", source_label(kind))],
                                ),
                                &e,
                                window,
                                cx,
                            ),
                            _ => {
                                this.lists.insert(
                                    kind,
                                    ListState::Failed {
                                        message,
                                        github_token_hint: limited.is_some() || bad_token,
                                    },
                                );
                            }
                        }
                    }
                }
                cx.notify();
            });
        });
        self.list_tasks.insert(kind, handle);
    }

    fn load_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.system.is_none() {
            self.system = Some(SystemState::Loading);
        }
        let app = backend(cx).settings.app();
        let custom = app.custom_wine_paths.clone();
        let available: HashSet<&'static str> = ReleaseKind::available()
            .iter()
            .map(|k| k.type_str())
            .collect();
        let task = irori_ui::run(cx, async move {
            let installs = irori_runtime::wine_installations(&app).await;
            let cached = irori_core::task::spawn_blocking(manager::cached_releases)
                .await
                .unwrap_or_default();
            let mut managed: Vec<Release> = cached
                .into_iter()
                .filter(|r| r.installed() && available.contains(r.kind.as_str()))
                .collect();
            irori_core::util::sort_by(&mut managed, |a, b| {
                b.is_latest()
                    .cmp(&a.is_latest())
                    .then_with(|| {
                        b.has_update
                            .unwrap_or(false)
                            .cmp(&a.has_update.unwrap_or(false))
                    })
                    .then_with(|| natural_desc(&a.version, &b.version))
            });
            let own = [Paths::get().tools_dir()];
            let detected = group(&exclude_managed(&installs, &managed), &custom, &own);
            let limited_until = release_checks::exhausted_until(irori_core::util::unix_now());
            Ok((managed, detected, installs, limited_until))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((managed, detected, all_installs, limited_until)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.limited_until = limited_until;
                this.system = Some(SystemState::Loaded {
                    managed,
                    detected,
                    all_installs,
                });
                this.sync_default_select(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_tab {
            WineTab::Builds => {
                self.load_system(window, cx);
                if let Some(kind) = self.selected_source {
                    self.load_list(kind, true, window, cx);
                }
            }
            WineTab::Prefixes => self.load_prefixes(window, cx),
        }
    }

    /// Repaint while installs run so progress moves; stops when none is left.
    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || self.ops.read(cx).running.is_empty() {
            return;
        }
        self.ticking = true;
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let keep = this.update_in(cx, |this, _, cx| {
                    cx.notify();
                    let running = !this.ops.read(cx).running.is_empty();
                    if !running {
                        this.ticking = false;
                    }
                    running
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(super) fn confirm_remove(
        &mut self,
        release: Release,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_bin = models(cx)
            .settings
            .read(cx)
            .app
            .game
            .wine_version
            .bin
            .clone();
        let is_default = release_is_default(&release, &default_bin);
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            let release = release.clone();
            let description = if is_default {
                t("manage.wine.remove_confirm.default_description")
            } else {
                t("manage.wine.remove_confirm.description")
            };
            alert
                .confirm()
                .title(t_args(
                    "manage.wine.remove_confirm.title",
                    &[("version", &release.version)],
                ))
                .description(description)
                .ok_text(t("manage.wine.remove_confirm.ok"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let release = release.clone();
                    let _ = view.update(cx, |this, cx| this.remove(release, window, cx));
                    true
                })
        });
    }

    fn remove(&mut self, release: Release, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let version = release.version.clone();
        let task = irori_ui::run(cx, async move {
            manager::remove(&release).await?;
            b.bus.emit(Event::WineVersionsChanged);
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = result {
                    notify_error(
                        t_args("manage.wine.remove_failed", &[("version", &version)]),
                        &e,
                        window,
                        cx,
                    );
                }
                this.reload_after_change(window, cx);
            });
        })
        .detach();
    }

    /// Ask, then restore the build replaced by the last in-place update of `version`.
    pub(super) fn confirm_go_back(
        &self,
        version: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let version = version.clone();
            let view = view.clone();
            alert
                .title(t_args(
                    "manage.updates.go_back_title",
                    &[("name", &version)],
                ))
                .description(t_args(
                    "manage.updates.go_back_description",
                    &[("name", &version)],
                ))
                .show_cancel(true)
                .cancel_text(t("manage.updates.cancel"))
                .ok_text(t("manage.updates.go_back"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (b, name) = (backend(cx), version.clone());
                    let task = irori_ui::run(cx, async move { b.roll_back_build(&name).await });
                    let name = version.clone();
                    let view = view.clone();
                    window
                        .spawn(cx, async move |cx| {
                            let result = task.await;
                            let _ = cx.update(|window, cx| match result {
                                Ok(()) => {
                                    window.push_notification(
                                        Notification::success(t_args(
                                            "manage.updates.went_back",
                                            &[("name", &name)],
                                        )),
                                        cx,
                                    );
                                    let _ = view.update(cx, |this, cx| {
                                        this.reload_after_change(window, cx)
                                    });
                                }
                                Err(e) => notify_error(
                                    t_args("manage.updates.go_back_failed", &[("name", &name)]),
                                    &e,
                                    window,
                                    cx,
                                ),
                            });
                        })
                        .detach();
                    true
                })
        });
    }

    pub(super) fn add_custom_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.wine.custom.prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |_, _, cx| {
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| {
                        if !s.custom_wine_paths.contains(&path) {
                            s.custom_wine_paths.push(path);
                        }
                    });
                    b.bus.emit(Event::WineVersionsChanged);
                });
            });
        })
        .detach();
    }

    fn render_release(
        &self,
        kind: ReleaseKind,
        release: &Release,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let key = release_key(release);
        let op = self.ops.read(cx).running.get(&key).map(|op| op.snapshot());
        let installed = release.installed();
        let latest = sources::is_latest_release(release);
        let featured = latest && !searching;
        let has_update = installed && release.has_update == Some(true);
        let size = if installed && release.disksize > 0 {
            release.disksize
        } else {
            release.downsize
        };
        let meta = [
            (!release.date.is_empty()).then(|| {
                t_args(
                    "manage.wine.released",
                    &[("date", &irori_ui::dates::localized_date(&release.date))],
                )
                .to_string()
            }),
            format::size(size),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");

        let actions: AnyElement = match (&op, installed) {
            (Some(_), _) => {
                let cancel_key = key.clone();
                Button::new("cancel")
                    .small()
                    .outline()
                    .label(t("manage.wine.cancel"))
                    .on_click(move |_, _, cx| cancel_install(&cancel_key, cx))
                    .into_any_element()
            }
            (None, true) => {
                let (upd, rem) = (release.clone(), release.clone());
                h_flex()
                    .gap_1()
                    .items_center()
                    .when(has_update, |this| {
                        this.child(
                            Button::new("update")
                                .primary()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label(t("manage.wine.update"))
                                .on_click(move |_, _, cx| {
                                    start_install(upd.clone(), false, cx);
                                }),
                        )
                    })
                    .child(
                        Button::new("remove")
                            .ghost()
                            .small()
                            .label(t("manage.wine.remove"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_remove(rem.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            }
            (None, false) => {
                let r = release.clone();
                Button::new("install")
                    .small()
                    .icon(IconName::Download)
                    .label(t("manage.wine.install"))
                    .map(|b| if latest { b.primary() } else { b.outline() })
                    .on_click(move |_, _, cx| {
                        start_install(r.clone(), false, cx);
                    })
                    .into_any_element()
            }
        };

        let mut head = h_flex().gap_2().flex_wrap().items_center().child(
            div()
                .font_semibold()
                .truncate()
                .map(|d| if featured { d.text_sm() } else { d.text_xs() })
                .child(release.version.clone()),
        );
        if latest {
            head = head.child(pill(
                t("manage.wine.tag.rolling_channel"),
                PillTone::Accent,
                false,
                cx,
            ));
        }
        if installed && !(featured && has_update) {
            head = head.child(pill(
                t("manage.wine.tag.installed"),
                PillTone::Success,
                true,
                cx,
            ));
        }
        if has_update {
            head = head.child(pill(
                t("manage.wine.tag.update_available"),
                PillTone::Warning,
                true,
                cx,
            ));
        }

        let muted = muted_color(cx);
        let notes_link = irori_ui::web_url(&release.release_notes_link).map(|url| {
            Link::new(eid("notes", &key))
                .href(url)
                .child(t("manage.wine.release_notes"))
        });

        if featured {
            let meta_row = h_flex()
                .gap_3()
                .flex_wrap()
                .text_xs()
                .text_color(muted)
                .child(meta)
                .children(notes_link);
            let info = v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(head)
                .child(div().text_xs().text_color(muted).child(t_args(
                    "manage.wine.latest_hint",
                    &[("source", source_label(kind))],
                )))
                .child(meta_row);
            let bc = if has_update {
                theme.warning.opacity(0.42)
            } else if installed {
                theme.success.opacity(0.32)
            } else {
                theme.primary.opacity(0.32)
            };
            return v_flex()
                .id(eid("release", &key))
                .w_full()
                .p_3p5()
                .gap_2()
                .rounded(theme.radius_lg)
                .bg(theme.group_box)
                .border_1()
                .border_color(bc)
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .items_center()
                        .child(info)
                        .child(div().flex_shrink_0().child(actions)),
                )
                .children(op.as_ref().map(|l| render_op(l, cx)))
                .into_any_element();
        }

        let border_hover = theme.primary.opacity(0.36);
        let top_block = v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(head)
            .when(!meta.is_empty(), |col| {
                col.child(div().text_xs().text_color(muted).truncate().child(meta))
            });
        let bottom_row = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .child(div().min_w_0().text_xs().children(notes_link))
            .child(div().flex_shrink_0().child(actions));

        capsule_card(installed || has_update, cx)
            .id(eid("release", &key))
            .debug_selector(move || format!("wine-capsule-{key}"))
            .h_full()
            .justify_between()
            .gap_2p5()
            .when(has_update, |c| c.border_color(theme.warning.opacity(0.42)))
            .when(!installed && !has_update, |c| {
                c.hover(move |s| s.border_color(border_hover))
            })
            .child(top_block)
            .children(op.as_ref().map(|l| render_op(l, cx)))
            .child(bottom_row)
            .into_any_element()
    }

    fn render_more_sources_popover(
        &self,
        kind: ReleaseKind,
        available: &[ReleaseKind],
        other_selected: bool,
        cx: &mut Context<Self>,
    ) -> Popover {
        let groups = sources::grouped_sources(available);
        let (view, toggle) = (cx.entity().downgrade(), cx.entity().downgrade());
        let trigger = Button::new("wine-more-builds")
            .debug_selector(|| "wine-more-builds".into())
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .map(|b| {
                if other_selected {
                    b.primary().label(source_label(kind))
                } else {
                    b.outline().label(t("manage.wine.more_builds"))
                }
            });
        Popover::new("wine-more-builds-popover")
            .appearance(false)
            .anchor(Anchor::TopRight)
            .open(self.more_sources_open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = toggle.update(cx, |this, cx| {
                    this.more_sources_open = open;
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                let t = cx.theme();
                let (fg, primary, hover, radius) = (
                    t.foreground,
                    t.primary,
                    irori_ui::surface::hover_wash(cx),
                    rems(0.6),
                );
                let hairline = irori_ui::surface::hairline_color(cx);
                let mut list = v_flex()
                    .debug_selector(|| "wine-more-builds-list".into())
                    .w(rems(18.5))
                    .max_h(rems(24.))
                    .overflow_y_scrollbar()
                    .gap_1p5();
                for (gix, (group, items)) in groups.iter().enumerate() {
                    let mut sec = v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .when(gix > 0, |s| s.pt_1p5().border_t_1().border_color(hairline))
                        .child(muted_xs(group.label(), cx).px_2().font_semibold());
                    for &source in items {
                        let (sel, v) = (source == kind, view.clone());
                        let desc_tip = sources::source_description(source);
                        let desc_key = format!("more-src-desc-{}", source.type_str());
                        let info_badge = div()
                            .id(eid("more-src-info", source.type_str()))
                            .debug_selector(move || desc_key.clone())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(irori_ui::tooltip::info_tip(
                                format!("wine-src-{}", source.type_str()),
                                desc_tip,
                                cx,
                            ));
                        let item = h_flex()
                            .id(eid("more-src", source.type_str()))
                            .w_full()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .rounded(radius)
                            .border_1()
                            .cursor_pointer()
                            .map(|d| {
                                if sel {
                                    d.bg(primary.opacity(0.16))
                                        .border_color(primary.opacity(0.45))
                                } else {
                                    d.border_color(gpui_kit::transparent_black())
                                        .hover(move |s| s.bg(hover))
                                }
                            })
                            .on_click(move |_, win, cx| {
                                let _ =
                                    v.update(cx, |this, cx| this.select_source(source, win, cx));
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if sel { primary } else { fg })
                                    .child(source_label(source)),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1()
                                    .children(sources::source_badge(source).map(|b| b.pill(cx)))
                                    .child(info_badge),
                            );
                        sec = sec.child(item);
                    }
                    list = list.child(sec);
                }
                irori_ui::surface::popover_frame(list, cx)
            })
    }

    fn render_source(
        &self,
        kind: ReleaseKind,
        inner_scroll: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = muted_color(cx);
        let (radius, bg, border) = {
            let theme = cx.theme();
            (theme.radius_lg, theme.background, theme.border)
        };
        let query = self.search.read(cx).value().trim().to_string();
        let searching = !query.is_empty();
        let available = ReleaseKind::available();
        let quick = sources::quick_sources(available);
        let secondary = sources::secondary_quick_sources(available);
        let other_selected = !quick.contains(&kind) && !secondary.contains(&kind);
        let has_more = available.len() > quick.len() + secondary.len();
        let expanded = self.show_older.contains(&kind);

        let mut pinned_latest: Option<AnyElement> = None;
        let body: AnyElement = match self.lists.get(&kind) {
            None | Some(ListState::Loading) => h_flex()
                .p_4()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("manage.wine.loading"))
                .into_any_element(),
            Some(ListState::Failed {
                message,
                github_token_hint,
            }) => v_flex()
                .p_3()
                .gap_2()
                .child(Alert::error("wine-list-error", message.clone()))
                .when(*github_token_hint, |col| {
                    col.child(
                        h_flex().child(
                            Button::new("wine-failed-add-token")
                                .outline()
                                .small()
                                .rounded(crate::common::PILL)
                                .icon(IconName::KeyRound)
                                .label(t("manage.github.add_token"))
                                .on_click(|_, _, cx| crate::common::open_github_token_settings(cx)),
                        ),
                    )
                })
                .into_any_element(),
            Some(ListState::Loaded(list)) if list.is_empty() => div()
                .p_4()
                .child(
                    EmptyState::new(IconName::Wine, t("manage.wine.empty.title"))
                        .description(t("manage.wine.empty.description")),
                )
                .into_any_element(),
            Some(ListState::Loaded(list)) => {
                let visible = sources::visible_releases(kind, list, &query, expanded);
                if visible.items.is_empty() {
                    div()
                        .p_6()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.wine.no_match"))
                        .into_any_element()
                } else {
                    let mut capsules = Vec::with_capacity(visible.items.len());
                    for r in visible.items {
                        if !searching && pinned_latest.is_none() && sources::is_latest_release(r) {
                            pinned_latest = Some(self.render_release(kind, r, false, cx));
                        } else {
                            capsules.push(self.render_release(kind, r, searching, cx));
                        }
                    }
                    let show_fewer = visible.hidden_count == 0
                        && expanded
                        && query.is_empty()
                        && sources::visible_releases(kind, list, "", false).hidden_count > 0;
                    v_flex()
                        .p_3p5()
                        .gap_3()
                        .when(!capsules.is_empty(), |col| {
                            col.child(capsule_grid(
                                &self.catalog_grid_width,
                                CATALOG_CAPSULE_MIN_REM,
                                CATALOG_CAPSULE_MAX_COLS,
                                capsules,
                                window,
                            ))
                        })
                        .when(visible.hidden_count > 0, |col| {
                            col.child(
                                h_flex().justify_center().pt_1().child(
                                    Button::new("show-older-wine")
                                        .ghost()
                                        .small()
                                        .icon(IconName::ChevronDown)
                                        .label(t_args(
                                            "manage.wine.show_older",
                                            &[("count", &visible.hidden_count.to_string())],
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_older(kind, cx)
                                        })),
                                ),
                            )
                        })
                        .when(show_fewer, |col| {
                            col.child(
                                h_flex().justify_center().pt_1().child(
                                    Button::new("show-fewer-wine")
                                        .ghost()
                                        .small()
                                        .icon(IconName::ChevronUp)
                                        .label(t("manage.wine.show_fewer"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_older(kind, cx)
                                        })),
                                ),
                            )
                        })
                        .into_any_element()
                }
            }
        };

        let mut source_bar = h_flex().gap_1p5().flex_wrap().items_center();
        for &q in &quick {
            source_bar = source_bar.child(choice_pill(
                eid("wine-source", q.type_str()),
                source_label(q),
                q == kind,
                cx,
                cx.listener(move |this, _, w, cx| this.select_source(q, w, cx)),
            ));
        }
        if !secondary.is_empty() {
            source_bar = source_bar.child(div().w(px(1.)).h(rems(1.1)).mx_0p5().bg(border));
            for &q in &secondary {
                source_bar = source_bar.child(choice_pill(
                    eid("wine-source", q.type_str()),
                    source_label(q),
                    q == kind,
                    cx,
                    cx.listener(move |this, _, w, cx| this.select_source(q, w, cx)),
                ));
            }
        }
        if has_more {
            source_bar = source_bar.child(self.render_more_sources_popover(
                kind,
                available,
                other_selected,
                cx,
            ));
        }

        let summary = v_flex()
            .gap_1()
            .px_3()
            .py_2p5()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(source_label(kind)),
                    )
                    .when_some(sources::source_badge(kind), |this, badge| {
                        this.child(badge.pill(cx))
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(sources::source_description(kind)),
            );

        let matched_sources = sources::matching_sources(available, kind, &query);
        let header = v_flex()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(t("manage.wine.pane.download")),
                    )
                    .child(
                        div()
                            .w(rems(16.))
                            .flex_shrink_0()
                            .child(Input::new(&self.search).small()),
                    ),
            )
            .child(source_bar)
            .when(!matched_sources.is_empty(), |col| {
                col.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(muted_xs(t("manage.wine.matching_sources"), cx))
                        .children(matched_sources.into_iter().map(|source| {
                            Button::new(eid("wine-match", source.type_str()))
                                .small()
                                .outline()
                                .label(source_label(source))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_source(source, window, cx)
                                }))
                        })),
                )
            })
            .when_some(
                release_checks::is_github(kind.url())
                    .then(|| {
                        crate::common::github_rate_limit_banner_for_reset(
                            "wine-rate-limit",
                            self.limited_until,
                            None,
                            cx,
                        )
                    })
                    .flatten(),
                |col, banner| col.child(banner),
            );
        let intro = v_flex()
            .w_full()
            .gap_3()
            .child(summary)
            .when_some(pinned_latest, |col, latest| col.child(latest))
            .into_any_element();
        pane_shell(
            "wine-catalog-pane",
            "wine-catalog-scroll",
            inner_scroll,
            header,
            Some(intro),
            body,
            cx,
        )
    }

    fn build_counts(&self) -> (usize, usize) {
        let Some(SystemState::Loaded {
            managed, detected, ..
        }) = &self.system
        else {
            return (0, 0);
        };
        let det: usize = detected.iter().map(|(_, l)| l.len()).sum();
        let pr = managed
            .iter()
            .filter(|r| r.release_kind().is_some_and(ReleaseKind::is_proton))
            .count();
        (managed.len() + det, pr)
    }

    fn render_controls_strip(
        &self,
        irori_protons: usize,
        width: Pixels,
        width_rem: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (group_box, border, radius_lg) = {
            let t = cx.theme();
            (t.group_box, t.border, t.radius_lg)
        };
        let app = models(cx).settings.read(cx).app.clone();
        let picker: AnyElement = if self.build_counts().0 > 0 {
            div()
                .w_full()
                .child(Select::new(&self.default_select).small())
                .into_any_element()
        } else {
            muted_xs(t("manage.wine.controls.default_none"), cx).into_any_element()
        };
        let mut capsules: Vec<AnyElement> = vec![
            h_flex()
                .w_full()
                .min_w_0()
                .px_3p5()
                .py_3()
                .gap_3()
                .items_center()
                .rounded(radius_lg)
                .bg(group_box)
                .border_1()
                .border_color(border)
                .child(icon_tile(IconName::Star, Some(PillTone::Accent), cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(muted_xs(t("manage.wine.controls.default_label"), cx))
                        .child(picker),
                )
                .into_any_element(),
        ];
        if cfg!(target_os = "linux") {
            let on = app.download_proton_to_steam;
            let meta = if on {
                t_args(
                    "manage.wine.controls.share_steam_on",
                    &[("count", &irori_protons.to_string())],
                )
            } else {
                t("manage.wine.controls.share_steam_off")
            };
            let tip = info_tip(
                "wine-steam-share",
                t("manage.wine.controls.share_steam_info"),
                cx,
            );
            capsules.push(
                control_switch_capsule(
                    "wine-share-steam",
                    on,
                    t("manage.wine.controls.share_steam"),
                    meta,
                    Some(tip),
                    cx,
                    |v, _, cx| {
                        let v = *v;
                        backend_op(cx, move |b| {
                            b.settings
                                .update_app(move |s| s.download_proton_to_steam = v);
                        });
                    },
                )
                .into_any_element(),
            );
        }
        if !ReleaseKind::available().is_empty() {
            let on = app.auto_update_components;
            let meta = if on {
                t("manage.wine.controls.auto_update_on")
            } else {
                t("manage.wine.controls.auto_update_off")
            };
            capsules.push(
                control_switch_capsule(
                    "wine-auto-update",
                    on,
                    t("manage.wine.controls.auto_update"),
                    meta,
                    None,
                    cx,
                    |v, _, cx| {
                        let v = *v;
                        backend_op(cx, move |b| {
                            b.settings.update_app(move |s| s.auto_update_components = v);
                        });
                    },
                )
                .into_any_element(),
            );
        }
        let cols = u16::try_from(capsules.len().max(1)).unwrap_or(1);
        let grid_cols = if width > px(0.) {
            capsule_columns((width_rem - 3.).max(0.), CONTROL_CAPSULE_MIN_REM, cols)
        } else {
            cols
        };
        let strip = if grid_cols <= 1 {
            v_flex().w_full().gap_2p5().children(capsules)
        } else {
            div()
                .w_full()
                .grid()
                .grid_cols(grid_cols)
                .gap_3()
                .children(capsules)
        };
        strip
            .id("wine-controls")
            .debug_selector(|| "wine-controls".into())
            .flex_shrink_0()
            .into_any_element()
    }

    fn render_builds(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (total_installed, irori_protons) = self.build_counts();
        let measured = self.viewport_size.get();
        let fallback = irori_ui::style::visible_size(window);
        let width = if measured.width > px(0.) {
            measured.width
        } else {
            fallback.width
        };
        let height = if measured.height > px(0.) {
            measured.height
        } else {
            fallback.height
        };
        let rem = window.rem_size();
        let width_rem = width / rem;
        let height_rem = height / rem;
        let is_narrow = width > px(0.) && width_rem < SPLIT_MIN_WIDTH_REM;
        let page_scroll = is_narrow || (height > px(0.) && height_rem < SPLIT_MIN_HEIGHT_REM);
        let inner_scroll = !page_scroll;
        let installed_width = if width_rem >= 96. {
            rems(29.)
        } else if width_rem >= 74. {
            rems(26.5)
        } else {
            rems(24.)
        };
        let controls = self.render_controls_strip(irori_protons, width, width_rem, cx);

        let workbench: AnyElement = match (self.selected_source, is_narrow) {
            (None, _) => div()
                .w_full()
                .when(inner_scroll, |d| d.flex_1().min_h_0())
                .child(self.render_installed_pane(inner_scroll, cx))
                .into_any_element(),
            (Some(kind), false) => h_flex()
                .w_full()
                .gap_4()
                .when(inner_scroll, |r| r.flex_1().min_h_0().items_stretch())
                .when(!inner_scroll, |r| r.items_start())
                .child(
                    div()
                        .w(installed_width)
                        .min_w(rems(22.))
                        .flex_shrink_0()
                        .when(inner_scroll, |d| d.h_full().min_h_0())
                        .child(self.render_installed_pane(inner_scroll, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(inner_scroll, |d| d.h_full().min_h_0())
                        .child(self.render_source(kind, inner_scroll, window, cx)),
                )
                .into_any_element(),
            (Some(kind), true) => {
                let pane_el = match self.narrow_pane {
                    NarrowPane::Installed => self.render_installed_pane(false, cx),
                    NarrowPane::Download => self.render_source(kind, false, window, cx),
                };
                let bar = seg_group(cx)
                    .w_full()
                    .flex_shrink_0()
                    .child(
                        seg_button(
                            "wine-pane-installed",
                            self.narrow_pane == NarrowPane::Installed,
                            cx,
                            cx.listener(|this, _, _, cx| {
                                this.narrow_pane = NarrowPane::Installed;
                                cx.notify();
                            }),
                        )
                        .debug_selector(|| "wine-pane-installed".into())
                        .flex_1()
                        .child(t_args(
                            "manage.wine.pane.installed_tab",
                            &[("count", &total_installed.to_string())],
                        )),
                    )
                    .child(
                        seg_button(
                            "wine-pane-download",
                            self.narrow_pane == NarrowPane::Download,
                            cx,
                            cx.listener(|this, _, _, cx| {
                                this.narrow_pane = NarrowPane::Download;
                                cx.notify();
                            }),
                        )
                        .debug_selector(|| "wine-pane-download".into())
                        .flex_1()
                        .child(t("manage.wine.pane.download")),
                    );
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(bar)
                    .child(div().w_full().child(pane_el))
                    .into_any_element()
            }
        };

        let content = v_flex()
            .id("wine-content")
            .debug_selector(|| "wine-content".into())
            .w_full()
            .px_6()
            .py_4()
            .gap_4()
            .child(controls)
            .child(workbench);
        if page_scroll {
            page_scroll_wrap("wine-content-scroll", content)
        } else {
            content.flex_1().min_h_0().into_any_element()
        }
    }
}

impl Render for WineManagerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.wine.search"), window, cx)
            });
            self.installed_search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.wine.installed.search"), window, cx)
            });
            self.prefix_search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.wine.prefixes.search"), window, cx)
            });
        }
        let muted = muted_color(cx);
        let (fg, border, warning) = {
            let theme = cx.theme();
            (theme.foreground, theme.border, theme.warning)
        };
        let running = self.ops.read(cx).running.len();
        let (total_installed, _) = self.build_counts();
        let prefix_counts = self.prefix_counts();

        let description = if cfg!(target_os = "macos") {
            t("manage.wine.description_macos")
        } else {
            match running {
                0 => t("manage.wine.description"),
                1 => t("manage.wine.description_running_one"),
                n => t_args(
                    "manage.wine.description_running_other",
                    &[("count", &n.to_string())],
                ),
            }
        };

        let unused_dot = prefix_counts.and_then(|(_, unused)| {
            (unused > 0).then(|| {
                let tip = t_args(
                    "manage.wine.prefixes.hint_unused",
                    &[("count", &unused.to_string())],
                );
                div()
                    .id("wine-prefixes-unused-dot")
                    .w_2()
                    .h_2()
                    .rounded_full()
                    .bg(warning)
                    .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                    .into_any_element()
            })
        });
        let switcher = CapsuleTabs::new("wine-tabs")
            .selected_index(match self.active_tab {
                WineTab::Builds => 0,
                WineTab::Prefixes => 1,
            })
            .child(
                CapsuleTab::new(t("manage.wine.tab.builds"))
                    .debug_selector("wine-tab-builds")
                    .opt_badge((total_installed > 0).then(|| total_installed.to_string().into())),
            )
            .child(
                CapsuleTab::new(t("manage.wine.tab.prefixes"))
                    .debug_selector("wine-tab-prefixes")
                    .opt_badge(
                        prefix_counts
                            .filter(|(total, _)| *total > 0)
                            .map(|(total, _)| total.to_string().into()),
                    )
                    .opt_suffix(unused_dot),
            )
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                let tab = match ix {
                    0 => WineTab::Builds,
                    _ => WineTab::Prefixes,
                };
                this.select_tab(tab, w, cx);
            }));

        let body = match self.active_tab {
            WineTab::Builds => self.render_builds(window, cx),
            WineTab::Prefixes => self.render_prefixes(cx),
        };
        let size_cell = self.viewport_size.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if size_cell.replace(bounds.size) != bounds.size {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .child(measure)
            .child(
                v_flex()
                    .id("wine-header")
                    .debug_selector(|| "wine-header".into())
                    .flex_shrink_0()
                    .w_full()
                    .flex_shrink_0()
                    .px_6()
                    .pt_6()
                    .pb_4()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_4()
                            .flex_wrap()
                            .items_start()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_bold()
                                            .text_color(fg)
                                            .child(t("manage.wine.title")),
                                    )
                                    .child(div().text_sm().text_color(muted).child(description)),
                            )
                            .child(
                                h_flex()
                                    .gap_2p5()
                                    .flex_shrink_0()
                                    .items_center()
                                    .child(switcher)
                                    .child(
                                        Button::new("wine-folders-options")
                                            .outline()
                                            .small()
                                            .icon(IconName::SlidersHorizontal)
                                            .label(t("manage.wine.folders_options"))
                                            .on_click(|_, _, cx| {
                                                irori_ui::navigate(
                                                    irori_ui::Route::Settings(
                                                        "advanced/compat".into(),
                                                    ),
                                                    cx,
                                                )
                                            }),
                                    )
                                    .child(
                                        Button::new("refresh-wine")
                                            .outline()
                                            .small()
                                            .icon(IconName::RefreshCw)
                                            .label(t("manage.wine.refresh"))
                                            .loading(self.refreshing)
                                            .disabled(self.refreshing)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.refresh(window, cx)
                                            })),
                                    ),
                            ),
                    ),
            )
            .child(body)
    }
}
