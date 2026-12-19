//! GPUI rendering for [`super::EditGameDialog`]: segmented Artwork / Details
//! tabs, 2x3 visual artwork cards, and capsule details form.

use super::*;

impl EditGameDialog {
    fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let tabs = CapsuleTabs::new("edit-game-tabs")
            .selected_index(usize::from(self.tab == EditTab::Details))
            .child(
                CapsuleTab::new(t("library.edit.tab.artwork"))
                    .icon(IconName::Image)
                    .debug_selector("edit-tab-Artwork"),
            )
            .child(
                CapsuleTab::new(t("library.edit.tab.details"))
                    .icon(IconName::Tags)
                    .debug_selector("edit-tab-Details"),
            )
            .on_click(cx.listener(|this, ix, _, cx| {
                this.tab = if *ix == 0 {
                    EditTab::Artwork
                } else {
                    EditTab::Details
                };
                cx.notify();
            }));
        let dl_bg = c.primary.opacity(0.16);
        let download_btn = div()
            .id("edit-download-metadata")
            .px_3()
            .py(rems(0.28))
            .rounded_full()
            .bg(dl_bg)
            .border_1()
            .border_color(c.primary.opacity(0.5))
            .cursor_pointer()
            .hover(move |s| s.bg(c.primary.opacity(0.24)))
            .keyboard_focusable(cx)
            .on_click(cx.listener(|this, _, w, cx| this.open_fetcher(w, cx)))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::Sparkles).xsmall().text_color(c.primary))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(legible(c.fg, &[dl_bg, c.bg], TEXT_CONTRAST, cx))
                            .child(t("library.meta_fetch.button")),
                    ),
            );
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(tabs)
            .child(download_btn)
            .into_any_element()
    }

    fn render_art_card(
        &self,
        kind: ArtKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, name, (label, tip), ix) = (
            UiColors::of(cx),
            kind_name(kind),
            slot_text(kind),
            Self::slot_index(kind),
        );
        let is_custom = self.art[ix]
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let url = self.effective_art(kind);
        let keep_alpha = matches!(kind, ArtKind::Logo | ArtKind::Icon);
        let fit = if matches!(
            kind,
            ArtKind::Cover | ArtKind::Logo | ArtKind::Icon | ArtKind::Square
        ) {
            ObjectFit::Contain
        } else {
            ObjectFit::Cover
        };
        let preview: AnyElement = match url
            .and_then(|u| art_img(u, physical_width(rems(10.0), window), keep_alpha, cx))
        {
            Some(img) => img
                .size_full()
                .rounded_md()
                .object_fit(fit)
                .into_any_element(),
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(c.muted)
                .child(Icon::new(IconName::Image).small())
                .into_any_element(),
        };
        let badge = if is_custom {
            Some(Pill::tonal(
                t("library.edit.badge_custom"),
                PillTone::Primary,
            ))
        } else {
            url.map(|_| Pill::neutral(t("library.edit.badge_store")))
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .p_2()
            .gap_2()
            .rounded_xl()
            .bg(if is_custom {
                c.primary.opacity(0.05)
            } else {
                c.secondary.opacity(0.45)
            })
            .border_1()
            .border_color(if is_custom {
                c.primary.opacity(0.45)
            } else {
                c.hairline
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(label),
                            )
                            .child(info_tip(format!("edit-art-{name}"), tip, cx)),
                    )
                    .when_some(badge, |r, b| r.child(b)),
            )
            .child(
                div()
                    .w_full()
                    .h(rems(5.0))
                    .p_1()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(c.muted_bg.opacity(0.85))
                    .border_1()
                    .border_color(c.hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(preview),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("find-{name}")))
                            .small()
                            .rounded_full()
                            .flex_1()
                            .icon(IconName::Globe)
                            .label(t("library.edit.action_find"))
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.find_art(kind, w, cx)),
                            ),
                    )
                    .child(
                        icon_btn(
                            SharedString::from(format!("browse-{name}")),
                            IconName::FolderOpen,
                            t("library.common.browse"),
                            cx.listener(move |this, _, w, cx| this.browse(kind, w, cx)),
                        )
                        .with_variant(CapsuleBtnVariant::Outline)
                        .with_compact(),
                    )
                    .when(is_custom, |row| {
                        row.child(
                            icon_btn(
                                SharedString::from(format!("clear-{name}")),
                                IconName::Close,
                                t("library.edit.action_clear"),
                                cx.listener(move |this, _, _, cx| {
                                    this.art[ix] = None;
                                    cx.notify();
                                }),
                            )
                            .with_compact(),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_artwork_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (c, cover_w) = (UiColors::of(cx), rems(2.4));
        let cover_img = self
            .effective_art(ArtKind::Cover)
            .and_then(|u| art_img(u, physical_width(cover_w, window), false, cx));
        let mini_cover = div()
            .w(cover_w)
            .h(rems(3.5))
            .flex_shrink_0()
            .rounded_md()
            .overflow_hidden()
            .bg(c.muted_bg)
            .border_1()
            .border_color(c.hairline)
            .flex()
            .items_center()
            .justify_center()
            .child(match cover_img {
                Some(img) => img
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => Icon::new(IconName::Image)
                    .small()
                    .text_color(c.muted)
                    .into_any_element(),
            });
        let steam_badge = self
            .pending_steam_link
            .or(self.linked_steam_app)
            .map(|id| Pill::tonal(format!("Steam #{id}").into(), PillTone::Info));
        let identity = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .p_2p5()
            .rounded_xl()
            .bg(c.secondary.opacity(0.45))
            .border_1()
            .border_color(c.hairline)
            .child(mini_cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(t("library.edit.field.title")),
                            )
                            .when_some(steam_badge, |r, b| r.child(b)),
                    )
                    .child(capsule_input(&self.title, None, true, true, window, cx)),
            );
        v_flex()
            .w_full()
            .gap_3()
            .child(identity)
            .children(ART_SLOTS.chunks(3).map(|row| {
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .children(row.iter().map(|&k| self.render_art_card(k, window, cx)))
            }))
            .into_any_element()
    }

    fn render_details_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fields = [
            (
                t("library.metadata.developer"),
                Some(("edit-meta-help", t("library.metadata.help"))),
                &self.developer,
            ),
            (t("library.metadata.publisher"), None, &self.publisher),
            (
                t("library.sideload.field.genres"),
                Some(("edit-meta-genres", t("library.metadata.genres"))),
                &self.genres,
            ),
        ];
        v_flex()
            .w_full()
            .gap_3p5()
            .children(fields.into_iter().map(|(label, tip, input)| {
                field_block(
                    label,
                    tip,
                    capsule_input(input, None, false, true, window, cx).into_any_element(),
                    cx,
                )
                .w_full()
            }))
            .into_any_element()
    }
}

impl Render for EditGameDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("edit-game-art").child(picker.clone());
        }
        if let Some(fetcher) = &self.fetcher {
            return v_flex().id("edit-game-fetcher").child(fetcher.clone());
        }
        let body = match self.tab {
            EditTab::Artwork => self.render_artwork_tab(window, cx),
            EditTab::Details => self.render_details_tab(window, cx),
        };
        v_flex()
            .image_cache(self.images.clone())
            .id("edit-game-form")
            .gap_3p5()
            .child(self.render_top_bar(cx))
            .child(body)
            .child(footer_bar(
                Some(
                    ghost_btn(
                        "edit-game-reset",
                        t("library.edit.reset"),
                        cx.listener(|this, _, w, cx| this.reset(w, cx)),
                    )
                    .with_icon(IconName::RotateCcw)
                    .with_disabled(!self.has_overrides && !self.is_changed(cx))
                    .into_any_element(),
                ),
                vec![
                    close_modal_button("edit-game-cancel", t("library.common.cancel")),
                    primary_btn(
                        "edit-game-save",
                        t("library.common.save"),
                        cx.listener(|this, _, w, cx| this.save(w, cx)),
                    )
                    .into_any_element(),
                ],
                cx,
            ))
    }
}
