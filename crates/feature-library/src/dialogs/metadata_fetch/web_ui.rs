//! Inline Web images fallback grid rendered inside [`super::MetadataFetcher`]
//! when structured catalog sources return no matches.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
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
use irori_ui::surface::hairline_color;

use super::ui::{segmented_pill_item, segmented_pill_rail, slot_short_label};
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
            .web_selected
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
        let theme = cx.theme();
        let border = if selected {
            theme.primary
        } else {
            hairline_color(cx)
        };
        let hover_border = theme.primary.opacity(0.65);
        let bg = if selected {
            theme.primary.opacity(0.12)
        } else {
            theme.secondary.opacity(0.45)
        };
        let scrim = theme.background.opacity(0.82);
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
            .border_color(border)
            .bg(bg)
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
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Image)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .into_any_element(),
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
                        .bg(scrim)
                        .text_xs()
                        .text_color(theme.muted_foreground)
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
                        .bg(theme.primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Check)
                                .xsmall()
                                .text_color(theme.primary_foreground),
                        ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_web_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let danger = theme.danger;
        let slot = self.web_slot;

        let slot_items: Vec<AnyElement> = WebSlot::ALL
            .into_iter()
            .map(|item| {
                let active = slot == item;
                let has_pick = self
                    .web_selected
                    .get(item.index())
                    .and_then(Option::as_ref)
                    .is_some();
                let id = SharedString::from(format!("meta-web-slot-{item:?}"));
                segmented_pill_item(id, active, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_web_slot(item, window, cx);
                    }))
                    .child(slot_short_label(item.art_kind()))
                    .when(has_pick, |pill| {
                        pill.child(Icon::new(IconName::Check).xsmall().text_color(primary))
                    })
                    .into_any_element()
            })
            .collect();
        let slot_rail = segmented_pill_rail(slot_items, cx);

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
                    .text_color(muted)
                    .child(t("library.meta_fetch.web_fallback_hint")),
            )
            .child(slot_rail);

        let body: AnyElement = if self.web_loading {
            div()
                .py_6()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(muted)
                .child(t("library.meta_fetch.searching_web"))
                .into_any_element()
        } else if let Some(err) = &self.web_error {
            v_flex()
                .py_4()
                .items_center()
                .gap_2()
                .child(div().text_xs().text_color(danger).child(err.clone()))
                .child(
                    Button::new("meta-fetch-web-retry")
                        .small()
                        .rounded_full()
                        .icon(IconName::Globe)
                        .label(t("library.meta_fetch.search_web"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.load_web_slot(slot, window, cx);
                        })),
                )
                .into_any_element()
        } else if let Some(images) = self.web_results.get(slot.index()).and_then(Option::as_ref)
            && !images.is_empty()
        {
            let cols = match slot {
                WebSlot::Cover | WebSlot::Icon => 4usize,
                WebSlot::Banner => 3usize,
            };
            let rows: Vec<AnyElement> = images
                .chunks(cols)
                .enumerate()
                .map(|(row_ix, chunk)| {
                    let mut row = h_flex().w_full().gap_2();
                    for (col_ix, img) in chunk.iter().enumerate() {
                        row = row.child(self.render_web_tile(
                            slot,
                            row_ix * cols + col_ix,
                            img,
                            window,
                            cx,
                        ));
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().flex_1());
                    }
                    row.into_any_element()
                })
                .collect();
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
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("library.meta_fetch.no_matches")),
                )
                .child(
                    Button::new("meta-fetch-web-empty")
                        .small()
                        .rounded_full()
                        .icon(IconName::Globe)
                        .label(t("library.meta_fetch.search_web"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this
                                .web_results
                                .get(slot.index())
                                .and_then(Option::as_ref)
                                .is_none()
                            {
                                this.load_web_slot(slot, window, cx);
                            } else {
                                let q = this.query_text(cx);
                                cx.emit(MetadataFetchEvent::SearchWeb(q));
                            }
                        })),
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
