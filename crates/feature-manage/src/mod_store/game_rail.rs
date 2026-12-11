//! Left Game Rail and Row 1 hub controls for `Stores > Mods`.
//!
//! - `render_hub_actions`: places the `Catalog | My mods (N) | Config editor | Workshop`
//!   sub-tabs (honoring Aurelia + Steam Workshop support) and the `Nexus` status
//!   pill directly in Row 1 of the Stores hub bar.
//! - `render_game_rail`: compact left sidebar listing games with modded titles
//!   pinned first, hiding `0` mod-count badges, with scope selector and quick
//!   game search.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::backend;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hover_wash};

use crate::common::{capsule_input, segmented_pill, segmented_track};

use super::{ModStoreSection, ModStoreSubView};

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
                .on_click(move |_, _, cx| {
                    let _ = weak_cat.update(cx, |this, cx| {
                        this.sub_view = ModStoreSubView::Catalog;
                        cx.notify();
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
                        this.sub_view = ModStoreSubView::Installed;
                        this.load_installed(w, cx);
                        cx.notify();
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
                        this.sub_view = ModStoreSubView::Config;
                        this.load_configs(w, cx);
                        cx.notify();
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
                        this.sub_view = ModStoreSubView::Workshop;
                        this.workshop.update(cx, |ws, cx| ws.ensure_loaded(w, cx));
                        cx.notify();
                    });
                }),
            );
        }

        let nexus_btn = Button::new("mod-store-connect-nexus")
            .small()
            .outline()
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

    /// Games sorted with modded titles first, then installed, then A-Z, filtered
    /// by the rail search query.
    pub(super) fn sorted_filtered_games(&self) -> Vec<(&Arc<GameInfo>, usize)> {
        let q = self.game_filter.trim().to_lowercase();
        let mut rows: Vec<(&Arc<GameInfo>, usize)> = self
            .games
            .iter()
            .filter(|g| q.is_empty() || g.title.to_lowercase().contains(&q))
            .map(|g| {
                let count = self.game_mod_counts.get(&g.id()).copied().unwrap_or(0);
                (g, count)
            })
            .collect();
        irori_core::util::sort_by(&mut rows, |(a, ca), (b, cb)| {
            cb.cmp(ca)
                .then_with(|| b.is_installed.cmp(&a.is_installed))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        rows
    }

    /// Compact Left Game Rail showing the scope selector, quick search, and
    /// scrollable modded-first game list (hiding `0` count badges).
    pub(super) fn render_game_rail(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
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
        let rows = self.sorted_filtered_games();

        let list_items: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, (game, mod_count))| {
                let gid = game.id();
                let selected = self.selected_game.as_ref() == Some(&gid);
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

                h_flex()
                    .id(ElementId::Name(format!("mod-rail-game-{ix}").into()))
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1p5()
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
                            .w(rems(1.85))
                            .h(rems(2.45))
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
                                    .child(Icon::new(IconName::Gamepad2).xsmall())
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .when(selected, |el| el.font_semibold().text_color(active_fg))
                            .when(!selected, |el| el.font_medium().text_color(fg))
                            .truncate()
                            .child(title),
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
                    })
                    .into_any_element()
            })
            .collect();

        v_flex()
            .debug_selector(|| "mod-store-game-rail".into())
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
            .child(
                div()
                    .id("mod-store-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().gap_1().p_2().children(list_items)),
            )
            .into_any_element()
    }
}
