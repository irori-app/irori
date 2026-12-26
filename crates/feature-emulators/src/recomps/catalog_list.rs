//! Variable-height virtualized catalog list for `Stores -> Recomp`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, WeakEntity, Window,
    canvas, div, list,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};

use crate::common::{cap_btn, card_grid_columns, card_grid_natural_rows, muted_sm};

use super::actions::ViewMode;
use super::cards::render_poster_card;
use super::featured::{HeroCardCtx, render_hero_card};
use super::toolbar::render_catalog_header;
use super::views::{render_list_row, render_wide_card};
use super::{
    CachedReadyView, MIN_FEAT_CARD_REM, MIN_POSTER_CARD_REM, MIN_WIDE_CARD_REM, PAGE,
    RecompsSection,
};

fn render_list_header_item(
    view_entity: &gpui_kit::Entity<RecompsSection>,
    weak_view: &WeakEntity<RecompsSection>,
    cached: &CachedReadyView,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let hovered_id = view_entity.read(cx).hovered_card.clone();
    let featured_cards: Vec<AnyElement> = cached
        .visible_featured
        .iter()
        .map(|g| {
            let origin = view_entity.read(cx).origin_label(&g.primary);
            let is_hovered = hovered_id.as_deref() == Some(g.primary.id.as_str());
            render_hero_card(
                HeroCardCtx {
                    group: g,
                    origin_label: origin,
                    showcase_kind: cached.showcase_kind,
                    snap: &cached.snap,
                    is_hovered,
                },
                hover_cb(g.primary.id.clone(), weak_view.clone()),
                window,
                cx,
            )
        })
        .collect();
    let featured_width = view_entity.read(cx).featured_width.clone();
    let (warning_banner, ext_banner, banner, featured_header) =
        view_entity.update(cx, |this, cx| {
            (
                this.render_catalog_warnings_banner(cx),
                this.render_external_import_banner(cx),
                this.render_discovered_banner(cx),
                (!featured_cards.is_empty()).then(|| {
                    this.render_featured_header(cached.showcase_kind, cached.featured_total, cx)
                }),
            )
        });
    v_flex()
        .w_full()
        .gap_4()
        .pb_3()
        .pr_1()
        .children(warning_banner)
        .children(ext_banner)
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
        .child(render_catalog_header(cached.total, cx))
        .into_any_element()
}

fn hover_cb(
    id: String,
    weak: WeakEntity<RecompsSection>,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    move |hovered, _, cx| {
        let _ = weak.update(cx, |this, cx| this.set_hovered(&id, *hovered, cx));
    }
}

impl RecompsSection {
    pub(super) fn render_ready_body(
        &mut self,
        cached: Rc<CachedReadyView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self.layout;
        let has_more = cached.remaining > 0;
        let has_ext_banner =
            !self.external_banner_dismissed && self.external_recomps.iter().any(|e| !e.dismissed);
        let has_banner = (!self.banner_dismissed && !self.discovered_rom_folders.is_empty())
            || has_ext_banner
            || !self.catalog_warnings.is_empty();
        let toolbar = self.render_toolbar(
            cached.ready_uninstalled,
            cached.fav_count,
            cached.active_filters,
            window,
            cx,
        );

        if cached.shown.is_empty() {
            let warning_banner = self.render_catalog_warnings_banner(cx);
            let ext_banner = self.render_external_import_banner(cx);
            let banner = self.render_discovered_banner(cx);
            return v_flex()
                .size_full()
                .min_h_0()
                .gap_3()
                .child(toolbar)
                .children(warning_banner)
                .children(ext_banner)
                .children(banner)
                .child(
                    v_flex()
                        .py_10()
                        .items_center()
                        .gap_3()
                        .child(muted_sm(t("manage.recomps.empty_filtered"), cx))
                        .when(cached.active_filters, |col| {
                            col.child(CapsuleBtn {
                                debug_id: Some("recomp-clear-filters".into()),
                                ..cap_btn(
                                    "recomp-clear-filters-empty",
                                    CapsuleBtnVariant::Outline,
                                    Some(IconName::X),
                                    t("manage.recomps.action.clear_filters"),
                                    cx.listener(|this, _, w, cx| this.clear_filters(w, cx)),
                                )
                            })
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
        let catalog_rows = cached.shown.len().div_ceil(cols);
        let item_count = 1 + catalog_rows + usize::from(has_more);
        let next_key = (
            layout,
            cols,
            cached.featured_total,
            cached.showcase_kind,
            self.featured_expanded,
            has_banner,
            cached.total,
            cached.dedupe_featured,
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

        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();
        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = weak_view.upgrade() else {
                return div().into_any_element();
            };
            if ix == 0 {
                return render_list_header_item(&view_entity, &weak_view, &cached, window, cx);
            }
            let row_ix = ix - 1;
            if row_ix >= catalog_rows {
                let weak_btn = weak_view.clone();
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_2()
                    .pb_6()
                    .child(cap_btn(
                        "recomp-show-more",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::ChevronDown),
                        t_args(
                            "manage.recomps.action.show_more",
                            &[("remaining", &cached.remaining.to_string())],
                        ),
                        move |_, _, cx| {
                            let _ = weak_btn.update(cx, |this, cx| {
                                this.visible += PAGE;
                                cx.notify();
                            });
                        },
                    ))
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
            let end = (start + cols).min(cached.shown.len());
            if layout == ViewMode::List {
                let Some(g) = cached.shown.get(start) else {
                    return div().into_any_element();
                };
                let origin = view_entity.read(cx).origin_label(&g.primary);
                return div()
                    .w_full()
                    .pb_2()
                    .pr_1()
                    .child(render_list_row(g, origin, &cached.snap, window, cx))
                    .into_any_element();
            }
            let hovered_id = view_entity.read(cx).hovered_card.clone();
            let row_cards: Vec<AnyElement> = cached
                .shown
                .get(start..end)
                .unwrap_or_default()
                .iter()
                .map(|g| {
                    let origin = view_entity.read(cx).origin_label(&g.primary);
                    match layout {
                        ViewMode::Grid => render_poster_card(
                            g,
                            origin,
                            &cached.snap,
                            hovered_id.as_deref() == Some(g.primary.id.as_str()),
                            hover_cb(g.primary.id.clone(), weak_view.clone()),
                            window,
                            cx,
                        ),
                        ViewMode::Wide => render_wide_card(g, origin, &cached.snap, window, cx),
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
            .child(toolbar)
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
