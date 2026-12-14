//! Inline Web images fallback grid rendered inside [`super::MetadataFetcher`]
//! when structured catalog sources return no matches.

use super::*;

impl MetadataFetcher {
    fn render_web_tile(
        &self,
        slot: WebSlot,
        index: usize,
        img: &WebImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.web_selected[slot.index()].as_deref() == Some(img.image_url.as_str());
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
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let active_bg = theme.primary.opacity(0.16);
        let active_border = theme.primary.opacity(0.55);
        let hover = theme.secondary_hover;
        let primary = theme.primary;
        let danger = theme.danger;
        let slot = self.web_slot;

        let slot_rail = h_flex()
            .flex_shrink_0()
            .p(rems(0.16))
            .gap(rems(0.15))
            .rounded_full()
            .bg(theme.secondary.opacity(0.55))
            .border_1()
            .border_color(hairline_color(cx))
            .children(WebSlot::ALL.into_iter().map(|item| {
                let active = slot == item;
                let has_pick = self.web_selected[item.index()].is_some();
                h_flex()
                    .id(SharedString::from(format!("meta-web-slot-{item:?}")))
                    .items_center()
                    .gap_1()
                    .px_2p5()
                    .py(rems(0.18))
                    .rounded_full()
                    .border_1()
                    .border_color(if active {
                        active_border
                    } else {
                        transparent_black()
                    })
                    .bg(if active {
                        active_bg
                    } else {
                        transparent_black()
                    })
                    .text_xs()
                    .font_semibold()
                    .text_color(if active { fg } else { muted })
                    .cursor_pointer()
                    .hover(move |s| {
                        if active {
                            s
                        } else {
                            s.bg(hover).text_color(fg)
                        }
                    })
                    .keyboard_focusable(cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_web_slot(item, window, cx);
                    }))
                    .child(slot_short_label(item.art_kind()))
                    .when(has_pick, |pill| {
                        pill.child(Icon::new(IconName::Check).xsmall().text_color(primary))
                    })
            }));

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
        } else if let Some(images) = self.web_results[slot.index()].as_ref()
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
                            if this.web_results[slot.index()].is_none() {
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
