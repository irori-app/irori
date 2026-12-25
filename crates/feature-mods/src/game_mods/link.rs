//! Mod manager links from a mod site: Nexus Mods' `nxm://` ("Mod manager
//! download") and Thunderstore's `ror2mm://` ("Install with Mod Manager").
//! Neither says which installed game the mod is for, so a dialog asks, with
//! the likely game picked, and installs the mod there.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable as _, WindowExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, rems,
};
use irori_core::{GameId, GameInfo};
use irori_mods::nexus::NxmLink;
use irori_mods::thunderstore::ModManagerLink;
use irori_services_mods::{ModProgress, ModsServiceExt as _, NxmCollectionLink};
use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, ModalShellSpec, open_modal_shell};
use irori_ui::i18n::{t, t_args};

use crate::collection_modal::{CollectionModalStart, open_collection_modal};

use super::{
    handle_install_outcome, muted_sm, muted_xs, spawn_progress_ticker, spawn_update, vlist_sizes,
};

/// A link whose mod is waiting for a game.
#[derive(Debug, Clone)]
enum ModLink {
    Nexus(NxmLink),
    NexusCollection(NxmCollectionLink),
    Thunderstore(ModManagerLink),
}

/// An `nxm://` link arrived (the site's "Mod manager download" or a collection
/// link): deliver to a waiting collection run first, open collection preview
/// for collection links, or ask which game a single mod is for.
pub fn open_nxm_dialog(raw: &str, window: &mut Window, cx: &mut App) {
    if let Some(col) = NxmCollectionLink::parse(raw) {
        let col_ref = col.clone().into_ref();
        if let Some(open_col) = irori_ui::hooks::mod_hooks(cx).open_collection {
            open_col((col_ref.domain, col_ref.slug, col_ref.revision), window, cx);
        } else {
            open(ModLink::NexusCollection(col), window, cx);
        }
        return;
    }
    match NxmLink::parse(raw) {
        Some(link) => {
            if irori_ui::backend(cx).deliver_collection_link(&link) {
                return;
            }
            open(ModLink::Nexus(link), window, cx);
        }
        None => window.push_notification(Notification::error(t("game.mods.nexus_bad_link")), cx),
    }
}

/// A `ror2mm://` link arrived (Thunderstore's "Install with Mod Manager"):
/// ask which game it is for and install the package and what it needs.
pub fn open_thunderstore_link_dialog(raw: &str, window: &mut Window, cx: &mut App) {
    match ModManagerLink::parse(raw) {
        Some(link) => open(ModLink::Thunderstore(link), window, cx),
        None => window.push_notification(Notification::error(t("game.mods.ts_bad_link")), cx),
    }
}

fn open(link: ModLink, window: &mut Window, cx: &mut App) {
    let title = match &link {
        ModLink::Nexus(_) => t("game.mods.nxm_title"),
        ModLink::NexusCollection(_) => t("game.mods.nxm_collection_title"),
        ModLink::Thunderstore(_) => t("game.mods.ts_link_title"),
    };
    let picker = cx.new(|cx| LinkPicker::new(link, window, cx));
    open_modal_shell(
        ModalShellSpec::new(title, 30.0),
        Rc::new(move |_, _| picker.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

struct LinkPicker {
    link: ModLink,
    games: Vec<Arc<GameInfo>>,
    chosen: Option<GameId>,
    /// Asking Thunderstore which game the package is for.
    finding: bool,
    progress: Option<ModProgress>,
}

/// Letters and digits only, lower case: `Stardew Valley` and
/// `stardewvalley` match.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl LinkPicker {
    fn new(link: ModLink, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = irori_ui::models(cx).library.read(cx).snapshot.clone();
        // Every copy: the one the mod is for may not be its entry's default.
        let mut games: Vec<Arc<GameInfo>> = library
            .all_games()
            .filter(|g| irori_services_mods::supports_mods(g))
            .cloned()
            .collect();
        let mut chosen = None;
        let mut finding = false;
        match &link {
            ModLink::Nexus(nxm) => {
                let domain = squash(&nxm.domain);
                irori_core::util::sort_by_key(&mut games, |g| {
                    (squash(&g.title) != domain, g.sort_title.clone())
                });
                chosen = games
                    .first()
                    .filter(|g| squash(&g.title) == domain)
                    .map(|g| g.id());
            }
            ModLink::NexusCollection(col) => {
                let domain = squash(&col.domain);
                irori_core::util::sort_by_key(&mut games, |g| {
                    (squash(&g.title) != domain, g.sort_title.clone())
                });
                chosen = games
                    .first()
                    .filter(|g| squash(&g.title) == domain)
                    .map(|g| g.id());
            }
            ModLink::Thunderstore(ts) => {
                irori_core::util::sort_by_key(&mut games, |g| g.sort_title.clone());
                finding = !games.is_empty();
                let (b, ts, ids) = (
                    backend(cx),
                    ts.clone(),
                    games.iter().map(|g| g.id()).collect(),
                );
                let task =
                    irori_ui::run(cx, async move { b.thunderstore_link_game(&ts, ids).await });
                spawn_update(task, window, cx, |this, found, _| {
                    this.finding = false;
                    if let Ok(Some(id)) = found {
                        this.pick_first(id);
                    }
                });
            }
        }
        Self {
            link,
            games,
            chosen,
            finding,
            progress: None,
        }
    }

    /// Choose `id` (unless the user already chose) and list it first.
    fn pick_first(&mut self, id: GameId) {
        if self.chosen.is_none() {
            self.chosen = Some(id.clone());
        }
        if let Some(ix) = self.games.iter().position(|g| g.id() == id) {
            let game = self.games.remove(ix);
            self.games.insert(0, game);
        }
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.chosen.clone() else {
            return;
        };
        if let ModLink::NexusCollection(col) = &self.link {
            let slug = col.slug.clone();
            let revision = col.revision;
            window.close_dialog(cx);
            open_collection_modal(
                id,
                CollectionModalStart::Preview { slug, revision },
                false,
                window,
                cx,
            );
            return;
        }
        let progress = ModProgress::default();
        self.progress = Some(progress.clone());
        cx.notify();
        let (b, link) = (backend(cx), self.link.clone());
        let task = irori_ui::run(cx, async move {
            match link {
                ModLink::Nexus(link) => b.install_nexus(&id, link, progress).await,
                ModLink::Thunderstore(link) => {
                    b.install_thunderstore_link(&id, &link, progress).await
                }
                ModLink::NexusCollection(_) => unreachable!(),
            }
        });
        let ticker = spawn_progress_ticker(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(ticker);
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.progress = None;
                handle_install_outcome(result, true, window, cx);
                cx.notify();
            }) {
                tracing::debug!(?err, "link dialog closed before install completed");
            }
        })
        .detach();
    }

    fn body(&self) -> SharedString {
        match &self.link {
            ModLink::Nexus(link) => t_args("game.mods.nxm_body", &[("game", &link.domain)]),
            ModLink::NexusCollection(link) => {
                t_args("game.mods.nxm_collection_body", &[("game", &link.domain)])
            }
            ModLink::Thunderstore(link) => t_args(
                "game.mods.ts_link_body",
                &[("name", &link.name.replace('_', " "))],
            ),
        }
    }
}

/// Height of one game in the picker, in rems.
const GAME_ROW_REMS: f32 = 2.;

impl Render for LinkPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let installing = self.progress.is_some();
        let fraction = self.progress.as_ref().and_then(|p| p.fraction());
        let count = self.games.len();
        let list = v_virtual_list(
            cx.entity(),
            "link-games",
            vlist_sizes(count, GAME_ROW_REMS, window),
            move |this: &mut Self, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| {
                        let g = this.games.get(ix)?;
                        let id = g.id();
                        let checked = this.chosen.as_ref() == Some(&id);
                        Some(
                            div()
                                .h(rems(GAME_ROW_REMS))
                                .flex()
                                .items_center()
                                .child(
                                    Radio::new(("link-game", ix))
                                        .label(SharedString::from(g.title.clone()))
                                        .checked(checked)
                                        .disabled(installing)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.chosen = Some(id.clone());
                                            cx.notify();
                                        })),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            },
        )
        .w_full()
        .h(rems(GAME_ROW_REMS * count.min(8) as f32));
        v_flex()
            .gap_3()
            .child(muted_sm(self.body(), cx))
            .when(self.finding, |col| {
                col.child(muted_xs(t("game.mods.ts_link_finding"), cx))
            })
            .child(if self.games.is_empty() {
                div()
                    .text_sm()
                    .child(t("game.mods.nxm_no_games"))
                    .into_any_element()
            } else {
                list.into_any_element()
            })
            .when_some(fraction, |col, f| {
                col.child(Progress::new("link-progress").value(f * 100.))
            })
            .child(
                h_flex().justify_end().child(
                    Button::new("link-install")
                        .primary()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Download)
                        .label(t("game.mods.install"))
                        .loading(installing)
                        .disabled(installing || self.chosen.is_none())
                        .on_click(cx.listener(|this, _, w, cx| this.install(w, cx))),
                ),
            )
    }
}
