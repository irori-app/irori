//! The game page's Mods tab: the game's mods in load order, where they come
//! from, which files they fight over, and installing more from a file,
//! Thunderstore or Nexus Mods. The work happens in `irori_services_mods::mods`.

mod batch;
mod bulk_actions;
mod details;
mod fomod;
pub(crate) mod helpers;
pub(crate) mod installed_collections;
mod link;
mod list;
mod loot;
mod modlists;
mod nexus;
mod render;
#[cfg(test)]
mod tests;
mod thunderstore;
mod workshop;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use futures::future::BoxFuture;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, Render, SharedString, Size, Styled, Subscription, Task,
    Window, div, px, size,
};
use irori_core::{Event, GameId, GameInfo};
use irori_mods::DeployMethod;
use irori_mods::thunderstore::Community;
use irori_services::Backend;
use irori_services_mods::mod_batch::{ArchiveBatch, InstalledSelection};
use irori_services_mods::wabbajack::InstalledList;
use irori_services_mods::{
    InstallOutcome, InstalledCollectionSummary, ModProgress, ModsServiceExt as _, ModsView,
    RecompModHint,
};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use helpers::Load;
use helpers::{notify_error, notify_success};

pub use link::{open_nxm_dialog, open_thunderstore_link_dialog};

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
    bulk_selection: InstalledSelection,
    tool_output: Option<(String, usize)>,
    /// Wabbajack modlists installed for this game.
    modlists: Vec<InstalledList>,
    /// Those with a newer version in the gallery.
    modlist_updates: Vec<(InstalledList, irori_mods::wabbajack::Modlist)>,
    /// Nexus Mods collections installed into this game.
    collections: Vec<InstalledCollectionSummary>,
    busy: Option<Busy>,
    archive_batch: Option<ArchiveBatch>,
    /// LOOT is sorting the plugins.
    sorting: bool,
    community: Load<Option<Community>>,
    recomp_hint: Option<RecompModHint>,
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
        crate::i18n::register();
        let id = game.id();
        let mut rx = backend(cx).subscribe();
        let watched = id.clone();
        let events = cx.spawn_in(window, async move |this, cx| {
            loop {
                match rx.recv().await {
                    Ok(Event::ModsChanged(c)) if c == watched => {}
                    Ok(Event::GameExited { id, .. }) if id == watched => {}
                    Ok(Event::ModToolFinished {
                        id,
                        tool_name,
                        written_delta,
                    }) if id == watched => {
                        if this
                            .update_in(cx, |this, w, cx| {
                                if written_delta > 0 {
                                    this.tool_output = Some((tool_name, written_delta));
                                }
                                this.reload(w, cx);
                            })
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
                if this
                    .update_in(cx, |this, w, cx| this.reload(w, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let store = art_store(cx);
        let mut this = Self {
            id,
            view: Load::Idle,
            selected: None,
            bulk_selection: InstalledSelection::default(),
            tool_output: None,
            collections: Vec::new(),
            modlists: Vec::new(),
            modlist_updates: Vec::new(),
            busy: None,
            archive_batch: None,
            sorting: false,
            community: Load::Idle,
            recomp_hint: None,
            tab: workshop::ModsTab::Installed,
            workshop: None,
            sizes: Rc::new(Vec::new()),
            sized_for: (usize::MAX, px(0.)),
            images: LruImageCache::new(32, cx),
            _art: cx.observe(&store, |_, _, cx| cx.notify()),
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
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.mods(&id).await });
        spawn_update(task, window, cx, |this, result, _| match result {
            Ok(view) => {
                if this
                    .selected
                    .as_ref()
                    .is_some_and(|s| view.list.get(s).is_none())
                {
                    this.selected = None;
                }
                this.view = Load::Ready(Arc::new(view));
                this.prune_bulk_selection();
            }
            Err(e) => this.view = Load::Failed(format!("{e:#}").into()),
        });
        self.load_collections(window, cx);
        self.load_recomp_hint(window, cx);
        self.load_modlists(window, cx);
    }

    fn load_recomp_hint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.runner != irori_core::Runner::Recomp {
            return;
        }
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::state::run_infallible(cx, async move { b.recomp_mod_hint(&id).await });
        spawn_update(task, window, cx, |this, hint, _| {
            this.recomp_hint = hint.flatten();
        });
    }

    fn load_community(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community = Load::Loading;
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move { b.mod_community(&id).await });
        spawn_update(task, window, cx, |this, res, _| {
            this.community = Load::from_result(res);
        });
    }

    pub(super) fn running(&self, cx: &App) -> bool {
        backend(cx).is_running(&self.id)
    }

    pub(super) fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        failed: SharedString,
        f: impl FnOnce(Backend, GameId) -> BoxFuture<'static, anyhow::Result<()>>,
    ) {
        let task = irori_ui::run(cx, f(backend(cx), self.id.clone()));
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = task.await
                && let Err(err) = this.update_in(cx, |this, w, cx| {
                    notify_error(failed, &e, w, cx);
                    this.reload(w, cx);
                })
            {
                tracing::debug!(?err, "mods panel dropped before error update");
            }
        })
        .detach();
    }

    pub(super) fn set_enabled(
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

    pub(super) fn move_mod(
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

    fn edit_local(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ModsView)) {
        if let Load::Ready(view) = &mut self.view {
            f(Arc::make_mut(view));
            cx.notify();
        }
    }

    fn confirm_action(
        id_prefix: &'static str,
        title: SharedString,
        desc: SharedString,
        confirm: SharedString,
        on_ok: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, on_ok) = (cx.entity(), Rc::new(on_ok));
        let spec = ConfirmModalSpec::new(
            id_prefix,
            IconName::Trash,
            title,
            desc,
            t("game.common.cancel"),
            confirm,
        )
        .danger(true);
        open_confirm_modal(
            spec,
            Rc::new(move |w, cx| {
                let on_ok = Rc::clone(&on_ok);
                this.update(cx, |p, cx| on_ok(p, w, cx));
            }),
            window,
            cx,
        );
    }

    pub(super) fn confirm_remove(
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
        Self::confirm_action(
            "mod-remove",
            t_args("game.mods.remove_title", &[("name", &name)]),
            t("game.mods.remove_description"),
            t("game.mods.remove"),
            move |p, w, cx| {
                let mod_id = mod_id.clone();
                p.change(w, cx, t("game.mods.remove_failed"), move |b, id| {
                    Box::pin(async move { b.remove_mod(&id, &mod_id).await })
                });
            },
            window,
            cx,
        );
    }

    fn confirm_clear_written(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::confirm_action(
            "mod-clear-written",
            t("game.mods.clear_written_title"),
            t("game.mods.clear_written_description"),
            t("game.mods.clear_written"),
            |p, w, cx| {
                p.change(w, cx, t("game.mods.change_failed"), |b, id| {
                    Box::pin(async move { b.clear_written_mod_files(&id).await })
                });
            },
            window,
            cx,
        );
    }

    fn set_method(&mut self, method: DeployMethod, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_local(cx, |v| v.list.method = method);
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_mod_method(&id, method).await })
        });
    }

    fn set_case_aliases(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_local(cx, |v| v.list.case_alias_symlinks = on);
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move { b.set_mod_case_alias_symlinks(&id, on).await })
        });
    }

    pub(super) fn set_deploy_to_root(
        &mut self,
        mod_id: String,
        to_root: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_local(cx, |v| {
            if let Some(m) = v.list.get_mut(&mod_id) {
                m.deploy_to_root = to_root;
            }
        });
        self.change(window, cx, t("game.mods.change_failed"), move |b, id| {
            Box::pin(async move {
                b.set_mod_deploy_to_root(&id, &mod_id, to_root).await?;
                Ok(())
            })
        });
    }

    pub(super) fn open_mod_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_default();
        crate::mod_tools_modal::open_mod_tools_modal(self.id.clone(), title, window, cx);
    }

    /// Start a tracked mod download/install and report how it went.
    pub(super) fn start_download(
        &mut self,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(
            Backend,
            GameId,
            ModProgress,
        ) -> BoxFuture<'static, anyhow::Result<InstallOutcome>>,
    ) {
        let progress = ModProgress::default();
        let task = irori_ui::run(cx, f(backend(cx), self.id.clone(), progress.clone()));
        self.run_install(
            Busy {
                label,
                progress: Some(progress),
            },
            task,
            window,
            cx,
        );
    }

    /// Show `busy` until `task` ends, then report how it went.
    pub(super) fn run_install(
        &mut self,
        busy: Busy,
        task: irori_ui::BackendTask<anyhow::Result<InstallOutcome>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ticks = busy.progress.is_some();
        self.busy = Some(busy);
        if ticks {
            self._ticker = Some(spawn_progress_ticker(window, cx));
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                this.busy = None;
                this._ticker = None;
                cx.notify();
                handle_install_outcome(result, false, w, cx);
            }) {
                tracing::debug!(?err, "mods panel dropped before install completed");
            }
        })
        .detach();
    }

    pub(super) fn is_busy(&self) -> bool {
        self.busy.is_some() || self.archive_batch.is_some()
    }

    fn add_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() || self.running(cx) {
            return;
        }
        let formats = crate::recomp::supported_extensions_display();
        let prompt = t_args("game.mods.pick_archive", &[("formats", formats.as_str())]);
        let pick = cx.prompt_for_paths(crate::recomp::mod_file_prompt_options(prompt));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = pick.await
                && !paths.is_empty()
                && let Err(err) =
                    this.update_in(cx, |this, w, cx| this.install_archives(paths, w, cx))
            {
                tracing::debug!(?err, "mods panel dropped before file picker completed");
            }
        })
        .detach();
    }

    fn install_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.id.clone());
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let task = irori_ui::run(cx, async move { b.install_mod_archive(&id, path).await });
        self.run_install(
            Busy {
                label: t_args("game.mods.installing", &[("name", &name)]),
                progress: None,
            },
            task,
            window,
            cx,
        );
    }

    fn open_thunderstore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        thunderstore::open_browser(
            cx.entity(),
            self.community.ready().cloned().flatten(),
            window,
            cx,
        );
    }

    fn open_nexus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        nexus::open_nexus_dialog(cx.entity(), self.id.clone(), window, cx);
    }

    fn open_collections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::collection_modal::open_collection_modal(
            self.id.clone(),
            crate::collection_modal::CollectionModalStart::Browse,
            false,
            window,
            cx,
        );
    }

    fn open_modlists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::wabbajack::open_wabbajack_dialog(self.id.clone(), window, cx);
    }

    fn workshop_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<workshop::WorkshopPanel> {
        self.workshop
            .get_or_insert_with(|| {
                let id = self.id.clone();
                cx.new(|cx| workshop::WorkshopPanel::new(id, window, cx))
            })
            .clone()
    }

    pub(super) fn ensure_workshop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workshop_panel(window, cx)
            .update(cx, |ws, cx| ws.ensure_loaded(window, cx));
    }

    pub(super) fn view(&self) -> Option<&Arc<ModsView>> {
        self.view.ready()
    }

    #[cfg(test)]
    pub(super) fn recomp_hint_for_test(&self) -> Option<&RecompModHint> {
        self.recomp_hint.as_ref()
    }

    pub(super) fn community(&self) -> Option<&Community> {
        self.community.ready().and_then(Option::as_ref)
    }

    pub(super) fn set_community(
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
        let (header, status) = (self.render_header(cx), self.render_status(cx));
        let show_workshop = self.id.runner == irori_core::Runner::Steam;
        let tab_bar = show_workshop.then(|| workshop::render_mods_tab_bar(self.tab, cx));
        let body: AnyElement = if show_workshop && self.tab == workshop::ModsTab::Workshop {
            self.workshop_panel(window, cx).into_any_element()
        } else {
            match self.view.clone() {
                Load::Idle | Load::Loading => {
                    muted_sm(t("game.mods.loading"), cx).into_any_element()
                }
                Load::Failed(e) => load_error_retry(
                    "mods-retry",
                    t_args("game.mods.load_failed", &[("error", e.as_ref())]),
                    cx.listener(|this, _, w, cx| this.reload(w, cx)),
                    cx,
                ),
                Load::Ready(view) if view.list.mods.is_empty() => v_flex()
                    .gap_4()
                    .children(self.render_modlists(cx))
                    .child(self.render_empty(cx))
                    .child(self.render_options(&view, cx))
                    .into_any_element(),
                Load::Ready(view) => {
                    let list = self.render_list(&view, window, cx);
                    let details = self.render_details(&view, window, cx);
                    v_flex()
                        .gap_4()
                        .children(self.render_loot(&view, cx))
                        .children(self.render_modlists(cx))
                        .children(self.render_installed_collections(cx))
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

fn cap_btn(id: impl Into<ElementId>, label: SharedString) -> Button {
    Button::new(id).small().rounded(CAPSULE_RADIUS).label(label)
}

pub(crate) fn btn_primary(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).primary()
}

pub(crate) fn btn_outline(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).outline()
}

pub(crate) fn btn_ghost(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).ghost()
}

pub(crate) fn muted_sm(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(crate) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(super) fn icon_note(icon: IconName, text: SharedString, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .items_start()
        .child(Icon::new(icon).small().text_color(UiColors::of(cx).muted))
        .child(muted_xs(text, cx).flex_1().min_w_0())
}

pub(super) fn load_error_retry(
    id: &'static str,
    message: SharedString,
    on_retry: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let btn = btn_outline(id, t("game.common.retry"))
        .icon(IconName::RefreshCw)
        .on_click(on_retry);
    v_flex()
        .gap_2()
        .items_start()
        .child(muted_sm(message, cx))
        .child(btn)
        .into_any_element()
}

pub(crate) fn spawn_update<V: 'static, T: 'static>(
    task: irori_ui::BackendTask<T>,
    window: &mut Window,
    cx: &mut Context<V>,
    apply: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    cx.spawn_in(window, async move |this, cx| {
        let result = task.await;
        if let Err(err) = this.update(cx, |this, cx| {
            apply(this, result, cx);
            cx.notify();
        }) {
            tracing::debug!(?err, "view dropped before async update completed");
        }
    })
    .detach();
}

pub(crate) fn spawn_progress_ticker<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }
    })
}

pub(super) fn vlist_sizes(count: usize, row_rems: f32, window: &Window) -> Rc<Vec<Size<Pixels>>> {
    Rc::new(vec![size(px(0.), window.rem_size() * row_rems); count])
}

pub(super) fn handle_install_outcome(
    result: anyhow::Result<InstallOutcome>,
    close_dialog: bool,
    window: &mut Window,
    cx: &mut App,
) {
    match result {
        Ok(InstallOutcome::Installed { name }) => {
            if close_dialog {
                window.close_dialog(cx);
            }
            notify_success(
                t_args("game.mods.installed", &[("name", &name)]),
                window,
                cx,
            );
        }
        Ok(InstallOutcome::Choose(prompt)) => {
            if close_dialog {
                window.close_dialog(cx);
                window.defer(cx, move |w, cx| fomod::open_fomod_dialog(prompt, w, cx));
            } else {
                fomod::open_fomod_dialog(prompt, window, cx);
            }
        }
        Err(e) => notify_error(t("game.mods.install_failed"), &e, window, cx),
    }
}

/// `one` or `other` for `count`, with `{count}` and `args` filled in.
pub(crate) fn counted(one: &str, other: &str, count: usize, args: &[(&str, &str)]) -> SharedString {
    let count_text = count.to_string();
    let mut all = vec![("count", count_text.as_str())];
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
        irori_mods::ModSource::ToolOutput { .. } => t("game.mods.source_tool_output"),
    }
}

/// Open the Mods tab's panel for `game` in a sheet (from the game menu).
pub fn open_mods_sheet(game: Arc<GameInfo>, window: &mut Window, cx: &mut App) {
    let title = t_args("game.mods.sheet_title", &[("title", &game.title)]);
    let panel = cx.new(|cx| ModsPanel::new(game, window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(gpui_kit::rems(40.))
            .child(div().p_1().child(panel.clone()))
    });
}
