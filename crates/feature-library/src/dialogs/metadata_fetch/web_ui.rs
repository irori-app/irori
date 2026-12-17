//! Inline Web images fallback grid rendered inside [`super::MetadataFetcher`]
//! when structured catalog sources return no matches.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_extras::web_images::WebImage;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, max_h_scroll};
use irori_ui::theme::UiColors;

use super::super::{
    CapsuleBtnExt as _, error_xs, muted_sm, outline_btn, spinner_notice, track_pill,
};
use super::ui::{image_placeholder, segmented_pill_rail, slot_short_label};
use super::web_fallback::WebSlot;
use super::{MetadataFetchEvent, MetadataFetcher};

impl MetadataFetcher {
    fn render_web_tile(
        &self,
        slot: WebSlot,
        index: usize,
        img: &WebImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self
            .web
            .selected
            .get(slot.index())
            .and_then(Option::as_deref)
            == Some(img.image_url.as_str());
        let tile_h = match slot {
            WebSlot::Cover => rems(7.2),
            WebSlot::Banner => rems(4.5),
            WebSlot::Icon => rems(4.8),
        };
        let px_w = physical_width(rems(8.5), window);
        let loaded = art_img(&img.thumb_url, px_w, slot == WebSlot::Icon, cx);
        let c = UiColors::of(cx);
        let primary_fg = cx.theme().primary_foreground;
        let hover_border = c.primary.opacity(0.65);
        let url = img.image_url.clone();
        let size_badge =
            (img.width > 0 && img.height > 0).then(|| format!("{}x{}", img.width, img.height));

        div()
            .id(SharedString::from(format!(
                "meta-web-tile-{}-{index}",
                slot.index()
            )))
            .relative()
            .flex_1()
            .min_w_0()
            .h(tile_h)
            .overflow_hidden()
            .rounded_lg()
            .border_1()
            .border_color(if selected { c.primary } else { c.hairline })
            .bg(if selected {
                c.primary.opacity(0.12)
            } else {
                c.secondary.opacity(0.45)
            })
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border))
            .keyboard_focusable(cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_web_pick(slot, url.clone(), cx);
            }))
            .child(match loaded {
                Some(picture) => picture
                    .size_full()
                    .object_fit(if slot == WebSlot::Icon {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    })
                    .into_any_element(),
                None => image_placeholder(cx).size_full().into_any_element(),
            })
            .when_some(size_badge, |tile, dims| {
                tile.child(
                    div()
                        .absolute()
                        .bottom_1()
                        .left_1()
                        .px_1p5()
                        .py(rems(0.05))
                        .rounded_full()
                        .bg(c.bg.opacity(0.82))
                        .text_xs()
                        .text_color(c.muted)
                        .child(dims),
                )
            })
            .when(selected, |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .size(rems(1.25))
                        .rounded_full()
                        .bg(c.primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Check).xsmall().text_color(primary_fg)),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_web_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let slot = self.web.slot;
        let slot_items: Vec<AnyElement> = WebSlot::ALL
            .into_iter()
            .map(|item| {
                let has_pick = self
                    .web
                    .selected
                    .get(item.index())
                    .and_then(Option::as_ref)
                    .is_some();
                track_pill(
                    SharedString::from(format!("meta-web-slot-{item:?}")),
                    slot == item,
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| this.set_web_slot(item, w, cx)))
                .child(slot_short_label(item.art_kind()))
                .when(has_pick, |pill| {
                    pill.child(Icon::new(IconName::Check).xsmall().text_color(c.primary))
                })
                .into_any_element()
            })
            .collect();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("library.meta_fetch.web_fallback_hint")),
            )
            .child(segmented_pill_rail(slot_items, cx));

        let body: AnyElement = if self.web.loading {
            spinner_notice(t("library.meta_fetch.searching_web"), cx)
                .py_6()
                .into_any_element()
        } else if let Some(err) = &self.web.error {
            v_flex()
                .py_4()
                .items_center()
                .gap_2()
                .child(error_xs(err.clone().into(), cx))
                .child(
                    outline_btn(
                        "meta-fetch-web-retry",
                        t("library.meta_fetch.search_web"),
                        cx.listener(move |this, _, w, cx| this.load_web_slot(slot, w, cx)),
                    )
                    .with_icon(IconName::Globe),
                )
                .into_any_element()
        } else if let Some(images) = self.web.results.get(slot.index()).and_then(Option::as_ref)
            && !images.is_empty()
        {
            let cols = if slot == WebSlot::Banner { 3 } else { 4 };
            let rows = images.chunks(cols).enumerate().map(|(row_ix, chunk)| {
                h_flex()
                    .w_full()
                    .gap_2()
                    .children(chunk.iter().enumerate().map(|(col_ix, img)| {
                        self.render_web_tile(slot, row_ix * cols + col_ix, img, window, cx)
                    }))
                    .children((chunk.len()..cols).map(|_| div().flex_1()))
            });
            max_h_scroll(
                "meta-fetch-web-grid",
                rems(15.5),
                v_flex().w_full().gap_2().pr_1().children(rows),
            )
            .debug_selector(|| "meta-fetch-web-grid".into())
            .into_any_element()
        } else {
            v_flex()
                .py_6()
                .items_center()
                .gap_3()
                .child(muted_sm(t("library.meta_fetch.no_matches"), cx))
                .child(
                    outline_btn(
                        "meta-fetch-web-empty",
                        t("library.meta_fetch.search_web"),
                        cx.listener(move |this, _, w, cx| {
                            if this
                                .web
                                .results
                                .get(slot.index())
                                .and_then(Option::as_ref)
                                .is_none()
                            {
                                this.load_web_slot(slot, w, cx);
                            } else {
                                cx.emit(MetadataFetchEvent::SearchWeb(this.query_text(cx)));
                            }
                        }),
                    )
                    .with_icon(IconName::Globe),
                )
                .into_any_element()
        };

        v_flex()
            .id("meta-fetch-web-fallback")
            .w_full()
            .gap_2p5()
            .child(header)
            .child(body)
            .into_any_element()
    }
}
