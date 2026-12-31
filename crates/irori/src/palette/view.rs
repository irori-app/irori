//! The palette's view: the search field and its grouped rows, and beside them
//! a preview of the highlighted row. Commands, pages, and settings are built
//! and pre-folded once when the palette opens; games are scored per query with
//! the library's search and drawn with their cover, while groups reorder
//! dynamically by relevance and host context.
//!
//! → on a game lists that game's actions (a second level, searched like the
//! first); ←, Escape and the "Back" row return to the first level.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::base::actions::Cancel;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{Enter as InputEnter, Escape as InputEscape, MoveLeft, MoveRight};
use gpui_kit::component::{ActiveTheme as _, IndexPath, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use irori_core::{GameId, GameInfo, StatusKind};
use irori_ui::art::LruImageCache;
use irori_ui::i18n::t;
use irori_ui::models;

use super::entry::Entry;
use super::preview::PreviewPane;
#[cfg(test)]
use super::score::GroupKind;
use super::score::{EntryKind, ScopeFilter, ShownGroup, parse_input, rewrite_scope};
use super::search::MAX_GAMES;
use super::{PaletteTarget, run_target};
use groups::live_games;

/// Where the palette shows (`Dialog` for `Ctrl+K`, `Window` for Quick Launcher).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Dialog,
    Window,
}

#[derive(Clone)]
pub(super) struct Row {
    pub(super) entry: Entry,
    pub(super) target: PaletteTarget,
    pub(super) game: Option<Arc<GameInfo>>,
    /// Game a command row acts on (previewed beside the list, drawn as a command).
    pub(super) about: Option<Arc<GameInfo>>,
    pub(super) detail: Option<SharedString>,
    pub(super) setting_path: Option<&'static str>,
    pub(super) help: Option<SharedString>,
    pub(super) badge_count: Option<usize>,
    pub(super) accent_color: Option<SharedString>,
    pub(super) status_pill: Option<(SharedString, irori_ui::components::PillTone)>,
}

impl Row {
    pub(super) fn command(entry: Entry, target: PaletteTarget) -> Self {
        Self {
            entry,
            target,
            game: None,
            about: None,
            detail: None,
            setting_path: None,
            help: None,
            badge_count: None,
            accent_color: None,
            status_pill: None,
        }
    }

    /// The game the preview shows for this row.
    pub(super) fn previewed_game(&self) -> Option<&Arc<GameInfo>> {
        self.game.as_ref().or(self.about.as_ref())
    }

    fn item(&self) -> CommandItem {
        if let Some(game) = self.game.clone() {
            let label = self.entry.label.clone();
            return self
                .entry
                .item_with(move |_, cx| rows::game_row(game.clone(), label.clone(), cx));
        }
        let row = self.clone();
        self.entry
            .item_with(move |window, cx| rows::command_row(&row, window, cx))
    }
}

/// The width below which the preview is left out, in rems of the window.
const PREVIEW_ROOM_REMS: f32 = 46.;

/// Whether `window` leaves room for the preview beside the list.
pub(super) fn is_wide(window: &Window) -> bool {
    irori_ui::style::visible_size(window).width >= window.rem_size() * PREVIEW_ROOM_REMS
}

/// The palette's width in `window`: room for the preview when there is.
pub(super) fn width(window: &Window) -> gpui_kit::Pixels {
    let rems = if is_wide(window) { 52. } else { 32. };
    window.rem_size() * rems
}

/// What a game is doing, for its row and its preview.
pub(super) fn state_label(game: &GameInfo, kind: Option<StatusKind>) -> SharedString {
    match kind {
        Some(StatusKind::Playing) => t("shell.palette.state_playing"),
        Some(StatusKind::Launching) => t("shell.palette.state_launching"),
        _ if game.is_installed => t("shell.palette.state_installed"),
        _ => t("shell.palette.state_not_installed"),
    }
}

/// Play/resume target for `game` (used by Quick Launcher `Enter`, Dialog
/// `Shift+Enter`, preview primary action, and explicit `play <game>` queries).
pub(super) fn play_or_resume_target(game: &GameInfo, kind: Option<StatusKind>) -> PaletteTarget {
    let id = game.id();
    match kind {
        Some(StatusKind::Playing) => PaletteTarget::BackToGame(id),
        Some(StatusKind::Launching) => PaletteTarget::CancelLaunch(id),
        Some(k) if k.is_busy() => PaletteTarget::Open(id),
        _ if game.is_installed => PaletteTarget::Play(id),
        _ => PaletteTarget::Open(id),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Level {
    Root,
    Game(GameId),
    Random,
    Picked(irori_library::RandomPool, GameId),
    ThemeAndPacks,
    #[cfg(feature = "feature-extensions")]
    Plugins,
}

pub(crate) struct PaletteView {
    state: Entity<CommandState>,
    preview: Entity<PreviewPane>,
    images: Entity<LruImageCache>,
    host: Host,
    level: Level,
    commands: Vec<Row>,
    live: Vec<(GameId, StatusKind)>,
    revision: u64,
    query: String,
    shown: Rc<Vec<ShownGroup>>,
    #[cfg(feature = "feature-extensions")]
    addons_snapshot: Option<irori_extensions_ui::model::AddonsSnapshot>,
    #[cfg(feature = "feature-extensions")]
    busy_plugin_id: Option<String>,
    #[cfg(feature = "feature-extensions")]
    _addons_load: Option<gpui_kit::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PaletteView {
    pub(crate) fn new(host: Host, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let mut subscriptions = vec![
            cx.observe(&m.statuses, |this, _, cx| {
                let live = live_games(cx);
                if live != this.live {
                    this.live = live;
                    this.rebuild(cx);
                }
            }),
            // A game's actions follow its favourite, hidden and status marks.
            cx.observe(&m.library, |this, _, cx| {
                if this.level != Level::Root {
                    this.rebuild(cx);
                }
            }),
            cx.observe(&m.library, |this, library, cx| {
                let revision = library.read(cx).snapshot.revision;
                if revision != this.revision {
                    this.rebuild(cx);
                }
            }),
            cx.observe(&m.settings, |this, _, cx| {
                let live_level = matches!(this.level, Level::ThemeAndPacks);
                #[cfg(feature = "feature-extensions")]
                let live_level = live_level || matches!(this.level, Level::Plugins);
                if live_level {
                    this.rebuild(cx);
                } else {
                    cx.notify();
                }
            }),
        ];
        if host == Host::Window {
            // Only once it had the focus: some desktops report the new
            // window inactive before they hand it the keyboard.
            let mut had_focus = false;
            subscriptions.push(cx.observe_window_activation(window, move |_, window, _| {
                if window.is_window_active() {
                    had_focus = true;
                } else if had_focus {
                    window.remove_window();
                }
            }));
        }
        let images = LruImageCache::new(MAX_GAMES * 2, cx);
        let mut view = Self {
            state: cx.new(|cx| CommandState::new(window, cx)),
            preview: {
                let weak = cx.weak_entity();
                let show_actions = {
                    let weak = weak.clone();
                    move |id: &GameId, window: &mut Window, cx: &mut App| {
                        let id = id.clone();
                        let _ = weak.update(cx, |v, cx| v.set_level(Level::Game(id), window, cx));
                    }
                };
                let run_preview =
                    move |target: PaletteTarget, window: &mut Window, cx: &mut App| {
                        let Some(view) = weak.upgrade() else { return };
                        Self::confirm_target(&view, host, target, window, cx);
                    };
                let preview_images = images.clone();
                cx.new(|cx| {
                    PreviewPane::new(
                        Rc::new(show_actions),
                        Rc::new(run_preview),
                        preview_images,
                        cx,
                    )
                })
            },
            images,
            host,
            level: Level::Root,
            commands: super::command_rows(window, cx),
            live: live_games(cx),
            revision: 0,
            query: String::new(),
            shown: Rc::default(),
            #[cfg(feature = "feature-extensions")]
            addons_snapshot: None,
            #[cfg(feature = "feature-extensions")]
            busy_plugin_id: None,
            #[cfg(feature = "feature-extensions")]
            _addons_load: None,
            _subscriptions: subscriptions,
        };
        view.rebuild(cx);
        #[cfg(feature = "feature-extensions")]
        view.reload_addons(window, cx);
        view
    }

    #[cfg(feature = "feature-extensions")]
    fn sync_plugins_root_row(&mut self, cx: &App) {
        self.commands
            .retain(|r| !matches!(r.target, PaletteTarget::OpenPlugins));
        if irori_ui::models::viewer_mode(cx) {
            return;
        }
        if let Some(snap) = &self.addons_snapshot
            && !snap.extensions.is_empty()
        {
            self.commands
                .push(super::quick_toggle::open_plugins_row(snap.extensions.len()));
        }
    }

    #[cfg(feature = "feature-extensions")]
    fn reload_addons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            Ok(irori_extensions_ui::ops::load_snapshot(b).await)
        });
        self._addons_load = Some(cx.spawn_in(window, async move |this, cx| {
            let snap = task.await.unwrap_or_default();
            if let Err(err) = this.update(cx, |this, cx| {
                this.addons_snapshot = Some(snap);
                this.sync_plugins_root_row(cx);
                this.rebuild(cx);
            }) {
                tracing::debug!("palette view dropped before addons load finished: {err:#}");
            }
        }));
    }

    #[cfg(feature = "feature-extensions")]
    fn toggle_plugin(
        &mut self,
        ext_id: String,
        name: String,
        enable: bool,
        is_store_adapter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_plugin_id.is_some() {
            return;
        }
        self.busy_plugin_id = Some(ext_id.clone());
        self.rebuild(cx);
        let b = irori_ui::backend(cx);
        let port = irori_ui::store_ports::extensions_port(cx);
        let task = irori_ui::run(
            cx,
            irori_extensions_ui::ops::toggle_extension(ext_id, enable, is_store_adapter, b, port),
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.busy_plugin_id = None;
                super::quick_toggle::notify_plugin_toggle_result(&name, res, window, cx);
                irori_extensions_ui::slot_host::refresh_potential_slots(cx);
                this.reload_addons(window, cx);
            }) {
                tracing::debug!("palette view dropped after plugin toggle: {err:#}");
            }
        })
        .detach();
    }

    pub(crate) fn focus(view: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let state = view.read(cx).state.clone();
        state.update(cx, |s, cx| s.focus(window, cx));
    }

    fn sync_input_query(&self, next: String, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        window.defer(cx, move |window, cx| {
            state.update(cx, |s, cx| s.set_query(next, window, cx));
            state.update(cx, |s, cx| s.focus(window, cx));
        });
    }

    fn set_level(&mut self, level: Level, window: &mut Window, cx: &mut Context<Self>) {
        self.level = level;
        self.query.clear();
        self.rebuild(cx);
        self.sync_input_query(String::new(), window, cx);
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.level != Level::Root {
            cx.stop_propagation();
            self.set_level(Level::Root, window, cx);
        } else if self.host == Host::Window && self.query.is_empty() {
            cx.stop_propagation();
            window.remove_window();
        }
    }

    fn row_at(&self, ix: IndexPath) -> Option<&Row> {
        self.shown.get(ix.section)?.rows.get(ix.row)
    }

    fn selected(&self, cx: &App) -> Option<&Row> {
        self.row_at(self.state.read(cx).selected_index()?)
    }

    pub(super) fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.rebuild(cx);
        }
    }

    fn apply_query(&mut self, next: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_query(&next, cx);
        self.sync_input_query(next, window, cx);
    }

    pub(super) fn apply_scope(
        &mut self,
        scope: ScopeFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.level == Level::Root {
            self.apply_query(rewrite_scope(&self.query, scope), window, cx);
        }
    }

    pub(super) fn cycle_scope(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.level == Level::Root {
            let next = parse_input(&self.query).scope.cycle(forward);
            self.apply_scope(next, window, cx);
        }
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = parse_input(&self.query);
        let next = if parsed.scope != ScopeFilter::All && !parsed.text.is_empty() {
            parsed.text.to_owned()
        } else {
            String::new()
        };
        self.apply_query(next, window, cx);
    }

    pub(super) fn total_rows(&self) -> usize {
        self.shown.iter().map(|g| g.rows.len()).sum()
    }

    /// Build a game row for `g`.
    fn make_game_row(&self, g: Arc<GameInfo>, kind: Option<StatusKind>, viewer_mode: bool) -> Row {
        let id = g.id();
        let detail = format!("{} · {}", g.runner().short_name(), state_label(&g, kind));
        let target = if viewer_mode {
            PaletteTarget::Open(id)
        } else {
            match self.host {
                Host::Dialog => PaletteTarget::Open(id),
                Host::Window => play_or_resume_target(&g, kind),
            }
        };
        let entry = Entry::new()
            .label(g.title.clone())
            .keywords([g.runner().short_name(), g.runner().store_name()])
            .icon(IconName::Gamepad2)
            .kind(EntryKind::Game);
        Row {
            game: Some(g),
            detail: Some(detail.into()),
            ..Row::command(entry, target)
        }
    }

    /// The top recently played games as rows.
    fn recent_game_rows(&mut self, cx: &App) -> Vec<Row> {
        let recent = crate::sidebar::recent_games(cx);
        let viewer_mode = irori_ui::models::viewer_mode(cx);
        self.revision = models(cx).library.read(cx).snapshot.revision;
        let statuses = models(cx).statuses.read(cx);
        recent
            .into_iter()
            .map(|g| {
                let kind = statuses.kind(&g.id());
                self.make_game_row(g, kind, viewer_mode)
            })
            .collect()
    }

    fn show_flat(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let groups = if rows.is_empty() {
            Vec::new()
        } else {
            vec![ShownGroup {
                #[cfg(test)]
                kind: GroupKind::Commands,
                heading: SharedString::default(),
                rows,
            }]
        };
        self.show_groups(groups, cx);
    }

    fn show_groups(&mut self, groups: Vec<ShownGroup>, cx: &mut Context<Self>) {
        let first = groups.first().and_then(|g| g.rows.first()).cloned();
        self.shown = Rc::new(groups);
        self.preview.update(cx, |p, cx| p.show(first, cx));
        cx.notify();
    }

    /// All rows currently displayed across every group, flattened in order.
    #[cfg(test)]
    pub(super) fn shown_rows(&self) -> Rc<Vec<Row>> {
        Rc::new(
            self.shown
                .iter()
                .flat_map(|g| g.rows.iter().cloned())
                .collect(),
        )
    }

    /// The groups currently displayed, in order.
    #[cfg(test)]
    pub(super) fn shown_groups(&self) -> Rc<Vec<ShownGroup>> {
        self.shown.clone()
    }

    /// The level the palette lists.
    #[cfg(test)]
    pub(super) fn level(&self) -> &Level {
        &self.level
    }

    /// Run the confirmed row; the palette's own rows change its level.
    pub(super) fn confirm(
        view: &Entity<Self>,
        host: Host,
        row: Row,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::confirm_target(view, host, row.target, window, cx);
    }

    /// Execute `target` directly (used by both list confirmation and preview buttons).
    pub(super) fn confirm_target(
        view: &Entity<Self>,
        host: Host,
        target: PaletteTarget,
        window: &mut Window,
        cx: &mut App,
    ) {
        match target {
            PaletteTarget::GameActions(id) => {
                return view.update(cx, |v, cx| v.set_level(Level::Game(id), window, cx));
            }
            PaletteTarget::Back => {
                return view.update(cx, |v, cx| v.set_level(Level::Root, window, cx));
            }
            PaletteTarget::Random => {
                return view.update(cx, |v, cx| v.set_level(Level::Random, window, cx));
            }
            PaletteTarget::OpenThemeAndPacks => {
                return view.update(cx, |v, cx| v.set_level(Level::ThemeAndPacks, window, cx));
            }
            #[cfg(feature = "feature-extensions")]
            PaletteTarget::OpenPlugins => {
                return view.update(cx, |v, cx| v.set_level(Level::Plugins, window, cx));
            }
            PaletteTarget::SetThemeMode(mode)
                if host == Host::Dialog && view.read(cx).level == Level::ThemeAndPacks =>
            {
                super::quick_toggle::apply_theme_mode(mode, window, cx);
                view.update(cx, |v, cx| v.rebuild(cx));
                return;
            }
            PaletteTarget::SetBundledTheme(name) if host == Host::Dialog => {
                #[cfg(feature = "feature-extensions")]
                let packs = view
                    .read(cx)
                    .addons_snapshot
                    .as_ref()
                    .map(|s| s.packs.clone())
                    .unwrap_or_default();
                super::quick_toggle::apply_bundled_theme(
                    name,
                    #[cfg(feature = "feature-extensions")]
                    packs,
                    window,
                    cx,
                );
                view.update(cx, |v, cx| v.rebuild(cx));
                return;
            }
            #[cfg(feature = "feature-extensions")]
            PaletteTarget::TogglePack(pack_id) if host == Host::Dialog => {
                let packs = view
                    .read(cx)
                    .addons_snapshot
                    .as_ref()
                    .map(|s| s.packs.clone())
                    .unwrap_or_default();
                super::quick_toggle::apply_pack_toggle(Some(pack_id), packs, window, cx);
                view.update(cx, |v, cx| v.rebuild(cx));
                return;
            }
            #[cfg(feature = "feature-extensions")]
            PaletteTarget::ResetPacks if host == Host::Dialog => {
                let packs = view
                    .read(cx)
                    .addons_snapshot
                    .as_ref()
                    .map(|s| s.packs.clone())
                    .unwrap_or_default();
                super::quick_toggle::apply_pack_toggle(None, packs, window, cx);
                view.update(cx, |v, cx| v.rebuild(cx));
                return;
            }
            #[cfg(feature = "feature-extensions")]
            PaletteTarget::TogglePlugin {
                ext_id,
                name,
                enable,
                is_store_adapter,
            } if host == Host::Dialog => {
                view.update(cx, |v, cx| {
                    v.toggle_plugin(ext_id, name, enable, is_store_adapter, window, cx);
                });
                return;
            }
            #[cfg(feature = "feature-extensions")]
            PaletteTarget::PluginBlocked(guard) if host == Host::Dialog => {
                super::quick_toggle::notify_plugin_blocked(guard, window, cx);
                return;
            }
            PaletteTarget::RandomFrom(pool) => {
                match irori_library::pick_random_from(&pool, cx) {
                    Some(id) => {
                        view.update(cx, |v, cx| v.set_level(Level::Picked(pool, id), window, cx))
                    }
                    None => irori_ui::toast::Toast::info(t("shell.palette.random_empty"))
                        .push(window, cx),
                }
                return;
            }
            _ => {}
        }
        match host {
            Host::Dialog => {
                window.close_dialog(cx);
                run_target(target, window, cx);
            }
            Host::Window => crate::quick_launch::run(target, cx),
        }
    }
}

mod groups;
mod query;
mod render;
pub(super) mod rows;
