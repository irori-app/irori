//! Dedicated inline Mod Detail page inside `Stores > Mods`.

use irori_services_mods::ModsServiceExt as _;
mod body;
mod header;
mod sidebar;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::{ModProgress, ModVersionEntry};
use irori_services_mods::{ModStoreAction, ModStoreCard, ModStoreDetail};
use irori_ui::i18n::{t, t_args};

use crate::common::{segmented_pill, segmented_track};

use super::game_rail::GAME_RAIL_WIDTH_REM;
use super::{ModStoreSection, ui};

/// Available width threshold (rem) below which the 2-column detail body stacks vertically.
const DETAIL_STACK_BELOW_REM: f32 = 54.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModDetailTab {
    #[default]
    Overview,
    Versions,
    Dependencies,
    Gallery,
    Configuration,
}

pub(super) enum DetailLoad {
    Loading,
    Ready(Box<ModStoreDetail>),
    Failed,
}

pub(super) struct ModDetailState {
    pub card: ModStoreCard,
    pub load: DetailLoad,
    pub tab: ModDetailTab,
    pub gallery_idx: usize,
    pub generation: u64,
    pub installing_version: Option<usize>,
}

impl ModStoreSection {
    pub(super) fn open_detail_page(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_game.is_none() {
            return;
        }
        self.detail_gen = self.detail_gen.wrapping_add(1);
        let generation = self.detail_gen;
        let is_installed = card.installed_mod_id.is_some();
        self.detail_page = Some(ModDetailState {
            card: card.clone(),
            load: DetailLoad::Loading,
            tab: ModDetailTab::Overview,
            gallery_idx: 0,
            generation,
            installing_version: None,
        });
        if is_installed && self.config_files.is_empty() {
            self.load_configs(window, cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
        self.fetch_detail_page(card, generation, window, cx);
    }

    pub(super) fn reload_detail_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_game.is_none() {
            return;
        }
        let is_nexus_premium = self.nexus_user.as_ref().is_some_and(|u| u.is_premium);
        self.detail_gen = self.detail_gen.wrapping_add(1);
        let generation = self.detail_gen;
        let Some(detail) = &mut self.detail_page else {
            return;
        };
        match &detail.card.action {
            ModStoreAction::DirectNexus { domain, mod_id, .. } if !is_nexus_premium => {
                detail.card.action = ModStoreAction::NexusBrowser {
                    files_url: format!(
                        "https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files"
                    ),
                    domain: domain.clone(),
                    mod_id: *mod_id,
                };
            }
            ModStoreAction::NexusBrowser { domain, mod_id, .. } if is_nexus_premium => {
                detail.card.action = ModStoreAction::DirectNexus {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: None,
                };
            }
            _ => {}
        }
        detail.generation = generation;
        detail.load = DetailLoad::Loading;
        detail.installing_version = None;
        let card = detail.card.clone();
        cx.notify();
        self.fetch_detail_page(card, generation, window, cx);
    }

    fn fetch_detail_page(
        &mut self,
        card: ModStoreCard,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_game_op(
            move |b, game_id| async move { b.mod_store_detail(&game_id, &card).await },
            move |this, res, _, cx| {
                let Some(detail) = &mut this.detail_page else {
                    return;
                };
                if detail.generation != generation {
                    return;
                }
                match res {
                    Ok(loaded) => {
                        detail.load = DetailLoad::Ready(Box::new(loaded));
                        this.sync_detail_installed_state();
                    }
                    Err(e) => {
                        tracing::warn!("loading mod details: {e:#}");
                        detail.load = DetailLoad::Failed;
                    }
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    pub(super) fn close_detail_page(&mut self, cx: &mut Context<Self>) {
        if self.detail_page.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn sync_detail_installed_state(&mut self) {
        let Some(detail) = &mut self.detail_page else {
            return;
        };
        ui::sync_card_installed(&mut detail.card, self.mods_view.as_ref());
        let DetailLoad::Ready(loaded) = &mut detail.load else {
            return;
        };
        for dep in &mut loaded.dependencies {
            dep.installed_version = self.mods_view.as_ref().and_then(|view| {
                let Some(ModStoreAction::DirectThunderstore {
                    namespace, name, ..
                }) = &dep.action
                else {
                    return dep.installed_version.clone();
                };
                let key = format!("ts:{namespace}-{name}").to_ascii_lowercase();
                view.list
                    .mods
                    .iter()
                    .find(|m| m.source.key().as_deref() == Some(key.as_str()))
                    .map(|installed| installed.version.clone().unwrap_or_default())
            });
        }
    }

    pub(super) fn install_detail_version(
        &mut self,
        row_idx: usize,
        entry: ModVersionEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() {
            return;
        }
        let (Some(game_id), Some(detail)) = (self.selected_game.clone(), &mut self.detail_page)
        else {
            return;
        };
        let card = detail.card.clone();
        self.downloading_card_id = Some(card.id.clone());
        detail.installing_version = Some(row_idx);
        cx.notify();

        let (card_t, entry_t) = (card.clone(), entry.clone());
        self.spawn_game_op(
            move |b, id| async move {
                b.install_store_mod_version(&id, &card_t, &entry_t, ModProgress::default())
                    .await
            },
            move |this, res, window, cx| {
                this.downloading_card_id = None;
                if let Some(d) = &mut this.detail_page {
                    d.installing_version = None;
                }
                this.handle_store_install_outcome(
                    res,
                    &game_id,
                    &card,
                    Some(entry.version),
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn render_detail_page(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(detail) = &self.detail_page else {
            return div().into_any_element();
        };
        let card = &detail.card;
        let loaded = match &detail.load {
            DetailLoad::Ready(d) => Some(d.as_ref()),
            _ => None,
        };
        let primary = cx.theme().primary;
        let (top_bar, header_card) = self.render_detail_header(card, loaded, window, cx);

        let gallery_count = loaded.map_or(0, |d| d.gallery_urls.len());
        let deps_count = loaded.map_or(0, |d| d.dependencies.len());
        let versions_count = loaded.map_or(0, |d| d.versions.len());
        let mod_config = card
            .installed_mod_id
            .as_ref()
            .and_then(|_| self.config_file_for_mod(&card.name).cloned());

        let (show_gallery, show_deps, show_config) =
            (gallery_count > 1, deps_count > 3, mod_config.is_some());
        let active_tab = match detail.tab {
            ModDetailTab::Gallery if !show_gallery => ModDetailTab::Overview,
            ModDetailTab::Dependencies if !show_deps => ModDetailTab::Overview,
            ModDetailTab::Configuration if !show_config => ModDetailTab::Overview,
            other => other,
        };

        let versions_label = if versions_count > 0 {
            t_args(
                "manage.mod_store.detail.tab.versions",
                &[("count", &versions_count.to_string())],
            )
        } else {
            t("manage.mod_store.detail.tab.versions_plain")
        };

        let mut tabs_data = vec![
            (
                "mod-detail-tab-overview",
                ModDetailTab::Overview,
                t("manage.mod_store.detail.tab.overview"),
            ),
            (
                "mod-detail-tab-versions",
                ModDetailTab::Versions,
                versions_label,
            ),
        ];
        if show_deps {
            tabs_data.push((
                "mod-detail-tab-deps",
                ModDetailTab::Dependencies,
                t_args(
                    "manage.mod_store.detail.tab.dependencies",
                    &[("count", &deps_count.to_string())],
                ),
            ));
        }
        if show_gallery {
            tabs_data.push((
                "mod-detail-tab-gallery",
                ModDetailTab::Gallery,
                t_args(
                    "manage.mod_store.detail.tab.gallery",
                    &[("count", &gallery_count.to_string())],
                ),
            ));
        }
        let mut tabs =
            segmented_track(cx)
                .id("mod-detail-tabs")
                .children(tabs_data.into_iter().map(|(id, target, label)| {
                    segmented_pill(id, active_tab == target, primary, cx)
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(d) = &mut this.detail_page {
                                d.tab = target;
                                cx.notify();
                            }
                        }))
                }));
        if let Some(cfg) = mod_config {
            tabs = tabs.child(
                segmented_pill(
                    "mod-detail-tab-config",
                    active_tab == ModDetailTab::Configuration,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.detail.tab.config"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Configuration;
                    }
                    this.open_config_file(cfg.path.clone(), cfg.label.clone(), w, cx);
                    cx.notify();
                })),
            );
        }

        let main_pane = self.render_detail_tab_body(detail, active_tab, window, cx);
        let side_pane = self.render_detail_sidebar(detail, cx);

        let win_rem = ui::window_rem_width(window);
        let chrome_rem = if win_rem >= 68.0 {
            4.25 + GAME_RAIL_WIDTH_REM + 4.5
        } else {
            4.5
        };
        let stack_columns = (win_rem - chrome_rem).max(16.0) < DETAIL_STACK_BELOW_REM;

        let body_grid: AnyElement = if stack_columns {
            v_flex()
                .w_full()
                .gap_3p5()
                .child(main_pane)
                .child(side_pane)
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .items_start()
                .gap_3p5()
                .child(div().flex_1().min_w_0().child(main_pane))
                .child(div().w(rems(17.5)).flex_shrink_0().child(side_pane))
                .into_any_element()
        };

        v_flex()
            .id("mod-detail-page-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .pb_6()
                    .pr_1()
                    .child(top_bar)
                    .child(header_card)
                    .child(h_flex().w_full().flex_shrink_0().child(tabs))
                    .child(body_grid),
            )
            .into_any_element()
    }
}
