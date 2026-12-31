//! Selected-game Hero Banner and Missing Loader Banner for `Stores > Mods`.

use irori_services_mods::ModsServiceExt as _;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::{GameInfo, Runner};
use irori_services_mods::ModStoreCard;
use irori_services_mods::format_compact_count;
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, muted_xs, row_between, scrim_overlay, tonal_secondary_btn};

use super::catalog::is_loader_card;
use super::{CatalogLoad, ModStoreSection, ui};

/// Max physical pixel width for the Hero backdrop so textures stay within 1024px atlas pages.
const HERO_ART_MAX_PX: u32 = 960;
/// Directional scrim end-stops keeping text/buttons legible while leaving center art clear.
pub(crate) const HERO_LEFT_SCRIM_STOP: f32 = 0.42;
pub(crate) const HERO_RIGHT_SCRIM_STOP: f32 = 0.34;

impl ModStoreSection {
    fn game_toggle(game: &GameInfo, compact_editor: bool, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .child(cap_btn(
                "mods-change-game",
                CapsuleBtnVariant::Ghost,
                Some(IconName::ChevronDown),
                if compact_editor {
                    game.title.clone().into()
                } else {
                    t("manage.mod_store.picker.game")
                },
                cx.listener(|this, _, window, cx| {
                    this.compact_picker = true;
                    window.focus(
                        &gpui_kit::Focusable::focus_handle(&this.game_filter_input, cx),
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn new_installed_offline_for_test(
        initial_game: Option<irori_core::GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_sub_view(initial_game, super::ModStoreSubView::Installed, window, cx)
    }

    pub(super) fn clear_catalog_images(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_catalog_images(window, cx);
        self.rail_images
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.clear_config_state();
    }

    pub(super) fn set_nexus_user_and_reload(
        &mut self,
        user: Option<irori_services_mods::StoreNexusUser>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nexus_user = user;
        self.load_catalog(1, false, window, cx);
        self.reload_detail_page(window, cx);
        cx.notify();
    }

    pub(super) fn selected_game_info(&self) -> Option<Arc<GameInfo>> {
        let id = self.selected_game.as_ref()?;
        self.games.iter().find(|g| g.id() == *id).cloned()
    }

    pub(super) fn load_recomp_hint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recomp_hint_gen = self.recomp_hint_gen.wrapping_add(1);
        let generation = self.recomp_hint_gen;
        let Some(id) = self.selected_game.clone() else {
            self.recomp_hint = None;
            return;
        };
        if id.runner != Runner::Recomp {
            self.recomp_hint = None;
            return;
        }
        let b = backend(cx).clone();
        let task = irori_ui::state::run_infallible(cx, async move { b.recomp_mod_hint(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let hint = task.await.flatten();
            if let Err(err) = this.update_in(cx, |this, _, cx| {
                if this.recomp_hint_gen != generation {
                    return;
                }
                this.recomp_hint = hint;
                cx.notify();
            }) {
                tracing::debug!(?err, "mod store dropped before recomp hint loaded");
            }
        })
        .detach();
    }

    pub(super) fn render_recomp_portable_banner(&self, cx: &App) -> Option<AnyElement> {
        let hint = self.recomp_hint.as_ref()?;
        crate::recomp::render_recomp_portable_banner("mod-store-recomp-portable-banner", hint, cx)
    }

    fn installed_loader_summary(&self) -> Option<(String, Option<String>)> {
        let view = self.mods_view.as_ref()?;
        if let Some(loader) = view.list.mods.iter().find(|m| {
            m.enabled && {
                let lower = m.name.to_ascii_lowercase();
                lower.contains("bepinexpack") || lower == "melonloader"
            }
        }) {
            return Some((loader.name.clone(), loader.version.clone()));
        }
        if let Some(ul) = &view.unity_loader {
            match ul.active {
                irori_services_mods::UnityModLoader::BepInEx if ul.bepinex_installed => {
                    return Some(("BepInEx".to_string(), None));
                }
                irori_services_mods::UnityModLoader::MelonLoader if ul.melonloader_installed => {
                    return Some(("MelonLoader".to_string(), None));
                }
                _ => {}
            }
        }
        view.script_extender
            .as_ref()
            .filter(|se| se.available)
            .map(|se| (se.name.to_string(), None))
    }

    fn missing_loader_card(&self) -> Option<ModStoreCard> {
        if self.installed_loader_summary().is_some() {
            return None;
        }
        let CatalogLoad::Ready(page) = &self.catalog else {
            return None;
        };
        page.cards
            .iter()
            .find(|c| is_loader_card(c) && c.installed_mod_id.is_none())
            .cloned()
    }

    fn launch_selected(&self, vanilla: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.spawn_game_ok(
            move |b, gid| async move {
                if vanilla {
                    b.launch_game_vanilla(&gid).await
                } else {
                    b.launch(&gid, None, Vec::new()).await
                }
            },
            |_, (), _, _| {},
            window,
            cx,
        );
    }

    fn render_profile_dropdown(&self, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let default_name = t("manage.mod_store.default_profile").to_string();
        let active_name = self
            .mods_view
            .as_ref()
            .and_then(|v| {
                let active_id = v.list.active_profile.as_deref()?;
                v.list
                    .profiles
                    .iter()
                    .find(|p| p.id == active_id)
                    .map(|p| p.name.clone())
            })
            .unwrap_or_else(|| default_name.clone());
        let label = t_args(
            "manage.mod_store.profile_prefix",
            &[("name", active_name.as_str())],
        );

        let profiles: Vec<(String, String, bool)> = self
            .mods_view
            .as_ref()
            .filter(|v| !v.list.profiles.is_empty())
            .map(|v| {
                v.list
                    .profiles
                    .iter()
                    .map(|p| {
                        (
                            p.id.clone(),
                            p.name.clone(),
                            v.list.active_profile.as_deref() == Some(p.id.as_str()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_else(|| vec![("default".to_string(), default_name, true)]);

        let sec = cx.entity().downgrade();
        tonal_secondary_btn("mod-hero-profile", IconName::Layers, label, 0.85, cx)
            .disabled(running)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (pid, name, active) in profiles.clone() {
                    let sec_click = sec.clone();
                    menu = menu.item(PopupMenuItem::new(name).checked(active).on_click(
                        move |_, w, cx| {
                            if !active {
                                let _ = sec_click
                                    .update(cx, |this, cx| this.switch_profile(pid.clone(), w, cx));
                            }
                        },
                    ));
                }
                let sec_new = sec.clone();
                let export = sec.clone();
                let import = sec.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new(t("manage.mod_store.new_profile"))
                            .icon(Icon::new(IconName::Plus))
                            .on_click(move |_, w, cx| {
                                let _ = sec_new.update(cx, |this, cx| {
                                    this.select_sub_view(super::ModStoreSubView::Installed, w, cx);
                                    this.show_new_profile = true;
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(t("manage.mod_store.export_profile"))
                            .icon(Icon::new(IconName::Copy))
                            .on_click(move |_, w, cx| {
                                if let Err(err) = export
                                    .update(cx, |this, cx| this.export_profile_clipboard(w, cx))
                                {
                                    tracing::debug!(
                                        ?err,
                                        "mod store closed during profile transfer"
                                    );
                                }
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t("manage.mod_store.import_profile"))
                            .icon(Icon::new(IconName::Download))
                            .on_click(move |_, w, cx| {
                                if let Err(err) = import
                                    .update(cx, |this, cx| this.import_profile_clipboard(w, cx))
                                {
                                    tracing::debug!(
                                        ?err,
                                        "mod store closed during profile transfer"
                                    );
                                }
                            }),
                    )
            })
            .into_any_element()
    }

    /// Wrap a header row in the selected game's banner frame (`hero_art()` /
    /// `wide_cover_art()` / `art_cover` backdrop + directional scrims), shared
    /// by the Mod Store hero and the Mod Detail header.
    pub(super) fn render_game_banner_shell(&self, content: AnyElement, cx: &mut App) -> Div {
        let backdrop = self.selected_game_info().and_then(|game| {
            game.hero_art()
                .or_else(|| game.wide_cover_art())
                .or_else(|| game.art_cover.as_deref().filter(|s| !s.is_empty()))
                .and_then(|u| art_img(u, HERO_ART_MAX_PX, false, cx))
        });
        let c = UiColors::of(cx);
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .when_some(backdrop, |box_el, img| {
                box_el.child(
                    div()
                        .debug_selector(|| "mod-hero-backdrop".into())
                        .absolute()
                        .inset_0()
                        .child(
                            img.size_full()
                                .rounded(cx.theme().radius_lg)
                                .opacity(0.68)
                                .object_fit(ObjectFit::Cover),
                        ),
                )
            })
            .child(scrim_overlay(
                90.,
                c.bg.opacity(0.84),
                c.bg.opacity(0.0),
                HERO_LEFT_SCRIM_STOP,
            ))
            .child(scrim_overlay(
                270.,
                c.bg.opacity(0.72),
                c.bg.opacity(0.0),
                HERO_RIGHT_SCRIM_STOP,
            ))
            .child(content)
    }

    pub(super) fn render_game_hero(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game = self.selected_game_info()?;
        let running = self.is_selected_running(cx);
        let hero_locked = running || self.is_bulk_running_for_selected();
        let active_mods = self
            .mods_view
            .as_ref()
            .map_or(0, |v| v.list.mods.iter().filter(|m| m.enabled).count());

        let cover_art = game
            .art_cover
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| game.art_square.as_deref().filter(|s| !s.is_empty()))
            .and_then(|u| art_img(u, physical_width(rems(4.2), window), false, cx));
        let c = UiColors::of(cx);

        let mut meta_parts: Vec<String> = Vec::new();
        if let Some(ver) = game
            .version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            meta_parts.push(ver.to_string());
        }
        let active_badge = self.mods_view.as_ref().map(|_| {
            ui::tonal_badge(
                t_args(
                    "manage.mod_store.active_count",
                    &[("count", &active_mods.to_string())],
                ),
                if active_mods > 0 { c.success } else { c.muted },
                Some(IconName::Puzzle),
                cx,
            )
        });
        if let CatalogLoad::Ready(page) = &self.catalog
            && !super::collections::is_collections_view(self)
            && (page.total > 0 || !page.cards.is_empty())
        {
            let formatted = format_compact_count(page.total.max(page.cards.len()) as u64);
            meta_parts.push(
                t_args(
                    "manage.mod_store.available_count",
                    &[("count", formatted.as_str())],
                )
                .to_string(),
            );
        }

        let loader_badge = self.installed_loader_summary().map(|(name, ver)| {
            let text = match ver.as_deref().filter(|v| !v.is_empty()) {
                Some(v) => t_args(
                    "manage.mod_store.loader_ready",
                    &[("name", name.as_str()), ("version", v)],
                ),
                None => t_args(
                    "manage.mod_store.loader_ready_plain",
                    &[("name", name.as_str())],
                ),
            };
            ui::tonal_badge(text, c.success, Some(IconName::Zap), cx)
        });
        let recomp_loader_badge = self.recomp_hint.as_ref().map(|hint| {
            crate::recomp::render_recomp_loader_pill("mod-store-recomp-loader-pill", hint, cx)
        });

        let right_actions: AnyElement = if !game.is_installed {
            ui::neutral_badge(t("manage.mod_store.not_installed"), None, false, cx)
                .into_any_element()
        } else {
            let vanilla_variant = ButtonCustomVariant::new(cx)
                .color(c.bg.opacity(0.55))
                .foreground(c.fg)
                .hover(c.bg.opacity(0.75))
                .active(c.bg.opacity(0.9));
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(self.render_profile_dropdown(hero_locked, cx))
                .child(CapsuleBtn {
                    disabled: hero_locked,
                    ..cap_btn(
                        "mod-hero-play-modded",
                        CapsuleBtnVariant::Primary,
                        Some(IconName::Play),
                        t("manage.mod_store.play_modded"),
                        cx.listener(|this, _, w, cx| this.launch_selected(false, w, cx)),
                    )
                })
                .child(
                    Button::new("mod-hero-play-vanilla")
                        .small()
                        .custom(vanilla_variant)
                        .border_1()
                        .border_color(c.fg.opacity(0.35))
                        .rounded_full()
                        .disabled(hero_locked)
                        .label(t("manage.mod_store.play_vanilla"))
                        .on_click(cx.listener(|this, _, w, cx| this.launch_selected(true, w, cx))),
                )
                .into_any_element()
        };

        let short = self.sub_view == super::ModStoreSubView::Config
            || self.editor.side
            || irori_ui::style::visible_size(window).height < window.rem_size() * 41.;
        let compact_editor = self.sub_view == super::ModStoreSubView::Config
            && irori_ui::style::visible_size(window).height < window.rem_size() * 41.;
        let inner = row_between()
            .relative()
            .min_h(rems(if compact_editor {
                2.3
            } else if short {
                3.5
            } else {
                7.25
            }))
            .flex_wrap()
            .gap_3()
            .px_5()
            .py_4()
            .when(short, |e| e.py_1().px_2().gap_1())
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(16.))
                    .items_center()
                    .gap_3p5()
                    .when(!short, |r| {
                        r.child(ui::sized_art_frame(
                            cover_art,
                            rems(4.2),
                            rems(5.6),
                            IconName::Gamepad2,
                            Size::Small,
                            cx,
                        ))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(Self::game_toggle(&game, compact_editor, cx))
                            .when(!compact_editor, |title| {
                                title
                                    .child(
                                        div()
                                            .text_xl()
                                            .when(short, |e| e.text_sm())
                                            .font_bold()
                                            .text_color(c.fg)
                                            .line_clamp(2)
                                            .overflow_hidden()
                                            .child(SharedString::from(game.title.clone())),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .children(active_badge)
                                            .when(!meta_parts.is_empty(), |row| {
                                                row.child(
                                                    muted_xs(meta_parts.join(" · "), cx)
                                                        .text_color(c.fg),
                                                )
                                            })
                                            .children(loader_badge)
                                            .children(recomp_loader_badge),
                                    )
                            }),
                    ),
            )
            .child(right_actions)
            .into_any_element();

        Some(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .gap_2()
                .child(self.render_game_banner_shell(inner, cx))
                .child(self.game_navigation(game.is_installed, hero_locked, cx))
                .into_any_element(),
        )
    }

    fn game_navigation(
        &self,
        installed: bool,
        hero_locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let explore = self.sub_view == super::ModStoreSubView::Catalog
            && !super::collections::is_collections_view(self);
        row_between()
            .flex_wrap()
            .gap_2()
            .pb_2()
            .border_b_1()
            .border_color(c.hairline)
            .child(self.game_tabs(cx))
            .when(explore && installed, |row| {
                row.child(CapsuleBtn {
                    disabled: hero_locked || self.bulk.is_some(),
                    ..cap_btn(
                        "mods-catalog-local",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::Plus),
                        t("manage.mod_store.install_from_file"),
                        cx.listener(|s, _, w, cx| s.install_from_local_file(w, cx)),
                    )
                })
            })
            .into_any_element()
    }

    pub(super) fn render_missing_loader_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.selected_game_info().is_some_and(|g| g.is_installed) {
            return None;
        }
        let loader_card = self.missing_loader_card()?;
        let running = self.is_selected_running(cx);
        let busy = self.downloading_card_id.is_some() || self.bulk.is_some();
        let is_downloading = self.downloading_card_id.as_deref() == Some(loader_card.id.as_str());
        let name = loader_card.name.clone();
        let install_btn = CapsuleBtn {
            loading: is_downloading,
            disabled: running || busy,
            ..cap_btn(
                "mod-hero-install-loader",
                CapsuleBtnVariant::Outline,
                Some(IconName::Download),
                t_args(
                    "manage.mod_store.install_loader",
                    &[("name", name.as_str())],
                ),
                cx.listener(move |this, _, w, cx| this.download_card(loader_card.clone(), w, cx)),
            )
        }
        .into_any_element();

        Some(ui::status_banner(
            "mod-store-missing-loader",
            IconName::TriangleAlert,
            cx.theme().warning,
            t_args(
                "manage.mod_store.loader_missing",
                &[("name", name.as_str())],
            ),
            Some(install_btn),
            cx,
        ))
    }

    #[cfg(test)]
    pub(crate) fn detail_scrolled_for_test(&self) -> bool {
        self.detail_page
            .as_ref()
            .is_some_and(|d| d.scroll.offset().y < gpui_kit::px(0.))
    }

    #[cfg(test)]
    pub(crate) fn recomp_hint_for_test(&self) -> Option<&irori_services_mods::RecompModHint> {
        self.recomp_hint.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn has_mods_view_for_test(&self) -> bool {
        self.mods_view.is_some()
    }

    #[cfg(test)]
    pub(crate) fn game_ids_for_test(&self) -> Vec<irori_core::GameId> {
        self.games.iter().map(|g| g.id()).collect()
    }

    #[cfg(test)]
    pub(crate) fn select_game_offline_for_test(
        &mut self,
        id: irori_core::GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sub_view = super::ModStoreSubView::Installed;
        self.select_game(id, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn seed_detail_for_test(&mut self, game: Arc<GameInfo>, card: ModStoreCard) {
        let id = game.id();
        self.games = vec![game];
        self.selected_game = Some(id);
        self.detail_page = Some(super::detail_page::ModDetailState {
            card,
            load: super::detail_page::DetailLoad::Loading,
            tab: super::detail_page::ModDetailTab::Overview,
            gallery_idx: 0,
            technical_open: false,
            scroll: gpui_kit::ScrollHandle::new(),
            generation: self.detail_gen,
            installing_version: None,
        });
    }

    #[cfg(test)]
    pub(crate) fn seed_catalog_for_test(
        &mut self,
        game: Arc<GameInfo>,
        page: irori_services_mods::ModStoreSearchPage,
        cx: &mut Context<Self>,
    ) {
        let id = game.id();
        self.catalog_gen = self.catalog_gen.wrapping_add(1);
        self.games = vec![game];
        self.rebuild_rail_games();
        self.selected_game = Some(id);
        self.detail_page = None;
        self.sub_view = super::ModStoreSubView::Catalog;
        self.selected_category = None;
        self.selection.end();
        self.catalog = CatalogLoad::Ready(page);
        self.rebuild_catalog_cache();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn seed_installed_for_test(
        &mut self,
        game: Arc<GameInfo>,
        view: irori_services_mods::ModsView,
        cx: &mut Context<Self>,
    ) {
        let id = game.id();
        self.installed_gen = self.installed_gen.wrapping_add(1);
        self.games = vec![game];
        self.rebuild_rail_games();
        self.selected_game = Some(id);
        self.detail_page = None;
        self.sub_view = super::ModStoreSubView::Installed;
        self.mods_view = Some(view);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn select_category_for_test(
        &mut self,
        category: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.selected_category = category;
        self.rebuild_filtered_cards();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_view_mode_for_test(
        &mut self,
        mode: super::CatalogViewMode,
        cx: &mut Context<Self>,
    ) {
        self.view_mode = mode;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn view_mode_for_test(&self) -> super::CatalogViewMode {
        self.view_mode
    }

    #[cfg(test)]
    pub(crate) fn categories_for_test(&self) -> Vec<String> {
        (*self.cached_catalog_categories).clone()
    }

    #[cfg(test)]
    pub(crate) fn filtered_card_count_for_test(&self) -> usize {
        self.cached_filtered_cards.len()
    }

    #[cfg(test)]
    pub(crate) fn set_nexus_user_for_test(
        &mut self,
        user: Option<irori_services_mods::StoreNexusUser>,
        cx: &mut Context<Self>,
    ) {
        self.nexus_user = user;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn open_nexus_connect_for_test(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_nexus_connect_dialog(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn open_dep_remove_for_test(
        &self,
        mod_id: String,
        mod_name: String,
        deps: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        super::installed::open_dep_remove_for_test(
            cx.entity().downgrade(),
            self.selected_game.clone(),
            mod_id,
            mod_name,
            deps,
            window,
            cx,
        );
    }
}
