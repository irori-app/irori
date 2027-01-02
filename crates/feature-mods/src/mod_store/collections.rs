//! Nexus Mods Collections browser inside `Stores > Mods`: `Mods` / `Collections`
//! sub-bar under the Nexus filter, tile-art cards grid, link import modal, and
//! deep-link (`nxm://`) handoff to the shared [`crate::collection_modal::open_collection_modal`].

mod import_modal;
pub(crate) use import_modal::open_import_collection_modal;

use crate::collection_manage::{activity_mark, collection_buttons};
use crate::collection_modal::{CollectionModalStart, open_collection_modal};
use crate::collection_tile::collection_tile;
use crate::wabbajack::WabbajackView;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
    div,
};
use irori_core::Event;
use irori_services_mods::{
    COLLECTION_PAGE_SIZE, CollectionPage, CollectionRef, CollectionSort, CollectionSummary,
    InstalledCollectionSummary, ModsServiceExt as _, StoreModProviderKind, StoreModSort,
};
use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, Pill};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use std::collections::HashMap;
use tokio::sync::broadcast::error::RecvError;

use crate::common::{muted_sm, notify_warning, tonal_secondary_btn};

use super::{ModStoreSection, ModStoreSubView, ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum NexusScope {
    #[default]
    Mods,
    Collections,
}

#[derive(Default)]
pub(super) enum CollectionsLoad {
    #[default]
    Idle,
    Loading,
    Ready(CollectionPage),
    Failed(SharedString),
}

#[derive(Default)]
pub(super) struct CollectionsState {
    pub scope: NexusScope,
    pub other_query: String,
    pub previous_filters: Option<(StoreModProviderKind, Option<String>)>,
    undo: Option<(irori_core::GameId, String, String)>,
    pub load: CollectionsLoad,
    pub offset: u32,
    pub loading_more: bool,
    pub generation: u64,
    /// The selected game's installed collections, by slug.
    pub installed: HashMap<String, InstalledCollectionSummary>,
    /// The Wabbajack tab is on show.
    pub show_modlists: bool,
    pub modlists: Option<Entity<WabbajackView>>,
    /// Follows mod changes, so the marks stay current.
    follow: Option<Task<()>>,
}

fn map_sort(sort: StoreModSort) -> CollectionSort {
    match sort {
        StoreModSort::Popular | StoreModSort::Downloads => CollectionSort::Downloads,
        StoreModSort::Endorsements => CollectionSort::Endorsements,
        StoreModSort::Updated => CollectionSort::Newest,
    }
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl ModStoreSection {
    pub(crate) fn open_collection_from_link(
        &mut self,
        col: CollectionRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config_raw_dirty {
            self.guard_editor(
                move |this, w, cx| this.open_collection_from_link(col, w, cx),
                cx,
            );
            return;
        }
        let target = squash(&col.domain);
        let matched = self
            .games
            .iter()
            .find(|g| squash(&g.title) == target)
            .map(|g| g.id())
            .or_else(|| self.selected_game.clone());
        let Some(gid) = matched else {
            notify_warning(
                t("manage.mod_store.collections.install_game_first"),
                window,
                cx,
            );
            return;
        };
        if self.selected_game.as_ref() != Some(&gid) {
            self.select_game(gid.clone(), window, cx);
        }
        self.sub_view = ModStoreSubView::Catalog;
        if !is_collections_view(self) {
            self.switch_collection_scope(true, window, cx);
        }
        self.load_collections(0, false, window, cx);
        open_collection_modal(
            gid,
            CollectionModalStart::Preview {
                slug: col.slug,
                revision: col.revision,
            },
            false,
            window,
            cx,
        );
    }

    pub(super) fn load_collections(
        &mut self,
        offset: u32,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_game.is_none() {
            self.collections.load = CollectionsLoad::Idle;
            cx.notify();
            return;
        }
        if !append {
            self.collections.installed.clear();
            self.load_installed_collections(window, cx);
        }
        self.follow_mod_changes(window, cx);
        self.collections.generation = self.collections.generation.wrapping_add(1);
        let generation = self.collections.generation;
        if append {
            self.collections.loading_more = true;
        } else {
            self.collections.load = CollectionsLoad::Loading;
            self.collections.offset = 0;
        }
        cx.notify();
        let query = self.query.clone();
        let sort = map_sort(self.sort);
        self.spawn_game_op(
            move |b, gid| async move {
                b.search_collections(&gid, &query, sort, false, offset)
                    .await
            },
            move |this, res, _, cx| {
                if this.collections.generation != generation {
                    return;
                }
                this.collections.loading_more = false;
                match res {
                    Ok(mut next) => {
                        this.collections.offset = offset;
                        if append
                            && let CollectionsLoad::Ready(mut prev) =
                                std::mem::replace(&mut this.collections.load, CollectionsLoad::Idle)
                        {
                            prev.items.append(&mut next.items);
                            prev.total = prev.total.max(next.total);
                            this.collections.load = CollectionsLoad::Ready(prev);
                        } else {
                            this.collections.load = CollectionsLoad::Ready(next);
                        }
                    }
                    Err(e) if !append => {
                        this.collections.load = CollectionsLoad::Failed(format!("{e:#}").into());
                    }
                    Err(_) => {}
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn load_installed_collections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.selected_game.clone();
        self.spawn_game_ok(
            |b, gid| async move { Ok((gid.clone(), b.last_collection_removal(&gid).await?)) },
            |s, (gid, recovery), _, cx| {
                if s.selected_game.as_ref() == Some(&gid) {
                    s.collections.undo = recovery.map(|(id, name)| (gid, id, name));
                    cx.notify()
                }
            },
            window,
            cx,
        );
        self.spawn_game_op(
            |b, gid| async move { b.installed_collections(&gid).await },
            move |this, found, window, cx| {
                if this.selected_game != wanted {
                    return;
                }
                match found {
                    Ok(found) => {
                        let by_slug = found.into_iter().map(|c| (c.slug.clone(), c));
                        this.collections.installed = by_slug.collect();
                        if !this.collections.installed.is_empty() {
                            this.check_collection_updates(window, cx);
                        }
                        cx.notify();
                    }
                    Err(e) => tracing::warn!("reading the installed collections: {e:#}"),
                }
            },
            window,
            cx,
        );
    }

    /// Mark the installed collections that have an update.
    fn check_collection_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.selected_game.clone();
        self.spawn_game_ok(
            |b, gid| async move { b.installed_collections_checked(&gid).await },
            move |this, found, _, cx| {
                if this.selected_game != wanted {
                    return;
                }
                for checked in found {
                    if let Some(known) = this.collections.installed.get_mut(&checked.slug) {
                        known.update = checked.update;
                    }
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn follow_mod_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collections.follow.is_some() {
            return;
        }
        let mut rx = backend(cx).subscribe();
        self.collections.follow = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let changed = match rx.recv().await {
                    Ok(Event::ModsChanged(id)) => Some(id),
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => None,
                    Err(RecvError::Closed) => break,
                };
                let reload = this.update_in(cx, |this, window, cx| {
                    if changed.is_none() || changed == this.selected_game {
                        this.load_installed_collections(window, cx);
                    }
                });
                if reload.is_err() {
                    break;
                }
            }
        }));
    }

    /// The Wabbajack view of the selected game, made anew when the game
    /// changed.
    pub(super) fn ensure_modlists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.selected_game.clone() else {
            self.collections.modlists = None;
            return;
        };
        let current = self.collections.modlists.as_ref();
        if current.is_none_or(|view| view.read(cx).game != game) {
            let view = cx.new(|cx| WabbajackView::new(game, true, window, cx));
            self.collections.modlists = Some(view);
        }
    }

    pub(super) fn render_nexus_subbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let undo = self
            .collections
            .undo
            .clone()
            .filter(|(id, _, _)| Some(id) == self.selected_game.as_ref())
            .map(|(game, token, name)| {
                tonal_secondary_btn(
                    "undo-collection",
                    IconName::Undo2,
                    format!("{} · {}", t("manage.mod_store.undo"), name).into(),
                    0.75,
                    cx,
                )
                .on_click(cx.listener(move |_, _, w, cx| {
                    crate::collection_manage::restore(game.clone(), token.clone(), w, cx)
                }))
            });
        let import_btn = tonal_secondary_btn(
            "mod-store-import-collection",
            IconName::Link,
            t("manage.mod_store.collections.import_link"),
            0.75,
            cx,
        )
        .on_click(cx.listener(|this, _, w, cx| {
            let Some(gid) = this.selected_game.clone() else {
                notify_warning(t("manage.mod_store.collections.install_game_first"), w, cx);
                return;
            };
            open_import_collection_modal(gid, w, cx);
        }));
        h_flex()
            .items_center()
            .flex_wrap()
            .flex_shrink_0()
            .gap_2()
            .children(undo)
            .child(import_btn)
            .into_any_element()
    }

    pub(super) fn render_collections_body(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        match &self.collections.load {
            CollectionsLoad::Idle | CollectionsLoad::Loading => {
                muted_sm(t("manage.mod_store.collections.loading"), cx)
                    .p_4()
                    .into_any_element()
            }
            CollectionsLoad::Failed(err) => ui::status_banner(
                "mod-store-collections-err",
                IconName::TriangleAlert,
                c.warning,
                err.clone(),
                None,
                cx,
            )
            .into_any_element(),
            CollectionsLoad::Ready(page) if page.items.is_empty() => {
                muted_sm(t("manage.mod_store.collections.empty"), cx)
                    .p_4()
                    .into_any_element()
            }
            CollectionsLoad::Ready(page) => {
                let cols = ui::grid_cols_for_pane(window, 19.0, 6) as u16;
                let has_more = u64::from(self.collections.offset) + u64::from(COLLECTION_PAGE_SIZE)
                    < u64::from(page.total);
                let next_offset = self.collections.offset + COLLECTION_PAGE_SIZE;
                let load_more = has_more.then(|| {
                    h_flex().justify_center().pt_2().child(
                        Button::new("mod-store-collections-more")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("manage.mod_store.load_more"))
                            .loading(self.collections.loading_more)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.load_collections(next_offset, true, w, cx);
                            })),
                    )
                });
                div()
                    .id("mod-store-collections-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_3()
                            .pb_4()
                            .child(
                                div().w_full().grid().grid_cols(cols).gap_3().children(
                                    page.items.iter().enumerate().map(|(ix, item)| {
                                        self.render_collection_card(ix, item, cx)
                                    }),
                                ),
                            )
                            .children(load_more),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_collection_card(
        &self,
        ix: usize,
        item: &CollectionSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slug = item.slug.clone();
        let revision = (item.revision > 0).then_some(item.revision);
        let Some(gid) = self.selected_game.clone() else {
            return div().into_any_element();
        };
        let installed = self.collections.installed.get(&item.slug).map(|found| {
            let (mark, tone) = activity_mark(found);
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .items_center()
                .child(Pill::tonal(mark, tone))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(collection_buttons(&gid, found, ix)),
                )
                .into_any_element()
        });
        collection_tile(("mod-store-col-card", ix), item, installed, cx)
            .on_click(move |_, w, cx| {
                open_collection_modal(
                    gid.clone(),
                    CollectionModalStart::Preview {
                        slug: slug.clone(),
                        revision,
                    },
                    false,
                    w,
                    cx,
                );
            })
            .into_any_element()
    }
}

pub(super) fn is_collections_view(section: &ModStoreSection) -> bool {
    section.provider == StoreModProviderKind::Nexus
        && section.collections.scope == NexusScope::Collections
}
