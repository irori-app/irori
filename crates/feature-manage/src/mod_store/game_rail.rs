//! Left Game Rail and Row 1 hub controls for `Stores > Mods`.
//!
//! - `render_hub_actions`: places the `Catalog | My mods (N) | Config editor | Workshop`
//!   sub-tabs (honoring Aurelia + Steam Workshop support) and the `Nexus` status
//!   pill directly in Row 1 of the Stores hub bar.
//! - `render_game_rail`: compact left sidebar listing games with modded titles
//!   pinned first, hiding `0` mod-count badges, with scope selector and quick
//!   game search.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems, uniform_list,
};
use irori_core::GameInfo;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong, hover_wash};
use irori_ui::{backend, run};

use crate::common::{capsule_input, segmented_pill, segmented_track};

use super::{CatalogLoad, ModStoreSection, ModStoreSubView};

/// Width (in rem) reserved for the Left Game Rail in `Stores > Mods`.
pub(super) const GAME_RAIL_WIDTH_REM: f32 = 16.5;

impl ModStoreSection {
    /// Trailing Row 1 hub controls (`Catalog | My mods | Config editor | [Workshop]`
    /// plus `Nexus` connection pill).
    pub(crate) fn render_hub_actions(entity: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        let this = entity.read(cx);
        let theme = cx.theme();
        let primary = theme.primary;
        let success = theme.success;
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

        let weak_cat = entity.downgrade();
        let weak_inst = entity.downgrade();
        let weak_cfg = entity.downgrade();
        let weak_ws = entity.downgrade();
        let weak_nexus = entity.downgrade();

        let mut track = segmented_track(cx)
            .id("mod-store-sub-tabs")
            .child(
                segmented_pill(
                    "mod-store-sub-tab-catalog",
                    effective_view == ModStoreSubView::Catalog,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::Store).xsmall())
                .child(t("manage.mod_store.tab.catalog"))
                .on_click(move |_, w, cx| {
                    let _ = weak_cat.update(cx, |this, cx| {
                        this.select_sub_view(ModStoreSubView::Catalog, w, cx);
                    });
                }),
            )
            .child(
                segmented_pill(
                    "mod-store-sub-tab-installed",
                    effective_view == ModStoreSubView::Installed,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::Layers).xsmall())
                .child(t_args(
                    "manage.mod_store.tab.installed",
                    &[("count", &installed_count.to_string())],
                ))
                .on_click(move |_, w, cx| {
                    let _ = weak_inst.update(cx, |this, cx| {
                        this.select_sub_view(ModStoreSubView::Installed, w, cx);
                    });
                }),
            )
            .child(
                segmented_pill(
                    "mod-store-sub-tab-config",
                    effective_view == ModStoreSubView::Config,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::SlidersHorizontal).xsmall())
                .child(t("manage.mod_store.tab.config"))
                .on_click(move |_, w, cx| {
                    let _ = weak_cfg.update(cx, |this, cx| {
                        this.select_sub_view(ModStoreSubView::Config, w, cx);
                    });
                }),
            );

        if show_workshop {
            track = track.child(
                segmented_pill(
                    "mod-store-sub-tab-workshop",
                    effective_view == ModStoreSubView::Workshop,
                    primary,
                    cx,
                )
                .child(Icon::new(IconName::Puzzle).xsmall())
                .child(t("manage.mod_store.tab.workshop"))
                .on_click(move |_, w, cx| {
                    let _ = weak_ws.update(cx, |this, cx| {
                        this.select_sub_view(ModStoreSubView::Workshop, w, cx);
                    });
                }),
            );
        }

        let nexus_btn = Button::new("mod-store-connect-nexus")
            .small()
            .outline()
            .border_1()
            .border_color(hairline_strong(cx))
            .rounded_full()
            .icon(if nexus_connected {
                Icon::new(IconName::CircleCheck)
                    .xsmall()
                    .text_color(success)
            } else {
                Icon::new(IconName::Link).xsmall()
            })
            .label(nexus_label)
            .on_click(move |_, w, cx| {
                let _ = weak_nexus.update(cx, |this, cx| {
                    this.open_nexus_connect_dialog(w, cx);
                });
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
        let games = self.games.clone();
        let b = backend(cx).clone();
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
                        let top_id = top_game.id();
                        this.select_game_internal(top_id, false, w, cx);
                        return;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Switch Mods sub-views while flushing GPU images and heavy outgoing
    /// payloads (`Config editor` input entities and `Workshop` pages).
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
        let prev = self.sub_view;
        self.sub_view = target;
        match prev {
            ModStoreSubView::Config => self.clear_config_state(),
            ModStoreSubView::Workshop => {
                self.workshop.update(cx, |w, cx| w.clear_cache(cx));
                self.images
                    .update(cx, |images, cx| images.clear(Some(window), cx));
            }
            ModStoreSubView::Catalog => {
                self.images
                    .update(cx, |images, cx| images.clear(Some(window), cx));
            }
            ModStoreSubView::Installed => {}
        }
        irori_ui::rich_text::clear_caches();
        irori_core::util::release_freed_memory();
        match target {
            ModStoreSubView::Catalog => {
                if matches!(self.catalog, CatalogLoad::Idle) && self.selected_game.is_some() {
                    self.load_catalog(1, false, window, cx);
                }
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
        }
        cx.notify();
    }

    /// Rebuild the cached modded-first, A-Z sorted rail list once per input
    /// change (precomputing lowercase keys so scrolling and hover frames do
    /// zero sorting and zero per-frame allocations even on 1,500+ games).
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
        let rows: Vec<(Arc<GameInfo>, usize)> = keyed.into_iter().map(|(g, c, _)| (g, c)).collect();
        self.sorted_rail_games = Rc::new(rows);
    }

    /// Compact Left Game Rail showing the scope selector, quick search, and
    /// scrollable modded-first game list (hiding `0` count badges).
    pub(super) fn render_game_rail(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let warning = theme.warning;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let rail_bg = theme.secondary.opacity(0.65);
        let radius_lg = theme.radius_lg;
        let radius = theme.radius;
        let muted_bg = theme.muted;
        let mono = theme.mono_font_family.clone();
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let active_fg = legible(
            primary,
            &[theme.secondary, theme.background],
            TEXT_CONTRAST,
            cx,
        );
        let warning_fg = legible(
            warning,
            &[theme.secondary, theme.background],
            TEXT_CONTRAST,
            cx,
        );

        let scope_toggle = self.render_scope_toggle(cx);
        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(muted)
            .into_any_element();
        let filter_box = capsule_input(
            &self.game_filter_input,
            Some(search_icon),
            true,
            true,
            window,
            cx,
        );

        let thumb_w = physical_width(rems(2.0), window);
        let rows = Rc::clone(&self.sorted_rail_games);
        let row_count = rows.len();

        let list = uniform_list(
            "mod-store-rail-list",
            row_count,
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
                        let title = SharedString::from(game.title.clone());
                        let badge_bg = if selected {
                            primary.opacity(0.22)
                        } else {
                            primary.opacity(0.14)
                        };
                        let mod_count = *mod_count;
                        let update_count = this.game_update_counts.get(&gid).copied().unwrap_or(0);
                        let sub_mods = if mod_count == 1 {
                            Some(t("manage.mod_store.rail.mods_one"))
                        } else if mod_count > 1 {
                            Some(t_args(
                                "manage.mod_store.rail.mods_other",
                                &[("count", &mod_count.to_string())],
                            ))
                        } else {
                            None
                        };
                        let sub_updates = if update_count == 1 {
                            Some(t("manage.mod_store.rail.updates_one"))
                        } else if update_count > 1 {
                            Some(t_args(
                                "manage.mod_store.rail.updates_other",
                                &[("count", &update_count.to_string())],
                            ))
                        } else {
                            None
                        };
                        let version_sub = game
                            .version
                            .as_deref()
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_string);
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
                                            el.bg(primary.opacity(0.14))
                                                .border_color(primary.opacity(0.55))
                                        })
                                        .when(!selected, |el| {
                                            el.border_color(gpui_kit::transparent_black())
                                                .hover(move |s| s.bg(hover))
                                        })
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.select_game(gid.clone(), w, cx);
                                        }))
                                        .child(
                                            div()
                                                .w(rems(1.8))
                                                .h(rems(2.35))
                                                .flex_shrink_0()
                                                .rounded(rems(0.28))
                                                .overflow_hidden()
                                                .bg(muted_bg)
                                                .border_1()
                                                .border_color(hairline)
                                                .child(match cover {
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
                                                        .child(
                                                            Icon::new(IconName::Gamepad2).xsmall(),
                                                        )
                                                        .into_any_element(),
                                                }),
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
                                                            el.font_medium().text_color(fg)
                                                        })
                                                        .truncate()
                                                        .child(title),
                                                )
                                                .when(has_sub, |col| {
                                                    col.child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .when_some(sub_mods, |r, s| {
                                                                r.child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .child(s),
                                                                )
                                                            })
                                                            .when_some(sub_updates, |r, u| {
                                                                r.child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .font_semibold()
                                                                        .text_color(warning_fg)
                                                                        .truncate()
                                                                        .child(u),
                                                                )
                                                            })
                                                            .when(
                                                                update_count == 0
                                                                    && version_sub.is_some(),
                                                                |r| {
                                                                    r.when_some(
                                                                        version_sub,
                                                                        |r, v| {
                                                                            r.child(
                                                                                div()
                                                                                    .min_w_0()
                                                                                    .truncate()
                                                                                    .child(v),
                                                                            )
                                                                        },
                                                                    )
                                                                },
                                                            ),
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
                                                    .bg(badge_bg)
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
            .bg(rail_bg)
            .border_1()
            .border_color(hairline)
            .overflow_hidden()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .w_full()
                    .gap_2()
                    .p_2p5()
                    .border_b_1()
                    .border_color(hairline)
                    .child(scope_toggle)
                    .child(filter_box),
            )
            .child(div().flex_1().min_h_0().w_full().py_1().child(list))
            .into_any_element()
    }
}
