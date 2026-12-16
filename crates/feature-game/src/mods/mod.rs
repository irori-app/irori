//! The game page's Mods tab: the game's mods in load order, where they come
//! from, which files they fight over, and installing more from a file,
//! Thunderstore or Nexus Mods. The work happens in `irori_services::mods`.

mod details;
mod fomod;
mod link;
mod list;
mod nexus;
mod render;
mod thunderstore;
mod workshop;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, Render, SharedString, Size, Styled, Subscription, Task, Window, div, px,
};
use irori_core::{Event, GameId, GameInfo};
use irori_mods::DeployMethod;
use irori_mods::thunderstore::Community;
use irori_services::{InstallOutcome, ModProgress, ModsView};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::load::Load;
use crate::ops::{notify_error, notify_success, pick_path};

pub use link::{open_nxm_dialog, open_thunderstore_link_dialog};

/// Whether the game gets a Mods tab.
pub(crate) fn applies(game: &GameInfo) -> bool {
    irori_services::supports_mods(game)
}

/// An install in progress, shown above the list.
#[derive(Clone)]
pub(crate) struct Busy {
    label: SharedString,
    progress: Option<ModProgress>,
}

/// The Mods tab of one game.
pub struct ModsPanel {
    id: GameId,
    view: Load<Arc<ModsView>>,
    /// The mod whose details show under the list.
    selected: Option<String>,
    busy: Option<Busy>,
    community: Load<Option<Community>>,
    tab: workshop::ModsTab,
    workshop: Option<Entity<workshop::WorkshopPanel>>,
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: (usize, Pixels),
    images: Entity<LruImageCache>,
    _art: Subscription,
    _events: Task<()>,
    /// Redraws while a download runs, so its bar moves.
    _ticker: Option<Task<()>>,
}

impl ModsPanel {
    pub fn new(game: Arc<GameInfo>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = game.id();
        let mut rx = backend(cx).subscribe();
        let watched = id.clone();
        let events = cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(Event::ModsChanged(changed)) if changed == watched => {}
                    Ok(Event::GameExited { id, .. }) if id == watched => {}
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
                if this
                    .update_in(cx, |this, window, cx| this.reload(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let store = art_store(cx);
        let _art = cx.observe(&store, |_, _, cx| cx.notify());
        let mut this = Self {
            id,
            view: Load::Idle,
            selected: None,
            busy: None,
            community: Load::Idle,
            tab: workshop::ModsTab::Installed,
            workshop: None,
            sizes: Rc::new(Vec::new()),
            sized_for: (usize::MAX, px(0.)),
            images: LruImageCache::new(32, cx),
            _art,
            _events: events,
            _ticker: None,
        };
        this.reload(window, cx);
        this.load_community(window, cx);
        this
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.ready().is_none() {
            self.view = Load::Loading;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.mods(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(view) => {
                        if this
                            .selected
                            .as_ref()
                            .is_some_and(|s| view.list.get(s).is_none())
                        {
                            this.selected = None;
                        }
                        this.view = Load::Ready(Arc::new(view));
                    }
                    Err(e) => this.view = Load::Failed(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_community(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community = Load::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.mod_community(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.community = Load::from_result(result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn running(&self, cx: &App) -> bool {
        backend(cx).is_running(&self.id)
    }

    /// Run a change to the mods and report failure; the bus reloads.
    pub(crate) fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        failed: SharedString,
        f: impl FnOnce(
            irori_services::Backend,
            GameId,
        ) -> futures::future::BoxFuture<'static, anyhow::Result<()>>,
    ) {
        let fut = f(backend(cx), self.id.clone());
        let task = irori_ui::run(cx, fut);
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    notify_error(window, cx, failed, &e);
                    this.reload(window, cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn set_enabled(
        &mut self,
        mod_id: String,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_local(cx, |v| {
            if let Some(m) = v.list.get_mut(&mod_id) {
                m.enabled = on;
            }
        });
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_mod_enabled(&id, &mod_id, on).await })
        });
    }

    /// Move `mod_id` to position `to` in the load order.
    pub(crate) fn move_mod(
        &mut self,
        mod_id: &str,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut moved = false;
        self.edit_local(cx, |v| moved = v.list.move_to(mod_id, to));
        if !moved {
            return;
        }
        let Some(order) = self
            .view
            .ready()
            .map(|v| v.list.mods.iter().map(|m| m.id.clone()).collect::<Vec<_>>())
        else {
            return;
        };
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.reorder_mods(&id, order).await })
        });
    }

    /// Apply a change to the shown list right away; the backend's answer
    /// replaces it.
    fn edit_local(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ModsView)) {
        if let Load::Ready(view) = &mut self.view {
            f(Arc::make_mut(view));
            cx.notify();
        }
    }

    pub(crate) fn confirm_remove(
        &mut self,
        mod_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .view
            .ready()
            .and_then(|v| v.list.get(&mod_id))
            .map(|m| m.name.clone())
        else {
            return;
        };
        let this = cx.entity();
        let title = t_args("game.mods.remove_title", &[("name", &name)]);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, mod_id) = (this.clone(), mod_id.clone());
            alert
                .title(title.clone())
                .description(t("game.mods.remove_description"))
                .confirm()
                .ok_text(t("game.mods.remove"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let mod_id = mod_id.clone();
                    this.update(cx, |p, cx| {
                        p.change(window, cx, t("game.mods.remove_failed"), move |b, id| {
                            Box::pin(async move { b.remove_mod(&id, &mod_id).await })
                        })
                    });
                    true
                })
        });
    }

    fn confirm_clear_written(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(t("game.mods.clear_written_title"))
                .description(t("game.mods.clear_written_description"))
                .confirm()
                .ok_text(t("game.mods.clear_written"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |p, cx| {
                        p.change(window, cx, t("game.mods.change_failed"), |b, id| {
                            Box::pin(async move { b.clear_written_mod_files(&id).await })
                        })
                    });
                    true
                })
        });
    }

    fn set_method(&mut self, links: bool, window: &mut Window, cx: &mut Context<Self>) {
        let method = if links {
            DeployMethod::Links
        } else {
            DeployMethod::Auto
        };
        self.edit_local(cx, |v| v.list.method = method);
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_mod_method(&id, method).await })
        });
    }

    /// Show `busy` until `task` ends, then report how it went.
    pub(crate) fn run_install(
        &mut self,
        busy: Busy,
        task: irori_ui::BackendTask<anyhow::Result<InstallOutcome>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_busy(busy, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.stop_busy(cx);
                match result {
                    Ok(InstallOutcome::Installed { name }) => notify_success(
                        window,
                        cx,
                        t_args("game.mods.installed", &[("name", &name)]),
                    ),
                    Ok(InstallOutcome::Choose(prompt)) => {
                        fomod::open_fomod_dialog(prompt, window, cx)
                    }
                    Err(e) => notify_error(window, cx, t("game.mods.install_failed"), &e),
                }
            });
        })
        .detach();
    }

    pub(crate) fn start_busy(&mut self, busy: Busy, window: &mut Window, cx: &mut Context<Self>) {
        let ticks = busy.progress.is_some();
        self.busy = Some(busy);
        if ticks {
            self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(250))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    pub(crate) fn stop_busy(&mut self, cx: &mut Context<Self>) {
        self.busy = None;
        self._ticker = None;
        cx.notify();
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    fn add_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = pick_path(window, cx, false, t("game.mods.pick_archive"));
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = pick.await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.install_file(path, window, cx));
        })
        .detach();
    }

    fn install_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let task = irori_ui::run(cx, async move { b.install_mod_archive(&id, path).await });
        let busy = Busy {
            label: t_args("game.mods.installing", &[("name", &name)]),
            progress: None,
        };
        self.run_install(busy, task, window, cx);
    }

    fn open_thunderstore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let community = self.community.ready().cloned().flatten();
        thunderstore::open_browser(cx.entity(), community, window, cx);
    }

    fn open_nexus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        nexus::open_nexus_dialog(cx.entity(), window, cx);
    }

    pub(super) fn ensure_workshop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.workshop.get_or_insert_with(|| {
            let id = self.id.clone();
            cx.new(|cx| workshop::WorkshopPanel::new(id, window, cx))
        });
        panel.update(cx, |ws, cx| ws.ensure_loaded(window, cx));
    }

    pub(crate) fn id(&self) -> &GameId {
        &self.id
    }

    pub(crate) fn view(&self) -> Option<&Arc<ModsView>> {
        self.view.ready()
    }

    pub(crate) fn community(&self) -> Option<&Community> {
        self.community.ready().and_then(Option::as_ref)
    }

    pub(crate) fn set_community(
        &mut self,
        community: Option<Community>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = community.as_ref().map(|c| c.id.clone());
        self.community = Load::Ready(community);
        cx.notify();
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_mod_community(&id, choice).await })
        });
    }

    fn set_extender(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_script_extender(&id, on).await })
        });
    }
}

impl Render for ModsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = self.render_header(cx);
        let status = self.render_status(cx);
        let show_workshop = backend(cx).supports_steam_workshop(&self.id, false);
        let tab_bar = show_workshop.then(|| workshop::render_mods_tab_bar(self.tab, cx));
        let body: AnyElement = if show_workshop && self.tab == workshop::ModsTab::Workshop {
            let ws = self.workshop.get_or_insert_with(|| {
                let id = self.id.clone();
                cx.new(|cx| workshop::WorkshopPanel::new(id, window, cx))
            });
            ws.clone().into_any_element()
        } else {
            match self.view.clone() {
                Load::Idle | Load::Loading => div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("game.mods.loading"))
                    .into_any_element(),
                Load::Failed(e) => v_flex()
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t_args("game.mods.load_failed", &[("error", e.as_ref())])),
                    )
                    .child(
                        Button::new("mods-retry")
                            .small()
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(t("game.common.retry"))
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    )
                    .into_any_element(),
                Load::Ready(view) if view.list.mods.is_empty() => v_flex()
                    .gap_4()
                    .child(self.render_empty(cx))
                    .child(self.render_options(&view, cx))
                    .into_any_element(),
                Load::Ready(view) => {
                    let list = self.render_list(&view, window, cx);
                    let details = self.render_details(&view, window, cx);
                    v_flex()
                        .gap_4()
                        .child(list)
                        .children(details)
                        .child(self.render_options(&view, cx))
                        .into_any_element()
                }
            }
        };
        v_flex()
            .image_cache(self.images.clone())
            .id("mods-panel")
            .w_full()
            .max_w(gpui_kit::rems(52.))
            .gap_4()
            .child(header)
            .children(tab_bar)
            .children(status)
            .child(body)
    }
}

/// `one` or `other` for `count`, with `{count}` and `args` filled in.
pub(crate) fn counted(one: &str, other: &str, count: usize, args: &[(&str, &str)]) -> SharedString {
    let count_text = count.to_string();
    let mut all: Vec<(&str, &str)> = vec![("count", &count_text)];
    all.extend_from_slice(args);
    t_args(if count == 1 { one } else { other }, &all)
}

/// A short text for where a mod came from.
pub(crate) fn source_label(source: &irori_mods::ModSource) -> SharedString {
    match source {
        irori_mods::ModSource::Archive { .. } => t("game.mods.source_file"),
        irori_mods::ModSource::Thunderstore { .. } => "Thunderstore".into(),
        irori_mods::ModSource::Nexus { .. } => "Nexus Mods".into(),
        irori_mods::ModSource::GameBanana { .. } => "GameBanana".into(),
        irori_mods::ModSource::SteamWorkshop { .. } => "Steam Workshop".into(),
    }
}

/// Open the Mods tab's panel for `game` in a sheet (from the game menu).
pub fn open_mods_sheet(game: Arc<GameInfo>, window: &mut Window, cx: &mut App) {
    let title: SharedString = t_args("game.mods.sheet_title", &[("title", &game.title)]);
    let panel: Entity<ModsPanel> = cx.new(|cx| ModsPanel::new(game, window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(gpui_kit::rems(40.))
            .child(div().p_1().child(panel.clone()))
    });
}
