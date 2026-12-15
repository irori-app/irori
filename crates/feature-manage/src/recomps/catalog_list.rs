//! Variable-height virtualized catalog list for `Stores -> Recomp`.
//!
//! Item `0` renders the optional ROM discovery banner, the widescreen Hero
//! showcase (`Ready in your library` or `Popular` fallback), and the
//! `Catalog (N)` section heading so featured picks scroll smoothly off the top
//! while only visible rows of the catalog are mounted.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, canvas, div, list,
};
use irori_ui::i18n::{t, t_args};

use crate::common::{card_grid_columns, card_grid_natural_rows};

use super::actions::{DisplayGroup, ViewMode};
use super::cards::render_poster_card;
use super::featured::render_hero_card;
use super::query::{ShowcaseKind, StoreSnapshot};
use super::toolbar::render_catalog_header;
use super::views::{render_list_row, render_wide_card};
use super::{MIN_FEAT_CARD_REM, MIN_POSTER_CARD_REM, MIN_WIDE_CARD_REM, PAGE, RecompsSection};

impl RecompsSection {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_ready_body(
        &mut self,
        ready_uninstalled: usize,
        fav_count: usize,
        total: usize,
        remaining: usize,
        active_filters: bool,
        dedupe_featured: bool,
        showcase_kind: ShowcaseKind,
        featured_total: usize,
        visible_featured: Vec<DisplayGroup>,
        shown: Vec<DisplayGroup>,
        snap: StoreSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let layout = self.layout;
        let has_more = remaining > 0;
        let has_banner = !self.banner_dismissed && !self.discovered_rom_folders.is_empty();

        if shown.is_empty() {
            let banner = self.render_discovered_banner(cx);
            return v_flex()
                .size_full()
                .min_h_0()
                .gap_3()
                .child(self.render_toolbar(
                    ready_uninstalled,
                    fav_count,
                    active_filters,
                    window,
                    cx,
                ))
                .children(banner)
                .child(
                    v_flex()
                        .py_10()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(t("manage.recomps.empty_filtered")),
                        )
                        .when(active_filters, |col| {
                            col.child(
                                Button::new("recomp-clear-filters-empty")
                                    .debug_selector(|| "recomp-clear-filters".to_string())
                                    .outline()
                                    .small()
                                    .rounded_full()
                                    .icon(IconName::X)
                                    .label(t("manage.recomps.action.clear_filters"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_filters(window, cx);
                                    })),
                            )
                        }),
                )
                .into_any_element();
        }

        let cols = match layout {
            ViewMode::Grid => {
                card_grid_columns(&self.grid_width, MIN_POSTER_CARD_REM, u16::MAX, window).max(1)
            }
            ViewMode::Wide => {
                card_grid_columns(&self.grid_width, MIN_WIDE_CARD_REM, u16::MAX, window).max(1)
            }
            ViewMode::List => 1,
        };
        let catalog_rows = shown.len().div_ceil(cols);
        let item_count = 1 + catalog_rows + usize::from(has_more);
        let next_key = (
            layout,
            cols,
            featured_total,
            showcase_kind,
            self.featured_expanded,
            has_banner,
            total,
            dedupe_featured,
        );
        if self.list_key != next_key {
            self.list_key = next_key;
            self.list_count = item_count;
            self.list_state.reset(item_count);
        } else if self.list_count != item_count {
            let old = self.list_count;
            self.list_count = item_count;
            if item_count > old {
                let splice_at = old.saturating_sub(usize::from(has_more));
                self.list_state
                    .splice(splice_at..old, item_count - splice_at);
            } else {
                self.list_state.reset(item_count);
            }
        }

        let snap = Rc::new(snap);
        let featured = Rc::new(visible_featured);
        let items = Rc::new(shown);
        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();
        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = weak_view.upgrade() else {
                return div().into_any_element();
            };
            if ix == 0 {
                let (banner, featured_header, featured_width, featured_cards) = {
                    let hovered_id = view_entity.read(cx).hovered_card.clone();
                    let featured_cards: Vec<AnyElement> = featured
                        .iter()
                        .map(|g| {
                            let origin = view_entity.read(cx).origin_label(&g.primary);
                            let is_hovered = hovered_id.as_deref() == Some(g.primary.id.as_str());
                            let hover_id = g.primary.id.clone();
                            let weak_hover = weak_view.clone();
                            let on_hover = move |hovered: &bool, _: &mut Window, cx: &mut App| {
                                let _ = weak_hover.update(cx, |this, cx| {
                                    this.set_hovered(&hover_id, *hovered, cx);
                                });
                            };
                            render_hero_card(
                                g,
                                origin,
                                showcase_kind,
                                &snap,
                                is_hovered,
                                on_hover,
                                window,
                                cx,
                            )
                        })
                        .collect();
                    let featured_width = view_entity.read(cx).featured_width.clone();
                    let (banner, featured_header) = view_entity.update(cx, |this, cx| {
                        (
                            this.render_discovered_banner(cx),
                            (!featured_cards.is_empty()).then(|| {
                                this.render_featured_header(showcase_kind, featured_total, cx)
                            }),
                        )
                    });
                    (banner, featured_header, featured_width, featured_cards)
                };
                return v_flex()
                    .w_full()
                    .gap_4()
                    .pb_3()
                    .pr_1()
                    .children(banner)
                    .when(!featured_cards.is_empty(), |col| {
                        col.child(v_flex().w_full().gap_3().children(featured_header).child(
                            card_grid_natural_rows(
                                &featured_width,
                                MIN_FEAT_CARD_REM,
                                3,
                                featured_cards,
                                window,
                            ),
                        ))
                    })
                    .child(render_catalog_header(total, cx))
                    .into_any_element();
            }
            let row_ix = ix - 1;
            if row_ix >= catalog_rows {
                let weak_btn = weak_view.clone();
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_2()
                    .pb_6()
                    .child(
                        Button::new("recomp-show-more")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::ChevronDown)
                            .label(t_args(
                                "manage.recomps.action.show_more",
                                &[("remaining", &remaining.to_string())],
                            ))
                            .on_click(move |_, _, cx| {
                                let _ = weak_btn.update(cx, |this, cx| {
                                    this.visible += PAGE;
                                    cx.notify();
                                });
                            }),
                    )
                    .into_any_element();
            }
            if has_more && !scheduled.get() && row_ix + 2 >= catalog_rows {
                scheduled.set(true);
                let view = weak_view.clone();
                window.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.visible += PAGE;
                        cx.notify();
                    });
                });
            }
            let start = row_ix * cols;
            let end = (start + cols).min(items.len());
            if layout == ViewMode::List {
                let g = &items[start];
                let origin = view_entity.read(cx).origin_label(&g.primary);
                return div()
                    .w_full()
                    .pb_2()
                    .pr_1()
                    .child(render_list_row(g, origin, &snap, window, cx))
                    .into_any_element();
            }
            let hovered_id = view_entity.read(cx).hovered_card.clone();
            let row_cards: Vec<AnyElement> = items[start..end]
                .iter()
                .map(|g| {
                    let origin = view_entity.read(cx).origin_label(&g.primary);
                    match layout {
                        ViewMode::Grid => {
                            let is_hovered = hovered_id.as_deref() == Some(g.primary.id.as_str());
                            let hover_id = g.primary.id.clone();
                            let weak_hover = weak_view.clone();
                            let on_hover = move |hovered: &bool, _: &mut Window, cx: &mut App| {
                                let _ = weak_hover.update(cx, |this, cx| {
                                    this.set_hovered(&hover_id, *hovered, cx);
                                });
                            };
                            render_poster_card(g, origin, &snap, is_hovered, on_hover, window, cx)
                        }
                        ViewMode::Wide => render_wide_card(g, origin, &snap, window, cx),
                        ViewMode::List => unreachable!(),
                    }
                })
                .collect();
            div()
                .w_full()
                .pb_3p5()
                .pr_1()
                .grid()
                .grid_cols(cols as u16)
                .gap_3p5()
                .children(row_cards)
                .into_any_element()
        })
        .size_full();

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(self.render_toolbar(ready_uninstalled, fav_count, active_filters, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if width_tracker.replace(bounds.size.width) != bounds.size.width {
                                    window.refresh();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(list_el),
            )
            .into_any_element()
    }
}
