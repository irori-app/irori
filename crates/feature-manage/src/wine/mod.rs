//! The Wine & Proton manager ([`Route::WineManager`](irori_ui::Route::WineManager)):
//! a 3-tab workspace (`Builds`, `Prefixes`, `Settings`) with a compact 1-line
//! header, flat split workbench for installed & downloadable builds, safe Trash
//! cleanup for unused prefixes, and integrated Steam/Proton/folder settings.

mod catalog;
mod data;
mod installed;
mod installed_pane;
mod installed_rows;
mod modals;
mod prefixes;
mod settings_tab;
mod sources;
mod ui;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, canvas, div, px,
};
use irori_core::WineInstallation;
use irori_runtime::manager::{Release, ReleaseKind};
use irori_ui::components::{CapsuleTab, CapsuleTabs, PageHeader};
use irori_ui::focus_zones::{NextTab, PrevTab, ZoneSlot, register_zone};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::hairline_color;
use irori_ui::wine_installs::{WineOps, wine_ops};

use crate::common::{backend_op, plain_tooltip};
use installed::{OriginFilter, WineOrigin};
use settings_tab::{
    CpuLevelChoice, FolderField, cpu_level_choices, cpu_level_index, crossover_placeholder,
};

const PROGRESS_TICK: Duration = Duration::from_millis(300);

pub(super) fn source_label(kind: ReleaseKind) -> &'static str {
    kind.type_str()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WineTab {
    Builds,
    Prefixes,
    Settings,
}

impl WineTab {
    const ALL: [Self; 3] = [Self::Builds, Self::Prefixes, Self::Settings];

    fn index(self) -> usize {
        match self {
            Self::Builds => 0,
            Self::Prefixes => 1,
            Self::Settings => 2,
        }
    }

    fn from_index(ix: usize) -> Self {
        match ix {
            0 => Self::Builds,
            1 => Self::Prefixes,
            _ => Self::Settings,
        }
    }

    fn stepped(self, delta: isize) -> Self {
        let len = Self::ALL.len();
        let idx = self.index();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NarrowPane {
    Installed,
    Download,
}

#[derive(Clone)]
pub(super) enum ListState {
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
pub(super) struct DefaultBuildChoice {
    pub(super) value: SharedString,
    pub(super) title: SharedString,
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

/// Unified Wine & Proton manager view: `Builds`, `Prefixes`, and `Settings`.
pub struct WineManagerView {
    focus_handle: FocusHandle,
    active_tab: WineTab,
    narrow_pane: NarrowPane,
    selected_source: Option<ReleaseKind>,
    more_sources_open: bool,
    show_older: HashSet<ReleaseKind>,
    lists: HashMap<ReleaseKind, ListState>,
    refreshing_kind: Option<ReleaseKind>,
    /// GitHub's API budget is used up until this unix time.
    limited_until: Option<u64>,
    search: Entity<InputState>,
    installed_search: Entity<InputState>,
    installed_search_open: bool,
    prefix_search: Entity<InputState>,
    origin_filter: OriginFilter,
    collapsed_origins: HashSet<WineOrigin>,
    prefix_filter: prefixes::PrefixFilter,
    default_select: Entity<SelectState<Vec<DefaultBuildChoice>>>,
    cpu_level_select: Entity<SelectState<Vec<CpuLevelChoice>>>,
    compat_tools_input: Entity<InputState>,
    prefix_dir_input: Entity<InputState>,
    crossover_bottles_input: Entity<InputState>,
    viewport_size: Rc<Cell<Size<Pixels>>>,
    catalog_grid_width: Rc<Cell<Pixels>>,
    system: Option<SystemState>,
    prefixes: Option<prefixes::PrefixState>,
    ops: Entity<WineOps>,
    seen_revision: u64,
    ticking: bool,
    placeholder_language: String,
    _ticker: Option<Task<()>>,
    system_task: Option<Task<()>>,
    prefixes_task: Option<Task<()>>,
    list_tasks: HashMap<ReleaseKind, Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl WineManagerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_inner(None, window, cx)
    }

    /// Switch the active Wine & Proton tab by route id (`"builds"`, `"prefixes"`,
    /// `"settings"`).
    pub fn set_tab_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let next = match id {
            "prefixes" => WineTab::Prefixes,
            "settings" => WineTab::Settings,
            _ => WineTab::Builds,
        };
        self.select_tab(next, window, cx);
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
        let focus_handle = cx.focus_handle();
        let app = models(cx).settings.read(cx).app.clone();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.search")));
        let installed_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.installed.search")));
        let prefix_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.wine.prefixes.search")));
        let default_select =
            cx.new(|cx| SelectState::new(Vec::<DefaultBuildChoice>::new(), None, window, cx));
        let cpu_level_select = cx.new(|cx| {
            SelectState::new(
                cpu_level_choices(),
                Some(cpu_level_index(app.proton_cpu_level)),
                window,
                cx,
            )
        });
        let compat_tools_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.settings.download_folder_placeholder"))
                .default_value(app.compat_tools_path.clone())
        });
        let prefix_dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.wine.settings.prefixes_folder_placeholder"))
                .default_value(app.default_wine_prefix_dir.clone())
        });
        let crossover_bottles_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crossover_placeholder())
                .default_value(app.crossover_bottles_path.clone())
        });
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
            cx.subscribe(&compat_tools_input, |this, input, event, cx| match event {
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    let val = input.read(cx).value().to_string();
                    this.commit_folder_field(FolderField::CompatTools, &val, cx);
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe(&prefix_dir_input, |this, input, event, cx| match event {
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    let val = input.read(cx).value().to_string();
                    this.commit_folder_field(FolderField::PrefixDir, &val, cx);
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe(
                &crossover_bottles_input,
                |this, input, event, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        let val = input.read(cx).value().to_string();
                        this.commit_folder_field(FolderField::CrossoverBottles, &val, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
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
            cx.subscribe_in(
                &cpu_level_select,
                window,
                |_, _, event: &SelectEvent<Vec<CpuLevelChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(level)) = event {
                        let level = *level;
                        if models(cx).settings.read(cx).app.proton_cpu_level != level {
                            backend_op(cx, move |b| {
                                b.settings.update_app(move |s| s.proton_cpu_level = level);
                            });
                        }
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
                this.sync_settings_controls(window, cx);
                this.load_system(window, cx);
                if this.prefixes.is_some() {
                    this.load_prefixes(window, cx);
                }
                cx.notify();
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
            focus_handle,
            active_tab: WineTab::Builds,
            narrow_pane: NarrowPane::Installed,
            selected_source,
            more_sources_open: false,
            show_older: HashSet::new(),
            lists,
            refreshing_kind: None,
            limited_until: None,
            search,
            installed_search,
            installed_search_open: false,
            prefix_search,
            origin_filter: OriginFilter::All,
            collapsed_origins: HashSet::new(),
            prefix_filter: prefixes::PrefixFilter::All,
            default_select,
            cpu_level_select,
            compat_tools_input,
            prefix_dir_input,
            crossover_bottles_input,
            viewport_size: Rc::new(Cell::new(Size::default())),
            catalog_grid_width: Rc::new(Cell::new(px(0.))),
            system: None,
            prefixes: None,
            ops,
            seen_revision,
            ticking: false,
            placeholder_language: irori_ui::i18n::language(),
            _ticker: None,
            system_task: None,
            prefixes_task: None,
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
        if self.active_tab == WineTab::Settings {
            self.commit_all_folder_fields(cx);
        }
        self.active_tab = tab;
        self.more_sources_open = false;
        if tab == WineTab::Prefixes && self.prefixes.is_none() {
            self.load_prefixes(window, cx);
        } else if tab == WineTab::Settings {
            self.sync_settings_controls(window, cx);
        }
        cx.notify();
    }

    fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.active_tab.stepped(delta);
        self.select_tab(next, window, cx);
    }

    pub(super) fn select_source(
        &mut self,
        kind: ReleaseKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn toggle_older(&mut self, kind: ReleaseKind, cx: &mut Context<Self>) {
        if !self.show_older.remove(&kind) {
            self.show_older.insert(kind);
        }
        cx.notify();
    }

    pub(super) fn reload_after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kinds: Vec<ReleaseKind> = self.lists.keys().copied().collect();
        for kind in kinds {
            self.load_list(kind, false, window, cx);
        }
        self.load_system(window, cx);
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
            WineTab::Settings => {
                self.commit_all_folder_fields(cx);
                self.sync_settings_controls(window, cx);
                self.load_system(window, cx);
                self.load_prefixes(window, cx);
            }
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

    pub(super) fn build_counts(&self) -> (usize, usize) {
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

    fn sync_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = irori_ui::i18n::language();
        if language == self.placeholder_language {
            return;
        }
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
        self.compat_tools_input.update(cx, |s, cx| {
            s.set_placeholder(
                t("manage.wine.settings.download_folder_placeholder"),
                window,
                cx,
            )
        });
        self.prefix_dir_input.update(cx, |s, cx| {
            s.set_placeholder(
                t("manage.wine.settings.prefixes_folder_placeholder"),
                window,
                cx,
            )
        });
        let level = models(cx).settings.read(cx).app.proton_cpu_level;
        self.cpu_level_select.update(cx, |sel, cx| {
            sel.set_items(cpu_level_choices(), window, cx);
            sel.set_selected_index(Some(cpu_level_index(level)), window, cx);
        });
        self.sync_default_select(window, cx);
    }
}

impl Focusable for WineManagerView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WineManagerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_placeholders(window, cx);
        register_zone(ZoneSlot::Content, &self.focus_handle, window, cx);
        let warning = cx.theme().warning;
        let hairline = hairline_color(cx);
        let (total_installed, _) = self.build_counts();
        let prefix_counts = self.prefix_counts();

        let unused_dot = prefix_counts.and_then(|(_, unused)| {
            (unused > 0).then(|| {
                let tip = if unused == 1 {
                    t("manage.wine.prefixes.unused_one")
                } else {
                    t_args(
                        "manage.wine.prefixes.unused_other",
                        &[("count", &unused.to_string())],
                    )
                };
                div()
                    .id("wine-prefixes-unused-dot")
                    .w_1p5()
                    .h_1p5()
                    .rounded_full()
                    .bg(warning)
                    .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                    .into_any_element()
            })
        });
        let switcher = CapsuleTabs::new("wine-tabs")
            .selected_index(self.active_tab.index())
            .child(
                CapsuleTab::new(t("manage.wine.tab.builds"))
                    .icon(IconName::Package)
                    .debug_selector("wine-tab-builds")
                    .opt_badge((total_installed > 0).then(|| total_installed.to_string().into())),
            )
            .child(
                CapsuleTab::new(t("manage.wine.tab.prefixes"))
                    .icon(IconName::Folder)
                    .debug_selector("wine-tab-prefixes")
                    .opt_badge(
                        prefix_counts
                            .filter(|(total, _)| *total > 0)
                            .map(|(total, _)| total.to_string().into()),
                    )
                    .opt_suffix(unused_dot),
            )
            .child(
                CapsuleTab::new(t("manage.wine.tab.settings"))
                    .icon(IconName::SlidersHorizontal)
                    .debug_selector("wine-tab-settings"),
            )
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                this.select_tab(WineTab::from_index(*ix), w, cx);
            }));

        let title = if cfg!(target_os = "macos") {
            t("manage.wine.title_macos")
        } else {
            t("manage.wine.title")
        };

        let header = div()
            .id("wine-header")
            .debug_selector(|| "wine-header".into())
            .flex_shrink_0()
            .w_full()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(hairline)
            .child(
                PageHeader::new(title).action(switcher).action(
                    Button::new("refresh-wine")
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .tooltip(t("manage.wine.refresh"))
                        .accessibility_label(t("manage.wine.refresh"))
                        .loading(self.refreshing_kind.is_some())
                        .disabled(self.refreshing_kind.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
                ),
            );

        let body = match self.active_tab {
            WineTab::Builds => self.render_builds(window, cx),
            WineTab::Prefixes => self.render_prefixes(window, cx),
            WineTab::Settings => self.render_settings_tab(window, cx),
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
            .id("wine-manager-view")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &PrevTab, w, cx| this.step_tab(-1, w, cx)))
            .on_action(cx.listener(|this, _: &NextTab, w, cx| this.step_tab(1, w, cx)))
            .relative()
            .size_full()
            .min_h_0()
            .child(measure)
            .child(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests;
