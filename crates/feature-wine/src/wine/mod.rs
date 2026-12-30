//! The Wine & Proton manager ([`Route::WineManager`](irori_ui::Route::WineManager)):
//! a 3-tab workspace (`Builds`, `Prefixes`, `Settings`) with a compact 1-line
//! header, flat split workbench for installed & downloadable builds, safe Trash
//! cleanup for unused prefixes, and integrated Steam/Proton/folder settings.

mod catalog;
mod clone_prefix_modal;
mod data;
mod header;
mod installed;
mod installed_pane;
mod installed_rows;
mod modals;
#[cfg(test)]
pub(crate) use modals::{WineConfirmSpec, open_wine_confirm_dialog};
mod move_prefix_modal;
mod new_prefix_modal;
#[cfg(target_os = "linux")]
mod next;
mod prefix_detail;
mod prefix_menu;
mod prefix_mode_bar;
mod prefixes;
mod release_card;
mod settings_tab;
mod sources;
mod ui;

pub use move_prefix_modal::open_move_to_prefix_modal;
pub use new_prefix_modal::open_new_prefix_modal;
pub use prefix_detail::PrefixDetailView;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::component::v_flex;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Size, Styled as _, Subscription,
    Task, Window, canvas, px, rems,
};
use irori_core::GameId;
use irori_runtime::manager::{Release, ReleaseKind};
use irori_settings_schema::WineInstallation;
use irori_ui::focus_zones::{NextTab, PrevTab, ZoneSlot, register_zone};
use irori_ui::i18n::{LanguageStamp, t};
use irori_ui::models;
use irori_ui_dialogs::wine_installs::{WineOps, wine_ops};

use crate::common::backend_op;
use installed::{OriginFilter, WineOrigin};
use settings_tab::{
    CpuLevelChoice, FolderField, cpu_level_choices, cpu_level_index, crossover_placeholder,
};

const PROGRESS_TICK: Duration = Duration::from_millis(300);
pub(super) const SPLIT_MIN_WIDTH_REM: f32 = 58.;

pub(super) fn source_label(kind: ReleaseKind) -> &'static str {
    kind.type_str()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WineTab {
    Builds,
    Prefixes,
    Settings,
}

impl WineTab {
    const ALL: [Self; 3] = [Self::Builds, Self::Prefixes, Self::Settings];

    pub(super) fn index(self) -> usize {
        self as usize
    }

    pub(super) fn from_index(ix: usize) -> Self {
        Self::ALL.get(ix).copied().unwrap_or(Self::Settings)
    }

    pub(super) fn stepped(self, delta: isize) -> Self {
        let len = Self::ALL.len();
        let next = if delta >= 0 {
            (self.index() + 1) % len
        } else {
            (self.index() + len - 1) % len
        };
        Self::from_index(next)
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
        pinned_games: HashMap<String, Vec<(GameId, String)>>,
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

fn update_policy(release: &Release, cx: &App) -> SharedString {
    if !release.is_latest() {
        return t("manage.wine.fixed");
    }
    let on = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .auto_update_components;
    let state = t(if on {
        "manage.wine.settings.state_on"
    } else {
        "manage.wine.settings.state_off"
    });
    format!("{} · {state}", t("manage.wine.tag.auto_updates")).into()
}

pub(super) fn release_is_default(release: &Release, default_bin: &str) -> bool {
    !default_bin.is_empty()
        && (release.installation().is_some_and(|w| w.bin == default_bin)
            || release
                .install_dir
                .as_deref()
                .is_some_and(|d| !d.is_empty() && default_bin.starts_with(d)))
}

/// Installed games explicitly pinned to `release` via per-game `wineVersion`.
pub(super) fn pinned_games_for_release(
    release: &Release,
    pinned_games: &HashMap<String, Vec<(GameId, String)>>,
) -> Vec<(GameId, String)> {
    let mut out: Vec<(GameId, String)> = Vec::new();
    for (bin, games) in pinned_games {
        if release_is_default(release, bin) {
            for (id, title) in games {
                if !out.iter().any(|(existing, _)| existing == id) {
                    out.push((id.clone(), title.clone()));
                }
            }
        }
    }
    irori_core::util::sort_by_key(&mut out, |(_, title)| title.to_lowercase());
    out
}

/// Unified Wine & Proton manager view: `Builds`, `Prefixes`, and `Settings`.
pub struct WineManagerView {
    #[cfg(target_os = "linux")]
    next_panel: Option<Entity<next::Panel>>,
    focus_handle: FocusHandle,
    active_tab: WineTab,
    narrow_pane: NarrowPane,
    split_view: bool,
    selected_source: Option<ReleaseKind>,
    more_sources_open: bool,
    show_older: HashSet<ReleaseKind>,
    lists: HashMap<ReleaseKind, ListState>,
    refreshing_kind: Option<ReleaseKind>,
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
    shared_prefix_input: Entity<InputState>,
    last_shared_prefix: Option<String>,
    prefix_choices: Option<Vec<irori_services::PrefixChoice>>,
    viewport_size: Rc<Cell<Size<Pixels>>>,
    catalog_grid_width: Rc<Cell<Pixels>>,
    system: Option<SystemState>,
    prefixes: Option<prefixes::PrefixState>,
    ops: Entity<WineOps>,
    seen_revision: u64,
    ticking: bool,
    language: LanguageStamp,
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

    fn wine_input(
        ph: SharedString,
        def: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(ph)
                .default_value(def)
        })
    }

    fn new_inner(
        initial_releases: Option<(ReleaseKind, Vec<Release>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let app = models(cx).settings.read(cx).app.clone();
        let mut make_input =
            |ph, def, cx: &mut Context<Self>| Self::wine_input(ph, def, window, cx);
        let search = make_input(t("manage.wine.search"), String::new(), cx);
        let installed_search = make_input(t("manage.wine.installed.search"), String::new(), cx);
        let prefix_search = make_input(t("manage.wine.prefixes.search"), String::new(), cx);
        let compat_tools_input = make_input(
            t("manage.wine.settings.download_folder_placeholder"),
            app.compat_tools_path.clone(),
            cx,
        );
        let prefix_dir_input = make_input(
            t("manage.wine.settings.prefixes_folder_placeholder"),
            app.default_wine_prefix_dir.clone(),
            cx,
        );
        let crossover_bottles_input = make_input(
            crossover_placeholder().into(),
            app.crossover_bottles_path.clone(),
            cx,
        );
        let shared_prefix_input = make_input(
            t("manage.wine.prefixes.shared_prefix"),
            app.game.wine_prefix.clone(),
            cx,
        );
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
        let (ops, m) = (wine_ops(cx), models(cx).clone());
        let mut subscriptions = vec![
            cx.subscribe(&search, |_, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&installed_search, |_, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&prefix_search, |this, _, e, cx| {
                if matches!(e, InputEvent::Change) {
                    this.refresh_prefix_filter(cx);
                }
            }),
            cx.subscribe_in(
                &default_select,
                window,
                |this, _, e: &SelectEvent<Vec<DefaultBuildChoice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(bin)) = e
                        && let Some(wine) = this.find_installation_by_bin(bin.as_ref())
                    {
                        this.set_default_wine(wine, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &cpu_level_select,
                window,
                |_, _, e: &SelectEvent<Vec<CpuLevelChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(level)) = e
                        && models(cx).settings.read(cx).app.proton_cpu_level != *level
                    {
                        let level = *level;
                        backend_op(cx, move |b| {
                            b.settings.update_app(move |s| s.proton_cpu_level = level);
                        });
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
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.sync_settings_controls(window, cx);
                this.load_system(window, cx);
                if this.prefixes.is_some() {
                    this.load_prefixes(window, cx);
                }
                cx.notify();
            }),
            cx.observe_in(&m.library, window, |this, _, window, cx| {
                if this.system.is_some() {
                    this.load_system(window, cx);
                }
                if this.prefixes.is_some() {
                    this.load_prefixes(window, cx);
                }
            }),
            cx.observe(&m.components, |_, _, cx| cx.notify()),
        ];
        for (input, field) in [
            (&compat_tools_input, FolderField::CompatTools),
            (&prefix_dir_input, FolderField::PrefixDir),
            (&crossover_bottles_input, FolderField::CrossoverBottles),
        ] {
            subscriptions.push(
                cx.subscribe(input, move |this, input, event, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        let val = input.read(cx).value().to_string();
                        this.commit_folder_field(field, &val, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
            );
        }
        subscriptions.push(cx.subscribe_in(
            &shared_prefix_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.commit_shared_prefix_input(window, cx);
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        ));
        let seen_revision = ops.read(cx).revision;
        let selected_source = initial_releases
            .as_ref()
            .map(|(k, _)| *k)
            .or_else(|| ReleaseKind::available().first().copied());
        let seeded = initial_releases.is_some();
        let mut lists = HashMap::new();
        if let Some((kind, releases)) = initial_releases {
            lists.insert(kind, ListState::Loaded(releases));
        }
        let mut this = Self {
            #[cfg(target_os = "linux")]
            next_panel: irori_runtime::next_hud::supported().then(|| cx.new(next::Panel::new)),
            focus_handle: cx.focus_handle(),
            active_tab: WineTab::Builds,
            narrow_pane: NarrowPane::Installed,
            split_view: false,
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
            shared_prefix_input,
            last_shared_prefix: None,
            prefix_choices: None,
            viewport_size: Rc::new(Cell::new(Size::default())),
            catalog_grid_width: Rc::new(Cell::new(px(0.))),
            system: None,
            prefixes: None,
            ops,
            seen_revision,
            ticking: false,
            language: LanguageStamp::new(),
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

    pub(super) fn select_tab(&mut self, tab: WineTab, window: &mut Window, cx: &mut Context<Self>) {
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
            self.load_prefix_choices_for_options(window, cx);
        }
        cx.notify();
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

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                self.load_prefix_choices_for_options(window, cx);
            }
        }
    }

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

    pub(super) fn viewport_dims(&self, window: &Window) -> Size<Pixels> {
        let m = self.viewport_size.get();
        let f = irori_ui::style::visible_size(window);
        gpui_kit::size(
            if m.width > px(0.) { m.width } else { f.width },
            if m.height > px(0.) {
                m.height
            } else {
                f.height
            },
        )
    }

    pub(super) fn managed_disk_bytes(&self) -> u64 {
        match &self.system {
            Some(SystemState::Loaded { managed, .. }) => managed.iter().map(|r| r.disksize).sum(),
            _ => 0,
        }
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
        if !self.language.changed() {
            return;
        }
        for (input, ph) in [
            (&self.search, t("manage.wine.search")),
            (&self.installed_search, t("manage.wine.installed.search")),
            (&self.prefix_search, t("manage.wine.prefixes.search")),
            (
                &self.compat_tools_input,
                t("manage.wine.settings.download_folder_placeholder"),
            ),
            (
                &self.prefix_dir_input,
                t("manage.wine.settings.prefixes_folder_placeholder"),
            ),
            (
                &self.shared_prefix_input,
                t("manage.wine.prefixes.shared_prefix"),
            ),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }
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
        let header = self.render_header(window, cx);
        let body = match self.active_tab {
            WineTab::Builds => self.render_builds(window, cx),
            WineTab::Prefixes => self.render_prefixes(window, cx),
            WineTab::Settings => self.render_settings_tab(window, cx),
        };
        let size_cell = self.viewport_size.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if size_cell.replace(bounds.size) != bounds.size {
                    window.request_animation_frame();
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
            .max_w(rems(160.))
            .min_h_0()
            .child(measure)
            .child(header)
            .child(body)
    }
}

#[cfg(test)]
mod tests;
