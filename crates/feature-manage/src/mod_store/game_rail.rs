//! Left Game Rail and Row 1 hub controls for `Stores > Mods`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems, uniform_list,
};
use irori_core::GameInfo;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{capsule_input, segmented_pill, segmented_track};

use super::{CatalogLoad, ModStoreSection, ModStoreSubView, ui};

/// Width (in rem) reserved for the Left Game Rail in `Stores > Mods`.
pub(super) const GAME_RAIL_WIDTH_REM: f32 = 16.5;

impl ModStoreSection {
    /// Trailing Row 1 hub controls (`Catalog | My mods | Config editor | [Workshop]`
    /// plus `Nexus` connection pill).
    pub(crate) fn render_hub_actions(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let this = entity.read(cx);
        let c = UiColors::of(cx);
        let installed_count = this.mods_view.as_ref().map_or(0, |v| v.list.mods.len());
        let show_workshop = this
            .selected_game
            .as_ref()
            .is_some_and(|id| backend(cx).supports_steam_workshop(id, false));
        let effective_view = if this.sub_view == ModStoreSubView::Workshop && !show_workshop {
            ModStoreSubView::Catalog
        } else {
            this.sub_view
        };
        let nexus_connected = this.nexus_user.is_some();
        let nexus_label = match &this.nexus_user {
            Some(u) => t_args("manage.mod_store.nexus.badge", &[("user", u.name.as_str())]),
            None => t("manage.mod_store.nexus.connect_short"),
        };

        let mut tabs = vec![
            (
                "mod-store-sub-tab-catalog",
                ModStoreSubView::Catalog,
                IconName::Store,
                t("manage.mod_store.tab.catalog"),
            ),
            (
                "mod-store-sub-tab-installed",
                ModStoreSubView::Installed,
                IconName::Layers,
                t_args(
                    "manage.mod_store.tab.installed",
                    &[("count", &installed_count.to_string())],
                ),
            ),
            (
                "mod-store-sub-tab-config",
                ModStoreSubView::Config,
                IconName::SlidersHorizontal,
                t("manage.mod_store.tab.config"),
            ),
        ];
        if show_workshop {
            tabs.push((
                "mod-store-sub-tab-workshop",
                ModStoreSubView::Workshop,
                IconName::Puzzle,
                t("manage.mod_store.tab.workshop"),
            ));
        }

        let track = segmented_track(cx)
            .id("mod-store-sub-tabs")
            .children(tabs.into_iter().map(|(id, target, icon, label)| {
                let weak = entity.downgrade();
                segmented_pill(id, effective_view == target, c.primary, cx)
                    .child(Icon::new(icon).xsmall())
                    .child(label)
                    .on_click(move |_, w, cx| {
                        let _ = weak.update(cx, |this, cx| this.select_sub_view(target, w, cx));
                    })
            }));

        let weak_nexus = entity.downgrade();
        let nexus_btn = Button::new("mod-store-connect-nexus")
            .small()
            .outline()
            .border_1()
            .border_color(hairline_strong(cx))
            .rounded_full()
            .icon(if nexus_connected {
                Icon::new(IconName::CircleCheck)
                    .xsmall()
                    .text_color(c.success)
            } else {
                Icon::new(IconName::Link).xsmall()
            })
            .label(nexus_label)
            .on_click(move |_, w, cx| {
                let _ = weak_nexus.update(cx, |this, cx| this.open_nexus_connect_dialog(w, cx));
            });

        vec![track.into_any_element(), nexus_btn.into_any_element()]
    }

    pub(super) fn clear_config_state(&mut self) {
        self.configs_gen = self.configs_gen.wrapping_add(1);
        self.config_files.clear();
        self.selected_config = None;
        self.config_doc = None;
        self.config_raw_dirty = false;
        self.config_entry_inputs.clear();
        self.config_entry_subs.clear();
    }

    /// Count installed mods per game off the UI thread so scanning large
    /// libraries never blocks rendering.
    pub(super) fn sync_game_mod_counts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mod_counts_gen = self.mod_counts_gen.wrapping_add(1);
        let generation = self.mod_counts_gen;
        let (games, b) = (self.games.clone(), backend(cx).clone());
        let worker = b.clone();
        let task = run(cx, async move {
            b.spawn_blocking(move || worker.installed_mod_counts(&games))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(counts) = task.await {
                let _ = this.update_in(cx, |this, w, cx| {
                    if this.mod_counts_gen != generation {
                        return;
                    }
                    this.game_mod_counts = counts;
                    this.rebuild_rail_games();
                    if !this.user_picked_game
                        && let Some((top_game, top_count)) = this.sorted_rail_games.first()
                        && *top_count > 0
                        && this.selected_game.as_ref() != Some(&top_game.id())
                    {
                        this.select_game_internal(top_game.id(), false, w, cx);
                        return;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Switch Mods sub-views while flushing GPU images and heavy outgoing payloads.
    pub(super) fn select_sub_view(
        &mut self,
        target: ModStoreSubView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_detail = self.detail_page.take().is_some();
        if self.sub_view == target {
            if had_detail {
                cx.notify();
            }
            return;
        }
        let prev = std::mem::replace(&mut self.sub_view, target);
        match prev {
            ModStoreSubView::Config => self.clear_config_state(),
            ModStoreSubView::Workshop => {
                self.workshop.update(cx, |w, cx| w.clear_cache(cx));
                self.clear_catalog_images(window, cx);
            }
            ModStoreSubView::Catalog => self.clear_catalog_images(window, cx),
            ModStoreSubView::Installed => {}
        }
        irori_ui::rich_text::clear_caches();
        irori_core::util::release_freed_memory();
        match target {
            ModStoreSubView::Catalog
                if matches!(self.catalog, CatalogLoad::Idle) && self.selected_game.is_some() =>
            {
                self.load_catalog(1, false, window, cx);
            }
            ModStoreSubView::Installed => {
                self.load_installed(window, cx);
                if self.config_files.is_empty() {
                    self.load_configs(window, cx);
                }
            }
            ModStoreSubView::Config => self.load_configs(window, cx),
            ModStoreSubView::Workshop => {
                self.workshop
                    .update(cx, |ws, cx| ws.ensure_loaded(window, cx));
            }
            ModStoreSubView::Catalog => {}
        }
        cx.notify();
    }

    /// Rebuild the cached modded-first, A-Z sorted rail list once per input change.
    pub(super) fn rebuild_rail_games(&mut self) {
        let q = self.game_filter.trim().to_lowercase();
        let mut keyed: Vec<(Arc<GameInfo>, usize, String)> = self
            .games
            .iter()
            .filter_map(|g| {
                let lower = g.title.to_lowercase();
                if !q.is_empty() && !lower.contains(&q) {
                    return None;
                }
                let count = self.game_mod_counts.get(&g.id()).copied().unwrap_or(0);
                Some((Arc::clone(g), count, lower))
            })
            .collect();
        irori_core::util::sort_by(&mut keyed, |(a, ca, la), (b, cb, lb)| {
            cb.cmp(ca)
                .then_with(|| b.is_installed.cmp(&a.is_installed))
                .then_with(|| la.cmp(lb))
        });
        self.sorted_rail_games = Rc::new(keyed.into_iter().map(|(g, c, _)| (g, c)).collect());
    }

    /// Compact Left Game Rail showing the scope selector, quick search, and
    /// scrollable modded-first game list (hiding `0` count badges).
    pub(super) fn render_game_rail(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let (radius_lg, radius, mono) = {
            let t = cx.theme();
            (t.radius_lg, t.radius, t.mono_font_family.clone())
        };
        let hover = hover_wash(cx);
        let active_fg = legible(c.primary, &[c.secondary, c.bg], TEXT_CONTRAST, cx);

        let scope_toggle = self.render_scope_toggle(cx);
        let filter_box = capsule_input(
            &self.game_filter_input,
            Some(ui::search_icon(cx)),
            true,
            true,
            window,
            cx,
        );

        let thumb_w = physical_width(rems(2.0), window);
        let rows = Rc::clone(&self.sorted_rail_games);
        let list = uniform_list(
            "mod-store-rail-list",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|ix| {
                        let (game, mod_count) = rows.get(ix)?;
                        let gid = game.id();
                        let selected = this.selected_game.as_ref() == Some(&gid);
                        let cover = game
                            .art_cover
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .or_else(|| game.art_square.as_deref().filter(|s| !s.is_empty()))
                            .and_then(|url| art_img(url, thumb_w, false, cx));
                        let mod_count = *mod_count;
                        let update_count = this.game_update_counts.get(&gid).copied().unwrap_or(0);
                        let sub_mods = match mod_count {
                            0 => None,
                            1 => Some(t("manage.mod_store.rail.mods_one")),
                            n => Some(t_args(
                                "manage.mod_store.rail.mods_other",
                                &[("count", &n.to_string())],
                            )),
                        };
                        let sub_updates = match update_count {
                            0 => None,
                            1 => Some(t("manage.mod_store.rail.updates_one")),
                            n => Some(t_args(
                                "manage.mod_store.rail.updates_other",
                                &[("count", &n.to_string())],
                            )),
                        };
                        let version_sub = (update_count == 0)
                            .then(|| {
                                game.version
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|v| !v.is_empty())
                                    .map(str::to_string)
                            })
                            .flatten();
                        let has_sub =
                            sub_mods.is_some() || sub_updates.is_some() || version_sub.is_some();

                        Some(
                            div()
                                .w_full()
                                .h(rems(3.45))
                                .px_2()
                                .py_0p5()
                                .child(
                                    h_flex()
                                        .id(ElementId::Name(format!("mod-rail-game-{ix}").into()))
                                        .keyboard_focusable(cx)
                                        .size_full()
                                        .items_center()
                                        .gap_2()
                                        .px_2()
                                        .rounded(radius)
                                        .border_1()
                                        .cursor_pointer()
                                        .when(selected, |el| {
                                            el.bg(c.primary.opacity(0.14))
                                                .border_color(c.primary.opacity(0.55))
                                        })
                                        .when(!selected, |el| {
                                            el.border_color(gpui_kit::transparent_black())
                                                .hover(move |s| s.bg(hover))
                                        })
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.select_game(gid.clone(), w, cx);
                                        }))
                                        .child(
                                            ui::sized_art_frame(
                                                cover,
                                                rems(1.8),
                                                rems(2.35),
                                                IconName::Gamepad2,
                                                Size::XSmall,
                                                cx,
                                            )
                                            .rounded(rems(0.28)),
                                        )
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .when(selected, |el| {
                                                            el.font_semibold().text_color(active_fg)
                                                        })
                                                        .when(!selected, |el| {
                                                            el.font_medium().text_color(c.fg)
                                                        })
                                                        .truncate()
                                                        .child(SharedString::from(
                                                            game.title.clone(),
                                                        )),
                                                )
                                                .when(has_sub, |col| {
                                                    let trunc = |s: SharedString| {
                                                        div().min_w_0().truncate().child(s)
                                                    };
                                                    col.child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(c.muted)
                                                            .when_some(sub_mods, |r, s| {
                                                                r.child(trunc(s))
                                                            })
                                                            .when_some(sub_updates, |r, u| {
                                                                r.child(
                                                                    trunc(u)
                                                                        .font_semibold()
                                                                        .text_color(c.warn_fg),
                                                                )
                                                            })
                                                            .when_some(version_sub, |r, v| {
                                                                r.child(trunc(v.into()))
                                                            }),
                                                    )
                                                }),
                                        )
                                        .when(mod_count > 0, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(c.primary.opacity(if selected {
                                                        0.22
                                                    } else {
                                                        0.14
                                                    }))
                                                    .font_family(mono.clone())
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(active_fg)
                                                    .child(mod_count.to_string()),
                                            )
                                        }),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            }),
        )
        .size_full()
        .track_scroll(&self.rail_scroll);

        v_flex()
            .debug_selector(|| "mod-store-game-rail".into())
            .image_cache(self.rail_images.clone())
            .w(rems(GAME_RAIL_WIDTH_REM))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .rounded(radius_lg)
            .bg(c.secondary.opacity(0.65))
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .w_full()
                    .gap_2()
                    .p_2p5()
                    .border_b_1()
                    .border_color(c.hairline)
                    .child(scope_toggle)
                    .child(filter_box),
            )
            .child(div().flex_1().min_h_0().w_full().py_1().child(list))
            .into_any_element()
    }
}
