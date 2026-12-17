//! Dedicated inline Mod Detail page inside `Stores > Mods`.
//!
//! Opens immediately with `StoreModCard` metadata and progressively hydrates
//! full README/description (`irori_ui::rich_text`), gallery carousel, versions
//! & files, dependencies crossed against installed mods, and embedded config
//! editing. Pressing `Esc` or clicking back returns to the catalog preserving
//! scroll position and filters.

mod body;
mod sidebar;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_services::{
    ModProgress, ModStoreAction, ModStoreCard, ModStoreDetail, ModVersionEntry,
    StoreInstallOutcome, format_compact_count,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, run};

use crate::common::{notify_success, segmented_pill, segmented_track};

use super::game_rail::GAME_RAIL_WIDTH_REM;
use super::{ModStoreSection, fomod, nexus_window, ui};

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
        let Some(game_id) = self.selected_game.clone() else {
            return;
        };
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
        self.fetch_detail_page(game_id, card, generation, window, cx);
    }

    pub(super) fn reload_detail_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game_id) = self.selected_game.clone() else {
            return;
        };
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
        self.fetch_detail_page(game_id, card, generation, window, cx);
    }

    fn fetch_detail_page(
        &mut self,
        game_id: irori_core::GameId,
        card: ModStoreCard,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx).clone();
        let task = run(cx, async move { b.mod_store_detail(&game_id, &card).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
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
            });
        })
        .detach();
    }

    pub(super) fn close_detail_page(&mut self, cx: &mut Context<Self>) {
        if self.detail_page.is_some() {
            self.detail_page = None;
            cx.notify();
        }
    }

    pub(super) fn sync_detail_installed_state(&mut self) {
        let Some(detail) = &mut self.detail_page else {
            return;
        };
        let Some(view) = &self.mods_view else {
            detail.card.installed_mod_id = None;
            detail.card.installed_version = None;
            detail.card.has_update = false;
            if let DetailLoad::Ready(loaded) = &mut detail.load {
                for dep in &mut loaded.dependencies {
                    dep.installed_version = None;
                }
            }
            return;
        };
        let src = super::catalog::store_mod_source(&detail.card.action);
        let found = view.list.find_source(&src);
        detail.card.installed_mod_id = found.map(|m| m.id.clone());
        detail.card.installed_version = found.and_then(|m| m.version.clone());
        if found.is_none() {
            detail.card.has_update = false;
        } else if let (Some(ins_ver), Some(latest)) = (
            detail.card.installed_version.as_deref(),
            detail.card.version.as_deref(),
        ) {
            detail.card.has_update = !latest.is_empty() && ins_ver != latest;
        }
        // Keep dependency installed states in sync while preserving dep.action
        // so uninstalling a dependency restores its Install button.
        if let DetailLoad::Ready(loaded) = &mut detail.load {
            for dep in &mut loaded.dependencies {
                if let Some(ModStoreAction::DirectThunderstore {
                    namespace, name, ..
                }) = &dep.action
                {
                    let key = format!("ts:{namespace}-{name}").to_ascii_lowercase();
                    dep.installed_version = view
                        .list
                        .mods
                        .iter()
                        .find(|m| m.source.key().as_deref() == Some(key.as_str()))
                        .map(|installed| installed.version.clone().unwrap_or_default());
                }
            }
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

        let b = backend(cx).clone();
        let progress = ModProgress::default();
        let card_for_task = card.clone();
        let id_for_task = game_id.clone();
        let entry_for_task = entry.clone();
        let task = run(cx, async move {
            b.install_store_mod_version(&id_for_task, &card_for_task, &entry_for_task, progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloading_card_id = None;
                if let Some(d) = &mut this.detail_page {
                    d.installing_version = None;
                }
                let same_game = this.selected_game.as_ref() == Some(&game_id);
                match res {
                    Ok(StoreInstallOutcome::Installed { names }) => {
                        let summary = if names.len() <= 1 {
                            t_args(
                                "manage.mod_store.installed_one",
                                &[(
                                    "name",
                                    names.first().map(String::as_str).unwrap_or(&card.name),
                                )],
                            )
                        } else {
                            t_args(
                                "manage.mod_store.installed_many",
                                &[
                                    ("name", card.name.as_str()),
                                    ("count", &(names.len() - 1).to_string()),
                                ],
                            )
                        };
                        notify_success(summary, window, cx);
                        if same_game {
                            this.load_installed(window, cx);
                        }
                    }
                    Ok(StoreInstallOutcome::WaitingForNxm { url, mod_name }) => {
                        let opened =
                            if let ModStoreAction::NexusBrowser { domain, mod_id, .. } =
                                &card.action
                            {
                                let job = nexus_window::PendingNexusJob {
                                    game_id: game_id.clone(),
                                    domain: domain.clone(),
                                    mod_id: *mod_id,
                                    mod_name: card.name.clone(),
                                    version: Some(entry.version.clone()),
                                    author: (!card.author.is_empty()).then(|| card.author.clone()),
                                    summary: (!card.summary.is_empty())
                                        .then(|| card.summary.clone()),
                                };
                                nexus_window::open_nexus_mod_window(
                                    job,
                                    url.clone(),
                                    cx.entity().downgrade(),
                                    window,
                                    cx,
                                )
                            } else {
                                false
                            };
                        if !opened && let Some(valid) = irori_ui::web_url(&url) {
                            cx.open_url(&valid);
                        }
                        if same_game {
                            this.waiting_nxm = Some((mod_name, url));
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
            });
        })
        .detach();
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
        let icon_art = card
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(4.5), window).min(256), false, cx));

        let (
            primary,
            fg,
            muted,
            muted_bg,
            radius,
            secondary,
            secondary_hover,
            secondary_active,
            success,
            info,
            mono,
        ) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.secondary,
                theme.secondary_hover,
                theme.secondary_active,
                theme.success,
                theme.info,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = hairline_color(cx);
        let running = self.is_selected_running(cx);
        let game_installed = self.selected_game_info().is_some_and(|g| g.is_installed);
        let any_busy = self.downloading_card_id.is_some();
        let is_downloading = self.downloading_card_id.as_deref() == Some(card.id.as_str());
        let is_free_nexus = matches!(card.action, ModStoreAction::NexusBrowser { .. });

        let game_title = self
            .selected_game_title()
            .unwrap_or_else(|| t("manage.mod_store.tab.catalog"));
        let top_bar = h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                Button::new("mod-detail-back")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::ArrowLeft)
                    .label(game_title)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_detail_page(cx);
                    })),
            )
            .child(div().text_xs().text_color(muted).child("/"))
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(fg)
                    .truncate()
                    .child(SharedString::from(card.name.clone())),
            );

        let categories = loaded
            .map(|d| d.categories.as_slice())
            .filter(|c| !c.is_empty())
            .unwrap_or(card.categories.as_slice());
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", card.author.as_str())],
        );

        let primary_cta: AnyElement = if let Some(ins_ver) = card.installed_version.as_deref() {
            if card.has_update
                && let Some(latest) = card.version.as_deref()
            {
                let c = card.clone();
                Button::new("mod-detail-update")
                    .primary()
                    .small()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .loading(is_downloading)
                    .disabled(!game_installed || running || any_busy)
                    .label(t_args(
                        "manage.mod_store.detail.update_range",
                        &[("from", ins_ver), ("to", latest)],
                    ))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.download_card(c.clone(), w, cx);
                    }))
                    .into_any_element()
            } else {
                let badge_label = if ins_ver.is_empty() {
                    t("manage.mod_store.installed_badge")
                } else {
                    t_args(
                        "manage.mod_store.detail.installed_version",
                        &[("version", ins_ver)],
                    )
                };
                ui::tonal_badge(badge_label, success, Some(IconName::Check), cx).into_any_element()
            }
        } else if card.installed_mod_id.is_some() {
            ui::tonal_badge(
                t("manage.mod_store.installed_badge"),
                success,
                Some(IconName::Check),
                cx,
            )
            .into_any_element()
        } else {
            let c = card.clone();
            Button::new("mod-detail-install")
                .primary()
                .small()
                .rounded_full()
                .icon(IconName::Download)
                .loading(is_downloading)
                .disabled(!game_installed || running || any_busy)
                .label(if is_free_nexus {
                    t("manage.mod_store.get_on_nexus")
                } else {
                    t("manage.mod_store.install")
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.download_card(c.clone(), w, cx);
                }))
                .into_any_element()
        };

        let open_folder_btn = card.installed_mod_id.clone().map(|mid| {
            let gid = self.selected_game.clone();
            let variant = ButtonCustomVariant::new(cx)
                .color(secondary.opacity(0.85))
                .foreground(fg)
                .hover(secondary_hover)
                .active(secondary_active);
            Button::new("mod-detail-open-folder")
                .small()
                .custom(variant)
                .border_1()
                .border_color(hairline)
                .rounded_full()
                .icon(IconName::FolderOpen)
                .label(t("manage.mod_store.config.open_folder"))
                .on_click(move |_, w, cx| {
                    if let Some(game_id) = &gid {
                        match backend(cx).mod_folder_path(game_id, &mid) {
                            Ok(path) => cx.open_with_system(&path),
                            Err(e) => ui::push_error_toast(&e, w, cx),
                        }
                    }
                })
                .into_any_element()
        });

        let size_text = loaded
            .and_then(|d| d.size_bytes)
            .map(irori_core::util::format_bytes);

        let header_inner = h_flex()
            .relative()
            .w_full()
            .min_h(rems(7.25))
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .px_5()
            .py_4()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3p5()
                    .child(
                        div()
                            .w(rems(4.25))
                            .h(rems(4.25))
                            .flex_shrink_0()
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .border_1()
                            .border_color(hairline)
                            .child(match icon_art {
                                Some(img) => img
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(muted)
                                    .child(Icon::new(IconName::Puzzle).large())
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(fg)
                                    .truncate()
                                    .child(SharedString::from(card.name.clone())),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!card.author.is_empty(), |r| {
                                        r.child(div().text_xs().text_color(muted).child(by_author))
                                    })
                                    .child(ui::tonal_badge(card.provider.label(), info, None, cx))
                                    .children(categories.iter().take(4).map(|cat| {
                                        ui::neutral_badge(cat.clone(), None, false, cx)
                                    })),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_3()
                                    .text_xs()
                                    .font_family(mono)
                                    .text_color(muted)
                                    .when(card.downloads > 0, |r| {
                                        r.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Icon::new(IconName::Download)
                                                        .xsmall()
                                                        .flex_shrink_0(),
                                                )
                                                .child(format_compact_count(card.downloads)),
                                        )
                                    })
                                    .when(card.likes > 0, |r| {
                                        r.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Icon::new(IconName::Heart)
                                                        .xsmall()
                                                        .flex_shrink_0(),
                                                )
                                                .child(format_compact_count(card.likes)),
                                        )
                                    })
                                    .when_some(card.version.clone(), |r, v| r.child(v))
                                    .when_some(size_text, |r, sz| r.child(sz)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(primary_cta)
                    .children(open_folder_btn),
            )
            .into_any_element();
        let header_card = self
            .render_game_banner_shell(header_inner, cx)
            .debug_selector(|| "mod-detail-header".into());

        let gallery_count = loaded.map_or(0, |d| d.gallery_urls.len());
        let deps_count = loaded.map_or(0, |d| d.dependencies.len());
        let versions_count = loaded.map_or(0, |d| d.versions.len());
        let mod_config = card
            .installed_mod_id
            .as_ref()
            .and_then(|_| self.config_file_for_mod(&card.name).cloned());

        let show_gallery_tab = gallery_count > 1;
        let show_deps_tab = deps_count > 3;
        let show_config_tab = mod_config.is_some();

        let active_tab = match detail.tab {
            ModDetailTab::Gallery if !show_gallery_tab => ModDetailTab::Overview,
            ModDetailTab::Dependencies if !show_deps_tab => ModDetailTab::Overview,
            ModDetailTab::Configuration if !show_config_tab => ModDetailTab::Overview,
            other => other,
        };

        let versions_tab_label = if versions_count > 0 {
            t_args(
                "manage.mod_store.detail.tab.versions",
                &[("count", &versions_count.to_string())],
            )
        } else {
            t("manage.mod_store.detail.tab.versions_plain")
        };

        let mut tabs = segmented_track(cx)
            .id("mod-detail-tabs")
            .child(
                segmented_pill(
                    "mod-detail-tab-overview",
                    active_tab == ModDetailTab::Overview,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.detail.tab.overview"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Overview;
                        cx.notify();
                    }
                })),
            )
            .child(
                segmented_pill(
                    "mod-detail-tab-versions",
                    active_tab == ModDetailTab::Versions,
                    primary,
                    cx,
                )
                .child(versions_tab_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Versions;
                        cx.notify();
                    }
                })),
            );

        if show_deps_tab {
            tabs = tabs.child(
                segmented_pill(
                    "mod-detail-tab-deps",
                    active_tab == ModDetailTab::Dependencies,
                    primary,
                    cx,
                )
                .child(t_args(
                    "manage.mod_store.detail.tab.dependencies",
                    &[("count", &deps_count.to_string())],
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Dependencies;
                        cx.notify();
                    }
                })),
            );
        }
        if show_gallery_tab {
            tabs = tabs.child(
                segmented_pill(
                    "mod-detail-tab-gallery",
                    active_tab == ModDetailTab::Gallery,
                    primary,
                    cx,
                )
                .child(t_args(
                    "manage.mod_store.detail.tab.gallery",
                    &[("count", &gallery_count.to_string())],
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = &mut this.detail_page {
                        d.tab = ModDetailTab::Gallery;
                        cx.notify();
                    }
                })),
            );
        }
        if let Some(cfg) = mod_config.clone() {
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

        let rem_px: f32 = window.rem_size().into();
        let vis_w_px: f32 = irori_ui::style::visible_size(window).width.into();
        let win_rem = vis_w_px / rem_px.max(1.0);
        let chrome_rem = if win_rem >= 68.0 {
            4.25 + GAME_RAIL_WIDTH_REM + 4.5
        } else {
            4.5
        };
        let avail_rem = (win_rem - chrome_rem).max(16.0);
        let stack_columns = avail_rem < DETAIL_STACK_BELOW_REM;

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
