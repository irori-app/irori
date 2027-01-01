//! Wabbajack modlists: pick one of the gallery's lists for the game and
//! follow its installation. A list brings its own Mod Organizer, so its mods
//! do not show up in the game's mod list. The same view fills the mod store's
//! Wabbajack tab and the game page's dialog.

mod card;
mod page;
#[cfg(test)]
mod tests;
pub(crate) mod update;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::oneshot;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, rems, uniform_list,
};
use irori_core::GameId;
use irori_core::util::format_bytes;
use irori_mods::wabbajack::{ListFile, Modlist, engine};
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::wabbajack::{
    InstalledList, WabbajackRun, WabbajackStatus, current_run, dismiss_run,
};
use irori_ui::backend;
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::manage_common::backend_op;
use irori_ui::models;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;
use irori_ui_dialogs::pack_page::{ModRow, body_height, joined, mod_list, mod_row, overview_body};

use self::card::{ListCard, TileArt, list_card};
use self::page::{PackHeader, PackTab, render_header};
use crate::game_mods::helpers::{Load, notify_error, open_path, run_reporting};
use crate::game_mods::{
    btn_ghost, btn_outline, btn_primary, muted_sm, muted_xs, spawn_progress_ticker, spawn_update,
};
use crate::mod_store::ui::grid_cols_for_pane;

const DIALOG_REM: f32 = 52.0;
/// Height of the dialog's grid, in rems.
const GRID_REM: f32 = 30.0;

/// Open the modlists dialog of `game`.
pub(crate) fn open_wabbajack_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| WabbajackView::new(game, false, window, cx));
    show(dialog, window, cx);
}

fn show(dialog: Entity<WabbajackView>, window: &mut Window, cx: &mut App) {
    open_modal_shell(
        ModalShellSpec::new(
            t_args("game.mods.wj_title", &[("engine", engine::LABEL)]),
            DIALOG_REM,
        ),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

pub(crate) struct WabbajackView {
    pub(crate) game: GameId,
    /// Inside the store it fills the pane; in the dialog it has its own size.
    embedded: bool,
    lists: Load<Vec<Modlist>>,
    query: Entity<InputState>,
    /// The running or finished install, shown instead of the lists.
    run: Option<Arc<WabbajackRun>>,
    /// The list whose page is shown, with the files it downloads.
    page: Option<(Modlist, Load<Arc<Vec<ListFile>>>)>,
    tab: PackTab,
    /// The game's installed lists, to mark their tiles.
    installed: Vec<InstalledList>,
    _subscriptions: [Subscription; 3],
    _ticker: Task<()>,
}

impl WabbajackView {
    pub(crate) fn new(
        game: GameId,
        embedded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("game.mods.wj_search")));
        let subscription = cx.subscribe(&query, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        let art = irori_ui::art::art_store(cx);
        let repaint = cx.observe(&art, |_, _, cx| cx.notify());
        let settings = models(cx).settings.clone();
        let filters = cx.observe(&settings, |_, _, cx| cx.notify());
        let b = backend(cx);
        let id = game.clone();
        let task = irori_ui::run(cx, async move { b.wabbajack_lists(&id).await });
        spawn_update(task, window, cx, |this: &mut Self, result, _| {
            this.lists = Load::from_result(result);
        });
        let mut this = Self {
            game,
            embedded,
            installed: Vec::new(),
            lists: Load::Loading,
            query,
            run: current_run(),
            page: None,
            tab: PackTab::default(),
            _subscriptions: [subscription, repaint, filters],
            _ticker: spawn_progress_ticker(window, cx),
        };
        this.load_installed(window, cx);
        this
    }

    fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), self.game.clone());
        let marks = irori_ui::run(cx, async move { b.wabbajack_installed(&id).await });
        spawn_update(
            marks,
            window,
            cx,
            |this: &mut Self, result, _| match result {
                Ok(found) => this.installed = found,
                Err(e) => tracing::warn!("reading the installed modlists: {e:#}"),
            },
        );
    }

    pub(super) fn show_list(&mut self, list: Modlist, window: &mut Window, cx: &mut Context<Self>) {
        let (b, id) = (backend(cx), list.id.clone());
        let task = irori_ui::run(cx, async move { b.wabbajack_contents(&id).await });
        let shown = list.id.clone();
        spawn_update(task, window, cx, move |this: &mut Self, result, _| {
            if let Some((list, contents)) = &mut this.page
                && list.id == shown
            {
                *contents = Load::from_result(result.map(Arc::new));
            }
        });
        self.page = Some((list, Load::Loading));
        // A run stays current in the backend; this window shows the page.
        self.run = None;
        self.tab = PackTab::default();
        cx.notify();
    }

    #[cfg(test)]
    fn failed(&self) -> bool {
        matches!(self.lists, Load::Failed(_))
    }

    #[cfg(test)]
    pub(super) fn shows_run(&self) -> bool {
        self.run.is_some()
    }

    fn render_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((list, contents)) = &self.page else {
            return div().into_any_element();
        };
        let back = btn_ghost("wj-page-back", t("game.mods.wj_back"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.page = None;
                cx.notify();
            }))
            .into_any_element();
        let picked = list.clone();
        let install = match self.outdated_folder(list) {
            Some(folder) => {
                update::button("wj-page-update").on_click(cx.listener(move |this, _, w, cx| {
                    this.confirm_update(picked.clone(), folder.clone(), w, cx);
                }))
            }
            None => btn_primary("wj-page-install", t("game.mods.wj_install")).on_click(
                cx.listener(move |this, _, w, cx| {
                    this.install(picked.clone(), w, cx);
                }),
            ),
        };
        let mut actions = vec![install.into_any_element()];
        let links = [
            (
                "wj-page-readme",
                list.readme.clone(),
                t("game.mods.wj_readme"),
            ),
            (
                "wj-page-website",
                list.website.clone(),
                t("game.mods.wj_website"),
            ),
            ("wj-page-discord", list.discord.clone(), "Discord".into()),
        ];
        for (id, url, label) in links {
            if let Some(url) = url {
                actions.push(
                    btn_ghost(id, label)
                        .on_click(move |_, _, cx| cx.open_url(&url))
                        .into_any_element(),
                );
            }
        }
        let header = PackHeader {
            image: list.image.clone(),
            title: list.title.clone().into(),
            byline: format!("{} · {}", list.author, list.version).into(),
            stats: vec![
                (IconName::Download, format_bytes(list.download_bytes).into()),
                (
                    IconName::HardDrive,
                    format_bytes(list.installed_bytes).into(),
                ),
            ],
            tags: list.tags.clone(),
            actions,
        };
        let count = contents.ready().map(|f| f.len());
        let tabs = self.tab.render_tabs(count, cx, |this: &mut Self, tab, cx| {
            this.tab = tab;
            cx.notify();
        });
        let height = body_height(window);
        let body = match (self.tab, contents) {
            (PackTab::Overview, _) => {
                overview_body(format!("wj-page:{}", list.id), &list.summary, height, cx)
            }
            (PackTab::Mods, Load::Ready(files)) if !files.is_empty() => {
                let files = files.clone();
                let count = files.len();
                mod_list(
                    "wj-page-mods",
                    count,
                    height,
                    cx,
                    move |_, ix, window, cx| {
                        let Some(f) = files.get(ix) else {
                            return div().into_any_element();
                        };
                        let row = ModRow {
                            image: f.image.clone(),
                            name: f.name.clone().into(),
                            detail: joined(&[&f.author, &f.version, &f.summary]),
                            size: f.size_bytes,
                        };
                        mod_row(row, window, cx)
                    },
                )
            }
            (PackTab::Mods, Load::Failed(e)) => muted_sm(e.clone(), cx).into_any_element(),
            (PackTab::Mods, Load::Ready(_)) => {
                muted_sm(t("game.mods.wj_no_contents"), cx).into_any_element()
            }
            (PackTab::Mods, _) => muted_sm(t("game.mods.loading"), cx).into_any_element(),
        };
        v_flex()
            .gap_3()
            .child(h_flex().child(back))
            .child(render_header(header, window, cx))
            .child(tabs)
            .child(body)
            .into_any_element()
    }

    /// Ask where the list goes, then start.
    fn install(&mut self, list: Modlist, window: &mut Window, cx: &mut Context<Self>) {
        let pick = prompt_list_folder(t("game.mods.wj_pick_folder"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = picked(pick.await) else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.start(&list, folder, window, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn start(
        &mut self,
        list: &Modlist,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Called on the UI thread; the backend does the starting.
        let (b, game, list) = (backend(cx), self.game.clone(), list.clone());
        let task = irori_ui::run(
            cx,
            async move { b.start_wabbajack(game, list, folder).await },
        );
        self.follow_start(task, window, cx);
    }

    /// Show the run `task` starts.
    fn follow_start(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<Arc<WabbajackRun>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let started = task.await;
            this.update_in(cx, |this, window, cx| {
                match started {
                    Ok(run) => this.run = Some(run),
                    Err(e) => notify_error(t("game.mods.wj_failed"), &e, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Remember a list that was installed before, here or elsewhere.
    fn add_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = prompt_list_folder(t("game.mods.wj_add_folder"), cx);
        let (b, game) = (backend(cx), self.game.clone());
        let embedded = self.embedded;
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = picked(pick.await) else {
                return;
            };
            cx.update(|window, cx| {
                run_reporting(
                    window,
                    cx,
                    t("game.mods.wj_failed"),
                    async move { b.add_wabbajack_folder(&game, None, folder).await },
                    move |(), window, cx| {
                        if embedded {
                            let reload =
                                this.update(cx, |this, cx| this.load_installed(window, cx));
                            if let Err(e) = reload {
                                tracing::debug!(?e, "modlist view closed");
                            }
                        } else {
                            window.close_dialog(cx);
                        }
                    },
                )
                .detach();
            })
            .ok();
        })
        .detach();
    }

    fn render_lists(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let body = match &self.lists {
            Load::Idle | Load::Loading => muted_sm(t("game.mods.loading"), cx).into_any_element(),
            Load::Failed(e) => div()
                .text_sm()
                .text_color(UiColors::of(cx).danger)
                .child(e.clone())
                .into_any_element(),
            Load::Ready(lists) => {
                let query = self.query.read(cx).value().to_lowercase();
                let app = &models(cx).settings.read(cx).app;
                let (unofficial, nsfw) = (app.wabbajack_unofficial, app.wabbajack_nsfw);
                let matching = lists.iter().filter(|l| {
                    l.title.to_lowercase().contains(&query)
                        || l.author.to_lowercase().contains(&query)
                });
                let (found, hidden): (Vec<_>, Vec<_>) =
                    matching.partition(|l| (unofficial || l.official) && (nsfw || !l.nsfw));
                let found: Vec<Modlist> = found.into_iter().cloned().collect();
                if found.is_empty() {
                    let none = if hidden.is_empty() {
                        "game.mods.wj_none"
                    } else {
                        "game.mods.wj_none_hidden"
                    };
                    muted_sm(t(none), cx).into_any_element()
                } else {
                    self.render_grid(Arc::new(found), window, cx)
                }
            }
        };
        let add = btn_ghost("wj-add-folder", t("game.mods.wj_add_folder"))
            .xsmall()
            .on_click(cx.listener(|this, _, w, cx| this.add_folder(w, cx)));
        let view = v_flex()
            .when(self.embedded, |v| v.size_full().min_h_0())
            .gap_3()
            .child(muted_xs(t("game.mods.wj_note"), cx));
        // A low store pane has its height left to the lists.
        if self.embedded && self.tile_art(window) != TileArt::Full {
            let search = div()
                .flex_1()
                .min_w(rems(12.))
                .child(Input::new(&self.query));
            let bar = h_flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(search)
                .child(render_filters(cx))
                .child(add);
            view.child(bar).child(body)
        } else {
            view.child(Input::new(&self.query))
                .child(render_filters(cx))
                .child(body)
                .child(h_flex().child(add))
        }
        .into_any_element()
    }

    /// The dialog has its own size; in the store the window's height counts.
    fn tile_art(&self, window: &Window) -> TileArt {
        if !self.embedded {
            return TileArt::Full;
        }
        let height = irori_ui::style::visible_size(window).height;
        TileArt::for_height(height / window.rem_size())
    }

    fn render_grid(
        &self,
        lists: Arc<Vec<Modlist>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cols = if self.embedded {
            grid_cols_for_pane(window, 19.0, 4)
        } else {
            2
        };
        let art = self.tile_art(window);
        let list = uniform_list(
            "wj-lists",
            lists.len().div_ceil(cols),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let tiles: Vec<AnyElement> = lists
                            .iter()
                            .enumerate()
                            .skip(row * cols)
                            .take(cols)
                            .map(|(i, l)| this.render_tile(i, l, art, cx))
                            .collect();
                        div()
                            .w_full()
                            .pb_3()
                            .pr_1()
                            .grid()
                            .grid_cols(cols as u16)
                            .gap_3()
                            .children(tiles)
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .size_full();
        let frame = div().w_full().child(list);
        if self.embedded {
            frame.flex_1().min_h_0()
        } else {
            frame.h(rems(GRID_REM))
        }
        .into_any_element()
    }

    fn render_tile(
        &self,
        i: usize,
        list: &Modlist,
        art: TileArt,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut actions = Vec::new();
        if let Some(url) = list.readme.clone() {
            actions.push(
                btn_ghost(("wj-readme", i), t("game.mods.wj_readme"))
                    .xsmall()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.open_url(&url);
                    })
                    .into_any_element(),
            );
        }
        let (picked, shown) = (list.clone(), list.clone());
        let install = match self.outdated_folder(list) {
            Some(folder) => {
                update::button(("wj-update", i)).on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.confirm_update(picked.clone(), folder.clone(), w, cx);
                }))
            }
            None => btn_outline(("wj-install", i), t("game.mods.wj_install")).on_click(
                cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.install(picked.clone(), w, cx);
                }),
            ),
        };
        actions.push(install.xsmall().into_any_element());
        let tile = ListCard {
            id: ("wj-tile", i).into(),
            list,
            installed: self.installed.iter().any(|l| l.is(list)),
            actions,
            art,
        };
        list_card(tile, cx)
            .on_click(cx.listener(move |this, _, w, cx| {
                this.show_list(shown.clone(), w, cx);
            }))
            .into_any_element()
    }

    fn render_run(&self, run: &Arc<WabbajackRun>, cx: &mut Context<Self>) -> AnyElement {
        let status: WabbajackStatus = run.status();
        let secs = status.elapsed.as_secs();
        let time = format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
        let headline = match &status.outcome {
            None => t_args("game.mods.wj_running", &[("name", &run.title)]),
            Some(Ok(())) => t_args("game.mods.wj_done", &[("name", &run.title)]),
            Some(Err(_)) => t("game.mods.wj_failed"),
        };
        let error = status
            .outcome
            .as_ref()
            .and_then(|o| o.clone().err())
            .map(|e| div().text_sm().text_color(UiColors::of(cx).danger).child(e));
        let folder = run.folder.clone();
        let log = run.log.clone();
        let mut buttons = h_flex().gap_2();
        if status.outcome.is_none() {
            let cancel = run.cancel.clone();
            buttons = buttons.child(
                btn_outline("wj-cancel", t("game.mods.wj_cancel"))
                    .on_click(move |_, _, _| cancel.cancel()),
            );
        } else {
            buttons = buttons.child(btn_outline("wj-back", t("game.mods.wj_back")).on_click(
                cx.listener(|this, _, window, cx| {
                    dismiss_run();
                    this.run = None;
                    this.load_installed(window, cx);
                    cx.notify();
                }),
            ));
        }
        buttons = buttons
            .child(
                btn_ghost("wj-folder", t("game.mods.open_folder"))
                    .on_click(move |_, w, cx| open_path(folder.clone(), w, cx)),
            )
            .child(
                btn_ghost("wj-log", t("game.mods.wj_log"))
                    .on_click(move |_, w, cx| open_path(log.clone(), w, cx)),
            );
        v_flex()
            .gap_2()
            .child(div().text_sm().child(headline))
            .child(muted_xs(format!("{} · {time}", status.step), cx))
            .child(surface_inset(cx).p_2().child(
                v_flex().children(status.tail.into_iter().map(|l| muted_xs(l, cx).truncate())),
            ))
            .children(error)
            .child(buttons)
            .child(muted_xs(t("game.mods.wj_background"), cx))
            .into_any_element()
    }
}

impl Render for WabbajackView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (content, list) = match self.run.clone() {
            Some(run) => (self.render_run(&run, cx), false),
            None if self.page.is_some() => (self.render_page(window, cx), false),
            None => (self.render_lists(window, cx), true),
        };
        match (self.embedded, list) {
            (false, _) => content,
            (true, true) => div()
                .size_full()
                .min_h_0()
                .child(content)
                .into_any_element(),
            (true, false) => div()
                .id("wj-embedded")
                .size_full()
                .min_h_0()
                .overflow_y_scroll()
                .child(content)
                .into_any_element(),
        }
    }
}

/// The switches for the lists left out by default, remembered in the settings.
fn render_filters(cx: &App) -> AnyElement {
    let app = &models(cx).settings.read(cx).app;
    h_flex()
        .flex_wrap()
        .gap_4()
        .child(
            Checkbox::new("wj-show-unofficial")
                .label(t("game.mods.wj_show_unofficial"))
                .checked(app.wabbajack_unofficial)
                .on_click(|&on, _, cx| {
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.wabbajack_unofficial = on);
                    });
                }),
        )
        .child(
            Checkbox::new("wj-show-nsfw")
                .label(t("game.mods.wj_show_nsfw"))
                .checked(app.wabbajack_nsfw)
                .on_click(|&on, _, cx| {
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.wabbajack_nsfw = on);
                    });
                }),
        )
        .into_any_element()
}

fn prompt_list_folder(
    prompt: SharedString,
    cx: &mut App,
) -> oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt),
    })
}

fn picked(
    answer: Result<anyhow::Result<Option<Vec<PathBuf>>>, oneshot::Canceled>,
) -> Option<PathBuf> {
    answer.ok()?.ok()??.into_iter().next()
}
