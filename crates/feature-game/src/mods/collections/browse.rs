//! The collections dialog's first page: a link to paste, a search and its
//! results.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_mods::nexus::collections::{CollectionSort, CollectionSummary, PAGE_SIZE};
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use super::CollectionsDialog;
use crate::load::Load;
use crate::mods::{btn_ghost, btn_outline, muted_sm, muted_xs};

impl CollectionsDialog {
    pub(super) fn render_browse(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let account = match &self.user {
            Load::Ready(None) => {
                Some(muted_sm(t("game.mods.coll_need_key"), cx).into_any_element())
            }
            Load::Ready(Some(user)) if user.is_premium => {
                Some(Pill::tonal("Premium".into(), PillTone::Info).into_any_element())
            }
            Load::Ready(Some(_)) => {
                Some(muted_xs(t("game.mods.coll_free_note"), cx).into_any_element())
            }
            _ => None,
        };
        v_flex()
            .gap_3()
            .children(account)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(t("game.mods.coll_link_label")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(&self.link)))
                            .child(
                                btn_outline("coll-open", t("game.mods.coll_open"))
                                    .on_click(cx.listener(|this, _, w, cx| this.open_link(w, cx))),
                            ),
                    ),
            )
            .child(self.render_search(cx))
            .child(self.render_results(cx))
            .into_any_element()
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let loading = self.results.is_loading();
        let sort_btn = |id: &'static str, label: SharedString, sort: CollectionSort| {
            let button = if self.sort == sort {
                btn_outline(id, label)
            } else {
                btn_ghost(id, label)
            };
            button.xsmall().on_click(cx.listener(move |this, _, w, cx| {
                this.sort = sort;
                this.search(0, w, cx);
            }))
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.query)))
                    .child(
                        btn_outline("coll-search", t("game.mods.nexus_search"))
                            .icon(IconName::Search)
                            .loading(loading)
                            .disabled(loading)
                            .on_click(cx.listener(|this, _, w, cx| this.search(0, w, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(sort_btn(
                        "coll-sort-downloads",
                        t("game.mods.coll_sort_downloads"),
                        CollectionSort::Downloads,
                    ))
                    .child(sort_btn(
                        "coll-sort-endorsements",
                        t("game.mods.coll_sort_endorsements"),
                        CollectionSort::Endorsements,
                    ))
                    .child(sort_btn(
                        "coll-sort-newest",
                        t("game.mods.coll_sort_newest"),
                        CollectionSort::Newest,
                    )),
            )
            .into_any_element()
    }

    fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        match &self.results {
            Load::Idle | Load::Loading => muted_sm(t("game.mods.loading"), cx).into_any_element(),
            Load::Failed(e) => div()
                .text_sm()
                .text_color(c.danger)
                .child(e.clone())
                .into_any_element(),
            Load::Ready((page, _)) if page.items.is_empty() => {
                muted_sm(t("game.mods.coll_no_results"), cx).into_any_element()
            }
            Load::Ready((page, offset)) => {
                let rows = v_flex().gap_1().children(
                    page.items
                        .iter()
                        .enumerate()
                        .map(|(ix, item)| self.render_result(ix, item, cx)),
                );
                let offset = *offset;
                let more = u64::from(offset) + u64::from(PAGE_SIZE) < u64::from(page.total);
                let pager_btn = |id: &'static str, icon, tip, disabled, to| {
                    Button::new(id)
                        .xsmall()
                        .ghost()
                        .icon(icon)
                        .tooltip(tip)
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, w, cx| this.search(to, w, cx)))
                };
                let count = t_args(
                    "game.mods.coll_count",
                    &[("count", &page.total.to_string())],
                );
                v_flex()
                    .gap_2()
                    .child(max_h_scroll(
                        "coll-results",
                        rems(18.),
                        div().w_full().child(rows),
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(muted_xs(count, cx).flex_1().min_w_0())
                            .child(pager_btn(
                                "coll-prev",
                                IconName::ChevronLeft,
                                t("game.mods.nexus_previous"),
                                offset == 0,
                                offset.saturating_sub(PAGE_SIZE),
                            ))
                            .child(pager_btn(
                                "coll-next",
                                IconName::ChevronRight,
                                t("game.mods.nexus_next"),
                                !more,
                                offset + PAGE_SIZE,
                            )),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_result(
        &self,
        ix: usize,
        item: &CollectionSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let meta = t_args(
            "game.mods.coll_meta",
            &[
                ("author", &item.author),
                ("mods", &item.mods.to_string()),
                ("size", &irori_core::util::format_bytes(item.size_bytes)),
                ("downloads", &item.downloads.to_string()),
            ],
        );
        let slug = item.slug.clone();
        surface_inset(cx)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_sm().child(item.name.clone()))
                    .child(muted_xs(meta, cx).truncate()),
            )
            .when(item.adult, |r| r.child(Pill::neutral("18+".into())))
            .child(
                btn_ghost(("coll-view", ix), t("game.mods.coll_view")).on_click(
                    cx.listener(move |this, _, w, cx| this.view(slug.clone(), None, w, cx)),
                ),
            )
            .into_any_element()
    }
}
