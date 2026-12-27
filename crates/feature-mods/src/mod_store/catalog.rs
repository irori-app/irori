//! Catalog toolbar, category chips, skeleton grid, and virtualized Grid/List
//! views for `Stores > Mods`.

mod bulk_bar;
mod bulk_runner;

use irori_services_mods::ModsServiceExt as _;
mod card;
pub(super) use card::is_loader_card;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Side, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems, uniform_list,
};
use irori_core::{GameId, Runner};
use irori_services_mods::{ModProgress, StoreInstallOutcome};
use irori_services_mods::{
    ModStoreAction, ModStoreCard, StoreModProviderKind, StoreModSort, StoreModSource,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, StoreLogo};
use irori_ui::i18n::t;
use irori_ui::surface::surface;
use irori_ui::theme::UiColors;
use irori_ui::tooltip::info_tip;

use crate::common::{
    cap_btn, capsule_input, card as surface_card, notify_success, row_between, segmented_pill,
    segmented_track, tonal_secondary_btn,
};

use super::{
    CatalogLoad, CatalogViewMode, ModStoreSection, WorkshopScope, fomod, nexus_window, ui,
};

const MAX_CATEGORY_CHIPS: usize = 10;

fn sort_icon(sort: StoreModSort) -> IconName {
    match sort {
        StoreModSort::Popular => IconName::Zap,
        StoreModSort::Downloads => IconName::Download,
        StoreModSort::Updated => IconName::Clock,
        StoreModSort::Endorsements => IconName::Heart,
    }
}

fn source_icon(source: StoreModProviderKind) -> Icon {
    match source {
        StoreModProviderKind::All => Icon::new(IconName::Layers),
        StoreModProviderKind::Thunderstore => StoreLogo::Thunderstore.icon(),
        StoreModProviderKind::GameBanana => StoreLogo::GameBanana.icon(),
        StoreModProviderKind::Nexus => StoreLogo::NexusMods.icon(),
        StoreModProviderKind::SteamWorkshop => StoreLogo::Steam.icon(),
    }
}

fn sort_label(sort: StoreModSort) -> SharedString {
    match sort {
        StoreModSort::Popular => t("manage.mod_store.sort.popular"),
        StoreModSort::Downloads => t("manage.mod_store.sort.downloads"),
        StoreModSort::Updated => t("manage.mod_store.sort.updated"),
        StoreModSort::Endorsements => t("manage.mod_store.sort.endorsements"),
    }
}

pub(super) fn store_mod_source(action: &ModStoreAction) -> StoreModSource {
    match action {
        ModStoreAction::DirectThunderstore {
            community,
            namespace,
            name,
            ..
        } => StoreModSource::Thunderstore {
            community: community.clone(),
            namespace: namespace.clone(),
            name: name.clone(),
        },
        ModStoreAction::DirectGameBanana {
            game_id, mod_id, ..
        } => StoreModSource::GameBanana {
            game_id: *game_id,
            mod_id: *mod_id,
            file_id: 0,
        },
        ModStoreAction::DirectNexus { domain, mod_id, .. }
        | ModStoreAction::NexusBrowser { domain, mod_id, .. } => StoreModSource::Nexus {
            domain: domain.clone(),
            mod_id: *mod_id,
            file_id: 0,
        },
        ModStoreAction::SteamWorkshopSubscribe {
            app_id,
            published_file_id,
        } => StoreModSource::SteamWorkshop {
            app_id: *app_id,
            published_file_id: *published_file_id,
        },
    }
}

fn skeleton_card(cx: &App) -> Div {
    let c = UiColors::of(cx);
    let (pulse, soft) = (c.muted_bg.opacity(0.65), c.muted_bg.opacity(0.4));
    let bar = |w: f32, h: f32, bg| div().w(rems(w)).h(rems(h)).rounded_sm().bg(bg);
    surface_card(cx)
        .w_full()
        .h(rems(card::MOD_CARD_HEIGHT_REM))
        .gap_2p5()
        .p_3()
        .child(
            div()
                .w_full()
                .h(rems(7.))
                .flex_shrink_0()
                .rounded(cx.theme().radius)
                .bg(soft),
        )
        .child(
            v_flex()
                .gap_1p5()
                .child(bar(10., 0.9, pulse))
                .child(bar(6., 0.7, soft)),
        )
        .child(
            v_flex()
                .flex_1()
                .gap_1()
                .child(div().w_full().h(rems(0.7)).rounded_sm().bg(soft))
                .child(bar(12.0, 0.7, soft)),
        )
        .child(
            row_between()
                .child(bar(5.0, 0.8, soft))
                .child(div().w(rems(5.5)).h(rems(1.6)).rounded_full().bg(pulse)),
        )
}

impl ModStoreSection {
    pub(super) fn handle_store_install_outcome(
        &mut self,
        res: anyhow::Result<StoreInstallOutcome>,
        game_id: &GameId,
        card: &ModStoreCard,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_game = self.selected_game.as_ref() == Some(game_id);
        match res {
            Ok(StoreInstallOutcome::Installed { names }) => {
                notify_success(ui::install_outcome_summary(&names, &card.name), window, cx);
                if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
                    self.mark_workshop_card_subscribed(&card.id, cx);
                } else if same_game {
                    self.load_installed(window, cx);
                }
            }
            Ok(StoreInstallOutcome::WaitingForNxm { url, mod_name }) => {
                let opened = match &card.action {
                    ModStoreAction::NexusBrowser { domain, mod_id, .. } => {
                        let job = nexus_window::PendingNexusJob {
                            game_id: game_id.clone(),
                            domain: domain.clone(),
                            mod_id: *mod_id,
                            mod_name: card.name.clone(),
                            version,
                            author: (!card.author.is_empty()).then(|| card.author.clone()),
                            summary: (!card.summary.is_empty()).then(|| card.summary.clone()),
                        };
                        nexus_window::open_nexus_mod_window(
                            job,
                            url.clone(),
                            cx.entity().downgrade(),
                            window,
                            cx,
                        )
                    }
                    _ => false,
                };
                if !opened && let Some(valid) = irori_ui::web_url(&url) {
                    cx.open_url(&valid);
                }
                if same_game {
                    self.waiting_nxm = Some((mod_name, url));
                }
                cx.notify();
            }
            Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
                fomod::open_fomod_dialog(prompt, cx.entity().downgrade(), window, cx);
                cx.notify();
            }
            Err(e) => {
                ui::push_error_toast(&e, window, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn download_card(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() || self.bulk.is_some()
        {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        let card_clone = card.clone();
        self.spawn_game_op(
            move |b, gid| async move {
                b.install_store_mod_card(&gid, &card_clone, ModProgress::default())
                    .await
            },
            move |this, res, w, cx| {
                this.downloading_card_id = None;
                let ver = card.version.clone();
                this.handle_store_install_outcome(res, &id, &card, ver, w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn sync_catalog_installed_state(&mut self) {
        let CatalogLoad::Ready(page) = &mut self.catalog else {
            return;
        };
        let view = self.mods_view.as_ref();
        for card in &mut page.cards {
            ui::sync_card_installed(card, view);
        }
        self.rebuild_filtered_cards();
    }

    pub(super) fn rebuild_catalog_cache(&mut self) {
        self.cached_catalog_categories = match &self.catalog {
            CatalogLoad::Ready(page) => std::rc::Rc::new(Self::catalog_categories(&page.cards)),
            _ => std::rc::Rc::default(),
        };
        self.rebuild_filtered_cards();
    }

    pub(super) fn rebuild_filtered_cards(&mut self) {
        let CatalogLoad::Ready(page) = &self.catalog else {
            self.cached_filtered_cards = std::rc::Rc::default();
            return;
        };
        let mut filtered = match self.selected_category.as_deref() {
            Some(cat) => page
                .cards
                .iter()
                .filter(|c| c.categories.iter().any(|x| x.eq_ignore_ascii_case(cat)))
                .cloned()
                .collect(),
            None => page.cards.clone(),
        };
        if self.alphabetical {
            irori_core::util::sort_by_cached_key(&mut filtered, |card| card.name.to_lowercase());
        }
        self.cached_filtered_cards = std::rc::Rc::new(filtered);
        self.selection.keep_shown(&self.cached_filtered_cards);
    }

    fn catalog_categories(cards: &[ModStoreCard]) -> Vec<String> {
        let mut out = Vec::new();
        for c in cards {
            for cat in &c.categories {
                let trimmed = cat.trim();
                if !trimmed.is_empty()
                    && !out
                        .iter()
                        .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
                {
                    out.push(trimmed.to_string());
                    if out.len() >= MAX_CATEGORY_CHIPS {
                        return out;
                    }
                }
            }
        }
        out
    }

    fn render_sort_dropdown(&self, cx: &mut Context<Self>) -> AnyElement {
        let active_sort = self.sort;
        let catalog = !super::collections::is_collections_view(self);
        let alphabetical = catalog && self.alphabetical;
        let sec = cx.entity().downgrade();
        tonal_secondary_btn(
            "mod-store-sort",
            if alphabetical {
                IconName::List
            } else {
                sort_icon(active_sort)
            },
            if alphabetical {
                t("manage.mod_store.picker.az")
            } else {
                sort_label(active_sort)
            },
            0.75,
            cx,
        )
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, window, _| {
            menu = menu
                .min_w(window.rem_size() * 15.)
                .check_side(Side::Right)
                .label(t("manage.mod_store.picker.sort"));
            for sort_opt in StoreModSort::ALL {
                let sec_click = sec.clone();
                menu = menu.item(
                    PopupMenuItem::new(sort_label(sort_opt))
                        .icon(sort_icon(sort_opt))
                        .checked(!alphabetical && active_sort == sort_opt)
                        .on_click(move |_, w, cx| {
                            let _ = sec_click.update(cx, |this, cx| {
                                if catalog && this.alphabetical {
                                    this.alphabetical = false;
                                    this.rebuild_filtered_cards();
                                    cx.notify();
                                }
                                if this.sort != sort_opt {
                                    this.sort = sort_opt;
                                    this.selected_category = None;
                                    if super::collections::is_collections_view(this) {
                                        this.load_collections(0, false, w, cx);
                                    } else {
                                        this.load_catalog(1, false, w, cx);
                                    }
                                }
                            });
                        }),
                );
            }
            if catalog {
                let sec = sec.clone();
                menu = menu.separator().item(
                    PopupMenuItem::new(t("manage.mod_store.picker.az"))
                        .icon(IconName::List)
                        .checked(alphabetical)
                        .on_click(move |_, _, cx| {
                            if let Err(err) = sec.update(cx, |this, cx| {
                                this.alphabetical = true;
                                this.rebuild_filtered_cards();
                                cx.notify();
                            }) {
                                tracing::debug!(?err, "Mods view closed before action");
                            }
                        }),
                );
            }
            menu
        })
        .into_any_element()
    }

    fn select_provider(
        &mut self,
        prov: StoreModProviderKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider != prov {
            self.provider = prov;
            if prov == StoreModProviderKind::SteamWorkshop {
                self.workshop_scope = WorkshopScope::Browse;
            }
            self.selected_category = None;
            if super::collections::is_collections_view(self) {
                self.load_collections(0, false, w, cx);
            } else {
                self.load_catalog(1, false, w, cx);
            }
        }
    }

    fn render_provider_group(&self, is_steam_game: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut providers: Vec<StoreModProviderKind> = StoreModProviderKind::FILTERS.to_vec();
        if is_steam_game {
            providers.push(StoreModProviderKind::SteamWorkshop);
        }
        let label_for = |prov: StoreModProviderKind| {
            if prov == StoreModProviderKind::All {
                t("manage.mod_store.picker.all")
            } else if prov == StoreModProviderKind::SteamWorkshop {
                t("manage.mod_store.tab.workshop")
            } else {
                SharedString::from(prov.label())
            }
        };
        let active = self.provider;
        let section = cx.entity().downgrade();
        tonal_secondary_btn(
            "mod-store-source",
            IconName::Store,
            label_for(active),
            0.75,
            cx,
        )
        .icon(source_icon(active))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, window, _| {
            menu = menu
                .min_w(window.rem_size() * 15.)
                .check_side(Side::Right)
                .label(t("manage.mod_store.picker.source"));
            for &prov in &providers {
                let section = section.clone();
                menu = menu.item(
                    PopupMenuItem::new(label_for(prov))
                        .icon(source_icon(prov))
                        .checked(active == prov)
                        .on_click(move |_, w, cx| {
                            if let Err(err) =
                                section.update(cx, |this, cx| this.select_provider(prov, w, cx))
                            {
                                tracing::debug!(?err, "store closed before source selection");
                            }
                        }),
                );
            }
            menu
        })
        .into_any_element()
    }

    fn category_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected_category.clone();
        let categories = self.cached_catalog_categories.clone();
        let section = cx.entity().downgrade();
        tonal_secondary_btn(
            "mods-categories",
            IconName::List,
            selected
                .clone()
                .map(Into::into)
                .unwrap_or_else(|| t("manage.mod_store.picker.categories")),
            0.75,
            cx,
        )
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, window, _| {
            menu = menu
                .min_w(window.rem_size() * 15.)
                .check_side(Side::Right)
                .scrollable(true)
                .label(t("manage.mod_store.picker.categories"));
            for value in std::iter::once(None).chain(categories.iter().cloned().map(Some)) {
                let sec = section.clone();
                menu = menu.item(
                    PopupMenuItem::new(
                        value
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("manage.mod_store.category_all")),
                    )
                    .checked(value == selected)
                    .on_click(move |_, _, cx| {
                        if let Err(err) = sec.update(cx, |this, cx| {
                            this.selected_category = value.clone();
                            this.rebuild_filtered_cards();
                            cx.notify();
                        }) {
                            tracing::debug!(?err, "Mods view closed before action");
                        }
                    }),
                );
            }
            menu
        })
        .into_any_element()
    }

    fn render_view_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let view_modes = [
            (
                "mod-store-view-grid",
                CatalogViewMode::Grid,
                IconName::LayoutGrid,
                t("manage.mod_store.view.grid"),
            ),
            (
                "mod-store-view-list",
                CatalogViewMode::List,
                IconName::List,
                t("manage.mod_store.view.list"),
            ),
        ];
        segmented_track(cx)
            .id("mod-store-view-mode")
            .children(view_modes.into_iter().map(|(id, mode, icon, label)| {
                segmented_pill(id, self.view_mode == mode, c.primary, cx)
                    .child(Icon::new(icon).xsmall())
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.view_mode != mode {
                            this.view_mode = mode;
                            cx.notify();
                        }
                    }))
            }))
            .into_any_element()
    }

    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let has_query = !self.query.trim().is_empty();

        let search_box = div().flex_1().min_w(rems(12.)).child(capsule_input(
            &self.search_input,
            Some(ui::search_icon(cx)),
            true,
            true,
            window,
            cx,
        ));

        let is_steam_game = self
            .selected_game
            .as_ref()
            .is_some_and(|id| id.runner == Runner::Steam);
        let is_workshop = self.provider == StoreModProviderKind::SteamWorkshop;
        let provider_group = self.render_provider_group(is_steam_game, cx);
        let collections = super::collections::is_collections_view(self);

        let controls_row = row_between()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(19.))
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(search_box)
                    .when(
                        !collections
                            && (self.cached_catalog_categories.len() > 1
                                || self.selected_category.is_some()),
                        |r| r.child(self.category_menu(cx)),
                    )
                    .when(!collections, |row| row.child(provider_group)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(self.render_sort_dropdown(cx))
                    .when(self.provider == StoreModProviderKind::Nexus, |r| {
                        r.child(self.render_nexus_subbar(cx))
                    })
                    .when(!collections, |r| {
                        r.children(self.render_bulk_select_btn(window, cx))
                            .child(self.render_view_toggle(cx))
                    }),
            );

        let workshop_subbar = (is_workshop
            && self.aurelia_enabled
            && !matches!(self.catalog, CatalogLoad::AureliaUnavailable))
        .then(|| self.render_workshop_subbar(cx));

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2p5()
            .children(self.render_game_hero(window, cx))
            .children(self.render_missing_loader_banner(cx))
            .children(self.render_recomp_portable_banner(cx))
            .child(controls_row)
            .children(workshop_subbar);

        if collections {
            return col
                .child(self.render_collections_body(window, cx))
                .into_any_element();
        }

        let cols = ui::grid_cols_for_pane(window, 19.0, 6) as u16;

        match &self.catalog {
            CatalogLoad::Idle | CatalogLoad::Loading => {
                col = col.child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(cols)
                        .gap_3()
                        .children((0..(cols as usize) * 2).map(|_| skeleton_card(cx))),
                );
            }
            CatalogLoad::AureliaUnavailable => {
                col = col.child(self.render_aurelia_unavailable(cx));
            }
            CatalogLoad::Failed {
                message: err,
                auth_required,
            } => {
                let trailing =
                    is_workshop.then(|| self.render_workshop_error_actions(*auth_required, cx));
                col = col.child(ui::status_banner(
                    "mod-store-err",
                    IconName::TriangleAlert,
                    c.warning,
                    err.clone(),
                    trailing,
                    cx,
                ));
            }
            CatalogLoad::Ready(page) => {
                for (ix, w) in page.warnings.iter().enumerate() {
                    col = col.child(ui::status_banner(
                        ElementId::Name(format!("mod-store-warn-{ix}").into()),
                        IconName::TriangleAlert,
                        c.warning,
                        SharedString::from(w.clone()),
                        None,
                        cx,
                    ));
                }

                let cards_rc = std::rc::Rc::clone(&self.cached_filtered_cards);
                if cards_rc.is_empty() {
                    let (needs_nexus, has_cat) = (
                        !is_workshop && self.nexus_user.is_none(),
                        self.selected_category.is_some(),
                    );
                    let empty_text = if is_workshop {
                        match self.workshop_scope {
                            WorkshopScope::Browse => t("manage.mod_store.workshop.empty_browse"),
                            WorkshopScope::Subscribed => {
                                t("manage.mod_store.workshop.empty_subscribed")
                            }
                        }
                    } else {
                        t("manage.mod_store.empty_catalog")
                    };
                    col =
                        col.child(
                            surface(cx)
                                .w_full()
                                .gap_2p5()
                                .p_6()
                                .child(div().text_sm().text_color(c.fg).child(empty_text))
                                .when(has_query || has_cat || needs_nexus, |box_el| {
                                    box_el.child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .when(has_query || has_cat, |r| {
                                                r.child(cap_btn(
                                                    "mod-store-empty-clear",
                                                    CapsuleBtnVariant::Outline,
                                                    Some(IconName::X),
                                                    t("manage.mod_store.clear_search"),
                                                    cx.listener(|this, _, w, cx| {
                                                        let had_cat =
                                                            this.selected_category.take().is_some();
                                                        if had_cat {
                                                            this.rebuild_filtered_cards();
                                                        }
                                                        this.apply_quick_query("", w, cx);
                                                        if had_cat {
                                                            cx.notify();
                                                        }
                                                    }),
                                                ))
                                            })
                                            .when(needs_nexus, |r| {
                                                r.child(cap_btn(
                                                    "mod-store-empty-connect-nexus",
                                                    CapsuleBtnVariant::Outline,
                                                    Some(IconName::Link),
                                                    t("manage.mod_store.nexus.connect_btn"),
                                                    cx.listener(|this, _, w, cx| {
                                                        this.open_nexus_connect_dialog(w, cx);
                                                    }),
                                                ))
                                                .child(info_tip(
                                                    "mod-store-empty-nexus",
                                                    t("manage.mod_store.empty_nexus_hint"),
                                                    cx,
                                                ))
                                            }),
                                    )
                                }),
                        );
                } else if self.view_mode == CatalogViewMode::List {
                    let list = uniform_list(
                        "mod-store-catalog-list",
                        cards_rc.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            range
                                .filter_map(|ix| cards_rc.get(ix).map(|c| (ix, c)))
                                .map(|(ix, item)| {
                                    div()
                                        .w_full()
                                        .pb_2()
                                        .pr_1()
                                        .child(this.render_list_row(ix, item, window, cx))
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.catalog_scroll);
                    col = col.child(div().flex_1().min_h_0().w_full().child(list));
                } else {
                    let cols_usize = (cols as usize).max(1);
                    let list = uniform_list(
                        "mod-store-catalog-rows",
                        cards_rc.len().div_ceil(cols_usize),
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            range
                                .map(|row_ix| {
                                    let start = row_ix * cols_usize;
                                    let end = (start + cols_usize).min(cards_rc.len());
                                    let row_cards = (start..end)
                                        .filter_map(|ix| cards_rc.get(ix).map(|c| (ix, c)))
                                        .map(|(ix, item)| this.render_card(ix, item, window, cx));
                                    div()
                                        .w_full()
                                        .pb_3()
                                        .pr_1()
                                        .grid()
                                        .grid_cols(cols)
                                        .gap_3()
                                        .children(row_cards)
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.catalog_scroll);
                    col = col.child(div().flex_1().min_h_0().w_full().child(list));
                }

                if page.has_more && self.selected_category.is_none() {
                    col = col.child(self.render_load_more_row(self.page + 1, cx));
                }
            }
        }

        col.children(self.render_bulk_dock(cx)).into_any_element()
    }

    fn render_load_more_row(&self, next_page: u32, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_center()
            .pt_1()
            .child(CapsuleBtn {
                loading: self.loading_more,
                disabled: self.loading_more,
                ..cap_btn(
                    "mod-store-load-more",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::ChevronDown),
                    t("manage.mod_store.load_more"),
                    cx.listener(move |this, _, w, cx| {
                        this.load_catalog(next_page, true, w, cx);
                    }),
                )
            })
            .into_any_element()
    }
}
