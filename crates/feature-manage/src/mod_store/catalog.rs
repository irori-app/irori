//! Catalog toolbar, category chips, skeleton grid, and virtualized Grid/List
//! views for `Stores > Mods`.

mod card;
pub(super) use card::is_loader_card;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems, uniform_list,
};
use irori_core::Runner;
use irori_services::{
    ModStoreAction, ModStoreCard, StoreModProviderKind, StoreModSort, StoreModSource,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::surface::{hairline_color, hairline_strong};
use irori_ui::tooltip::info_tip;

use crate::common::{
    capsule_input, card as surface_card, segmented_pill, segmented_track, tonal_pill_surface,
};

use super::game_rail::GAME_RAIL_WIDTH_REM;
use super::{CatalogLoad, CatalogViewMode, ModStoreSection, WorkshopScope, ui};

const MAX_CATEGORY_CHIPS: usize = 10;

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

impl ModStoreSection {
    pub(super) fn sync_catalog_installed_state(&mut self) {
        let CatalogLoad::Ready(page) = &mut self.catalog else {
            return;
        };
        let Some(view) = &self.mods_view else {
            for card in &mut page.cards {
                if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
                    continue;
                }
                card.installed_mod_id = None;
                card.installed_version = None;
                card.has_update = false;
            }
            self.rebuild_filtered_cards();
            return;
        };
        for card in &mut page.cards {
            if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
                continue;
            }
            let src = store_mod_source(&card.action);
            let found = view.list.find_source(&src);
            card.installed_mod_id = found.map(|m| m.id.clone());
            card.installed_version = found.and_then(|m| m.version.clone());
            if found.is_none() {
                card.has_update = false;
            } else if let (Some(ins_ver), Some(latest)) =
                (card.installed_version.as_deref(), card.version.as_deref())
            {
                card.has_update = !latest.is_empty() && ins_ver != latest;
            }
        }
        self.rebuild_filtered_cards();
    }

    pub(super) fn rebuild_catalog_cache(&mut self) {
        if let CatalogLoad::Ready(page) = &self.catalog {
            self.cached_catalog_categories =
                std::rc::Rc::new(Self::catalog_categories(&page.cards));
        } else {
            self.cached_catalog_categories = std::rc::Rc::default();
        }
        self.rebuild_filtered_cards();
    }

    pub(super) fn rebuild_filtered_cards(&mut self) {
        let CatalogLoad::Ready(page) = &self.catalog else {
            self.cached_filtered_cards = std::rc::Rc::default();
            return;
        };
        let filtered: Vec<ModStoreCard> = match self.selected_category.as_deref() {
            Some(cat) => page
                .cards
                .iter()
                .filter(|c| c.categories.iter().any(|x| x.eq_ignore_ascii_case(cat)))
                .cloned()
                .collect(),
            None => page.cards.clone(),
        };
        self.cached_filtered_cards = std::rc::Rc::new(filtered);
    }

    fn catalog_categories(cards: &[ModStoreCard]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in cards {
            for cat in &c.categories {
                let trimmed = cat.trim();
                if !trimmed.is_empty()
                    && !out
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(trimmed))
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
        let theme = cx.theme();
        let border = hairline_strong(cx);
        let active_sort = self.sort;
        let sec = cx.entity().downgrade();
        let variant = ButtonCustomVariant::new(cx)
            .color(theme.secondary.opacity(0.75))
            .foreground(theme.foreground)
            .hover(theme.secondary_hover)
            .active(theme.secondary_active);

        Button::new("mod-store-sort")
            .small()
            .custom(variant)
            .border_1()
            .border_color(border)
            .rounded_full()
            .icon(IconName::ArrowDownUp)
            .label(sort_label(active_sort))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for sort_opt in StoreModSort::ALL {
                    let sec_click = sec.clone();
                    menu = menu.item(
                        PopupMenuItem::new(sort_label(sort_opt))
                            .checked(active_sort == sort_opt)
                            .on_click(move |_, w, cx| {
                                let _ = sec_click.update(cx, |this, cx| {
                                    if this.sort != sort_opt {
                                        this.sort = sort_opt;
                                        this.selected_category = None;
                                        this.load_catalog(1, false, w, cx);
                                    }
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (primary, muted, muted_bg, radius, radius_lg, secondary, fg, warning) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.radius_lg,
                theme.secondary,
                theme.foreground,
                theme.warning,
            )
        };
        let has_query = !self.query.trim().is_empty();

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(muted.opacity(0.85))
            .into_any_element();
        let search_box = div().w(rems(14.0)).flex_shrink_0().child(capsule_input(
            &self.search_input,
            Some(search_icon),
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
        let mut providers: Vec<StoreModProviderKind> = StoreModProviderKind::FILTERS.to_vec();
        if is_steam_game {
            providers.push(StoreModProviderKind::SteamWorkshop);
        }
        let provider_group = segmented_track(cx).id("mod-store-providers").children(
            providers
                .into_iter()
                .enumerate()
                .map(|(ix, prov)| {
                    let active = self.provider == prov;
                    let prov_label = if prov == StoreModProviderKind::All {
                        t("manage.mod_store.category_all")
                    } else if prov == StoreModProviderKind::SteamWorkshop {
                        t("manage.mod_store.tab.workshop")
                    } else {
                        SharedString::from(prov.label())
                    };
                    let prov_icon = match prov {
                        StoreModProviderKind::All => None,
                        StoreModProviderKind::Thunderstore => {
                            Some(StoreLogo::Thunderstore.icon().xsmall())
                        }
                        StoreModProviderKind::GameBanana => {
                            Some(StoreLogo::GameBanana.icon().xsmall())
                        }
                        StoreModProviderKind::Nexus => Some(StoreLogo::NexusMods.icon().xsmall()),
                        StoreModProviderKind::SteamWorkshop => {
                            Some(StoreLogo::Steam.icon().xsmall())
                        }
                    };
                    segmented_pill(
                        ElementId::Name(format!("mod-store-prov-{ix}").into()),
                        active,
                        primary,
                        cx,
                    )
                    .children(prov_icon)
                    .child(prov_label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.provider != prov {
                            this.provider = prov;
                            if prov == StoreModProviderKind::SteamWorkshop {
                                this.workshop_scope = WorkshopScope::Browse;
                            }
                            this.selected_category = None;
                            this.load_catalog(1, false, w, cx);
                        }
                    }))
                }),
        );

        let grid_label = t("manage.mod_store.view.grid");
        let list_label = t("manage.mod_store.view.list");
        let view_toggle = segmented_track(cx)
            .id("mod-store-view-mode")
            .child(
                segmented_pill(
                    "mod-store-view-grid",
                    self.view_mode == CatalogViewMode::Grid,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::LayoutGrid).xsmall())
                .child(grid_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.view_mode != CatalogViewMode::Grid {
                        this.view_mode = CatalogViewMode::Grid;
                        cx.notify();
                    }
                })),
            )
            .child(
                segmented_pill(
                    "mod-store-view-list",
                    self.view_mode == CatalogViewMode::List,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::List).xsmall())
                .child(list_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.view_mode != CatalogViewMode::List {
                        this.view_mode = CatalogViewMode::List;
                        cx.notify();
                    }
                })),
            );

        let controls_row = h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(search_box)
                    .child(provider_group),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(self.render_sort_dropdown(cx))
                    .child(view_toggle),
            );

        let show_workshop_subbar = is_workshop
            && self.aurelia_enabled
            && !matches!(self.catalog, CatalogLoad::AureliaUnavailable);
        let workshop_subbar = show_workshop_subbar.then(|| {
            let scope_tabs = segmented_track(cx)
                .id("mod-store-workshop-scope")
                .child(
                    segmented_pill(
                        "mod-store-workshop-browse",
                        self.workshop_scope == WorkshopScope::Browse,
                        primary,
                        cx,
                    )
                    .child(t("manage.mod_store.workshop.browse"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if this.workshop_scope != WorkshopScope::Browse {
                            this.workshop_scope = WorkshopScope::Browse;
                            this.selected_category = None;
                            this.load_catalog(1, false, w, cx);
                        }
                    })),
                )
                .child(
                    segmented_pill(
                        "mod-store-workshop-subscribed",
                        self.workshop_scope == WorkshopScope::Subscribed,
                        primary,
                        cx,
                    )
                    .child(t("manage.mod_store.workshop.subscribed"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if this.workshop_scope != WorkshopScope::Subscribed {
                            this.workshop_scope = WorkshopScope::Subscribed;
                            this.selected_category = None;
                            this.load_catalog(1, false, w, cx);
                        }
                    })),
                );
            h_flex()
                .w_full()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_2()
                .child(scope_tabs)
                .child(
                    Button::new("mod-store-workshop-refresh")
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.mod_store.workshop.refresh"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.load_catalog(1, false, w, cx);
                        })),
                )
        });

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2p5()
            .children(self.render_game_hero(window, cx))
            .children(self.render_missing_loader_banner(cx))
            .child(controls_row)
            .children(workshop_subbar);

        let rem_px: f32 = window.rem_size().into();
        let vis_w_px: f32 = irori_ui::style::visible_size(window).width.into();
        let avail_rem = (vis_w_px / rem_px.max(1.0) - GAME_RAIL_WIDTH_REM - 4.5).max(16.0);
        let cols = ((avail_rem / 19.0).floor() as u16).clamp(1, 4);

        match &self.catalog {
            CatalogLoad::Idle | CatalogLoad::Loading => {
                let skeleton_count = (cols as usize) * 2;
                let pulse = muted_bg.opacity(0.65);
                let pulse_soft = muted_bg.opacity(0.4);
                let sk_radius = radius;
                let skeletons = (0..skeleton_count).map(|_| {
                    surface_card(cx)
                        .w_full()
                        .h(rems(card::MOD_CARD_HEIGHT_REM))
                        .gap_2p5()
                        .child(
                            h_flex()
                                .gap_2p5()
                                .child(
                                    div()
                                        .w(rems(3.0))
                                        .h(rems(3.0))
                                        .flex_shrink_0()
                                        .rounded(sk_radius)
                                        .bg(pulse_soft),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .gap_1p5()
                                        .child(
                                            div().w(rems(10.0)).h(rems(0.9)).rounded_sm().bg(pulse),
                                        )
                                        .child(
                                            div()
                                                .w(rems(6.0))
                                                .h(rems(0.7))
                                                .rounded_sm()
                                                .bg(pulse_soft),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().w_full().h(rems(0.7)).rounded_sm().bg(pulse_soft))
                                .child(
                                    div().w(rems(12.0)).h(rems(0.7)).rounded_sm().bg(pulse_soft),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .child(div().w(rems(5.0)).h(rems(0.8)).rounded_sm().bg(pulse_soft))
                                .child(div().w(rems(5.5)).h(rems(1.6)).rounded_full().bg(pulse)),
                        )
                });
                col = col.child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(cols)
                        .gap_3()
                        .children(skeletons),
                );
            }
            CatalogLoad::AureliaUnavailable => {
                col = col.child(
                    v_flex()
                        .id("mod-store-workshop-enable-aurelia")
                        .w_full()
                        .items_start()
                        .gap_3()
                        .p_6()
                        .rounded(radius_lg)
                        .bg(secondary)
                        .border_1()
                        .border_color(hairline_color(cx))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Puzzle).small().text_color(primary))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(fg)
                                        .child(t("manage.mod_store.workshop.aurelia_title")),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.mod_store.workshop.aurelia_desc")),
                        )
                        .child(
                            Button::new("mod-store-workshop-enable-aurelia-btn")
                                .primary()
                                .small()
                                .rounded_full()
                                .icon(IconName::Settings)
                                .label(t("manage.mod_store.workshop.enable_aurelia"))
                                .on_click(|_, _, cx| {
                                    crate::request_store_runner(Runner::Steam, cx);
                                }),
                        ),
                );
            }
            CatalogLoad::Failed {
                message: err,
                auth_required,
            } => {
                let auth_required = *auth_required;
                let trailing: Option<AnyElement> = if is_workshop {
                    let retry = Button::new("mod-store-workshop-retry")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.mod_store.workshop.retry"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.load_catalog(1, false, w, cx);
                        }))
                        .into_any_element();
                    Some(if auth_required {
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("mod-store-workshop-aurelia-login")
                                    .small()
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::LogIn)
                                    .label(t("manage.steam.aurelia.login_button"))
                                    .on_click(|_, w, cx| {
                                        crate::open_aurelia_login_dialog(w, cx);
                                    }),
                            )
                            .child(retry)
                            .into_any_element()
                    } else {
                        retry
                    })
                } else {
                    None
                };
                col = col.child(ui::status_banner(
                    "mod-store-err",
                    IconName::TriangleAlert,
                    warning,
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
                        warning,
                        SharedString::from(w.clone()),
                        None,
                        cx,
                    ));
                }

                let categories = std::rc::Rc::clone(&self.cached_catalog_categories);
                if categories.len() > 1 {
                    let selected_cat = self.selected_category.clone();
                    let mut chips = h_flex().w_full().flex_shrink_0().flex_wrap().gap_1p5();
                    chips = chips.child(
                        tonal_pill_surface(
                            "mod-store-cat-all",
                            selected_cat.is_none(),
                            primary,
                            cx,
                        )
                        .child(t("manage.mod_store.category_all"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.selected_category.is_some() {
                                this.selected_category = None;
                                this.rebuild_filtered_cards();
                                cx.notify();
                            }
                        })),
                    );
                    for (ix, cat) in categories.iter().enumerate() {
                        let active = selected_cat
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(cat));
                        let cat_owned = cat.clone();
                        chips = chips.child(
                            tonal_pill_surface(
                                ElementId::Name(format!("mod-store-cat-{ix}").into()),
                                active,
                                primary,
                                cx,
                            )
                            .child(SharedString::from(cat.clone()))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.selected_category = if active {
                                        None
                                    } else {
                                        Some(cat_owned.clone())
                                    };
                                    this.rebuild_filtered_cards();
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    col = col.child(chips);
                }

                let cards_rc = std::rc::Rc::clone(&self.cached_filtered_cards);

                if cards_rc.is_empty() {
                    let needs_nexus = !is_workshop && self.nexus_user.is_none();
                    let has_cat = self.selected_category.is_some();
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
                    col = col.child(
                        v_flex()
                            .w_full()
                            .gap_2p5()
                            .p_6()
                            .rounded(radius_lg)
                            .bg(secondary)
                            .border_1()
                            .border_color(hairline_color(cx))
                            .child(div().text_sm().text_color(fg).child(empty_text))
                            .when(has_query || has_cat || needs_nexus, |box_el| {
                                box_el.child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .when(has_query || has_cat, |r| {
                                            r.child(
                                                Button::new("mod-store-empty-clear")
                                                    .outline()
                                                    .small()
                                                    .rounded_full()
                                                    .icon(IconName::X)
                                                    .label(t("manage.mod_store.clear_search"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        let had_cat =
                                                            this.selected_category.take().is_some();
                                                        if had_cat {
                                                            this.rebuild_filtered_cards();
                                                        }
                                                        this.apply_quick_query("", w, cx);
                                                        if had_cat {
                                                            cx.notify();
                                                        }
                                                    })),
                                            )
                                        })
                                        .when(needs_nexus, |r| {
                                            r.child(
                                                Button::new("mod-store-empty-connect-nexus")
                                                    .outline()
                                                    .small()
                                                    .rounded_full()
                                                    .icon(IconName::Link)
                                                    .label(t("manage.mod_store.nexus.connect_btn"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.open_nexus_connect_dialog(w, cx);
                                                    })),
                                            )
                                            .child(
                                                info_tip(
                                                    "mod-store-empty-nexus",
                                                    t("manage.mod_store.empty_nexus_hint"),
                                                    cx,
                                                ),
                                            )
                                        }),
                                )
                            }),
                    );
                } else if self.view_mode == CatalogViewMode::List {
                    let row_count = cards_rc.len();
                    let list = uniform_list(
                        "mod-store-catalog-list",
                        row_count,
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
                    let row_count = cards_rc.len().div_ceil(cols_usize);
                    let list = uniform_list(
                        "mod-store-catalog-rows",
                        row_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            range
                                .map(|row_ix| {
                                    let start = row_ix * cols_usize;
                                    let end = (start + cols_usize).min(cards_rc.len());
                                    let row_cards: Vec<AnyElement> = (start..end)
                                        .filter_map(|ix| cards_rc.get(ix).map(|c| (ix, c)))
                                        .map(|(ix, item)| this.render_card(ix, item, window, cx))
                                        .collect();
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
                    let next_page = self.page + 1;
                    col = col.child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .justify_center()
                            .pt_1()
                            .child(
                                Button::new("mod-store-load-more")
                                    .outline()
                                    .small()
                                    .rounded_full()
                                    .icon(IconName::ChevronDown)
                                    .loading(self.loading_more)
                                    .disabled(self.loading_more)
                                    .label(t("manage.mod_store.load_more"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.load_catalog(next_page, true, w, cx);
                                    })),
                            ),
                    );
                }
            }
        }

        col.into_any_element()
    }
}
