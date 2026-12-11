//! GPUI rendering for [`super::EditGameDialog`]: segmented Artwork / Details
//! tabs, 2x3 visual artwork cards, and capsule details form.

use super::*;

impl EditGameDialog {
    fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let active_bg = theme.primary.opacity(0.16);
        let active_border = theme.primary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover = theme.secondary_hover;
        let primary = theme.primary;

        let tab_pill = |tab: EditTab, icon: IconName, label: SharedString| {
            let active = self.tab == tab;
            div()
                .id(SharedString::from(format!("edit-tab-{tab:?}")))
                .px_3()
                .py(rems(0.24))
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
                .cursor_pointer()
                .hover(move |s| if active { s } else { s.bg(hover) })
                .keyboard_focusable(cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(icon).xsmall().text_color(if active {
                            primary
                        } else {
                            muted
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(if active { fg } else { muted })
                                .child(label),
                        ),
                )
        };

        let tabs = h_flex()
            .p(rems(0.18))
            .gap(rems(0.16))
            .rounded_full()
            .bg(theme.secondary.opacity(0.55))
            .border_1()
            .border_color(hairline_color(cx))
            .child(tab_pill(
                EditTab::Artwork,
                IconName::Image,
                t("library.edit.tab.artwork"),
            ))
            .child(tab_pill(
                EditTab::Details,
                IconName::Tags,
                t("library.edit.tab.details"),
            ));

        let dl_bg = theme.primary.opacity(0.16);
        let download_btn = div()
            .id("edit-download-metadata")
            .px_3()
            .py(rems(0.28))
            .rounded_full()
            .bg(dl_bg)
            .border_1()
            .border_color(theme.primary.opacity(0.5))
            .cursor_pointer()
            .hover(move |s| s.bg(primary.opacity(0.24)))
            .keyboard_focusable(cx)
            .on_click(cx.listener(|this, _, window, cx| this.open_fetcher(window, cx)))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(Icon::new(IconName::Sparkles).xsmall().text_color(primary))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(legible(fg, &[dl_bg, theme.background], TEXT_CONTRAST, cx))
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
        let name = kind_name(kind);
        let (label, tip) = slot_text(kind);
        let ix = Self::slot_index(kind);
        let is_custom = self.art[ix]
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let url = self.effective_art(kind);

        let well_h = rems(5.0);
        let px_w = physical_width(rems(10.0), window);
        let keep_alpha = matches!(kind, ArtKind::Logo | ArtKind::Icon);
        let fit = if matches!(
            kind,
            ArtKind::Cover | ArtKind::Logo | ArtKind::Icon | ArtKind::Square
        ) {
            ObjectFit::Contain
        } else {
            ObjectFit::Cover
        };

        let loaded_img = url.and_then(|u| art_img(u, px_w, keep_alpha, cx));
        let theme = cx.theme();
        let preview: AnyElement = match loaded_img {
            Some(img) => img
                .size_full()
                .rounded_md()
                .object_fit(fit)
                .into_any_element(),
            None => v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_1()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::Image).small())
                .into_any_element(),
        };

        let badge = if is_custom {
            let bg = theme.primary.opacity(0.16);
            Some(
                div()
                    .px_1p5()
                    .py(rems(0.04))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
                    .text_xs()
                    .font_semibold()
                    .text_color(legible(
                        theme.primary,
                        &[bg, theme.background],
                        TEXT_CONTRAST,
                        cx,
                    ))
                    .child(t("library.edit.badge_custom")),
            )
        } else if url.is_some() {
            Some(
                div()
                    .px_1p5()
                    .py(rems(0.04))
                    .rounded_full()
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(hairline_color(cx))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t("library.edit.badge_store")),
            )
        } else {
            None
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .p_2()
            .gap_2()
            .rounded_xl()
            .bg(if is_custom {
                theme.primary.opacity(0.05)
            } else {
                theme.secondary.opacity(0.45)
            })
            .border_1()
            .border_color(if is_custom {
                theme.primary.opacity(0.45)
            } else {
                hairline_color(cx)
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
                                    .text_color(theme.foreground)
                                    .child(label),
                            )
                            .child(info_tip(format!("edit-art-{name}"), tip, cx)),
                    )
                    .when_some(badge, |r, b| r.child(b)),
            )
            .child(
                div()
                    .w_full()
                    .h(well_h)
                    .p_1()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(theme.muted.opacity(0.85))
                    .border_1()
                    .border_color(hairline_color(cx))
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
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.find_art(kind, window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("browse-{name}")))
                            .small()
                            .compact()
                            .rounded_full()
                            .icon(IconName::FolderOpen)
                            .tooltip(t("library.common.browse"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browse(kind, window, cx)
                            })),
                    )
                    .when(is_custom, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("clear-{name}")))
                                .ghost()
                                .small()
                                .compact()
                                .rounded_full()
                                .icon(IconName::Close)
                                .tooltip(t("library.edit.action_clear"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.art[ix] = None;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_artwork_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let cover_w = rems(2.4);
        let cover_h = rems(3.5);
        let cover_img = self
            .effective_art(ArtKind::Cover)
            .and_then(|u| art_img(u, physical_width(cover_w, window), false, cx));
        let theme = cx.theme();
        let mini_cover = div()
            .w(cover_w)
            .h(cover_h)
            .flex_shrink_0()
            .rounded_md()
            .overflow_hidden()
            .bg(theme.muted)
            .border_1()
            .border_color(hairline_color(cx))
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
                    .text_color(theme.muted_foreground)
                    .into_any_element(),
            });

        let steam_badge = self.pending_steam_link.or(self.linked_steam_app).map(|id| {
            let bg = theme.info.opacity(0.14);
            div()
                .px_2()
                .py(rems(0.05))
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(theme.info.opacity(0.4))
                .text_xs()
                .font_semibold()
                .text_color(legible(
                    theme.info,
                    &[bg, theme.background],
                    TEXT_CONTRAST,
                    cx,
                ))
                .child(format!("Steam #{id}"))
        });

        let identity = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .p_2p5()
            .rounded_xl()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(hairline_color(cx))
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
                                    .text_color(theme.foreground)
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
            .child(
                h_flex().w_full().gap_2p5().children(
                    ART_SLOTS[0..3]
                        .iter()
                        .map(|&k| self.render_art_card(k, window, cx)),
                ),
            )
            .child(
                h_flex().w_full().gap_2p5().children(
                    ART_SLOTS[3..6]
                        .iter()
                        .map(|&k| self.render_art_card(k, window, cx)),
                ),
            )
            .into_any_element()
    }

    fn render_details_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let field_row = |label: SharedString,
                         tip: Option<(&'static str, SharedString)>,
                         input: &Entity<InputState>| {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(label),
                        )
                        .when_some(tip, |r, (id, text)| r.child(info_tip(id, text, cx))),
                )
                .child(capsule_input(input, None, false, true, window, cx))
        };

        v_flex()
            .w_full()
            .gap_3p5()
            .child(field_row(
                t("library.metadata.developer"),
                Some(("edit-meta-help", t("library.metadata.help"))),
                &self.developer,
            ))
            .child(field_row(
                t("library.metadata.publisher"),
                None,
                &self.publisher,
            ))
            .child(field_row(
                t("library.sideload.field.genres"),
                Some(("edit-meta-genres", t("library.metadata.genres"))),
                &self.genres,
            ))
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
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline_color(cx))
                    .child(
                        Button::new("edit-game-reset")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::RotateCcw)
                            .label(t("library.edit.reset"))
                            .disabled(!self.has_overrides && !self.is_changed(cx))
                            .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("edit-game-cancel")
                                    .small()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("edit-game-save")
                                    .primary()
                                    .small()
                                    .rounded_full()
                                    .label(t("library.common.save"))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
