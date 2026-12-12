//! Step 2 preview & selective apply UI for [`super::MetadataFetcher`].

use super::*;

impl MetadataFetcher {
    pub(super) fn pick_slot_art(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let kind = ART_SLOTS[ix];
        let base_query = match &self.step {
            FetcherStep::Preview(b) if !b.title.is_empty() => b.title.clone(),
            _ => self.query_text(cx),
        };
        let query = match self.selected_system_name(cx) {
            Some(sys)
                if self.existing.emulated
                    && !base_query.is_empty()
                    && !base_query
                        .to_ascii_lowercase()
                        .contains(&sys.to_ascii_lowercase()) =>
            {
                format!("{base_query} {sys}")
            }
            _ => base_query,
        };
        let start_web =
            !self.has_sgdb && !matches!(kind, ArtKind::Cover | ArtKind::Wide | ArtKind::Background);
        let picker = cx.new(|cx| {
            let mut p = ArtPicker::for_sideload(kind, &query, window, cx);
            if start_web {
                p.set_source(ArtSource::Web, cx);
            }
            p
        });
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.slot_picker_sub = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ArtPickerEvent, _, cx| {
                if let ArtPickerEvent::Picked(url) = event
                    && let FetcherStep::Preview(bundle) = &mut this.step
                {
                    bundle.art[ix] = Some(FetchedArt {
                        url: url.clone(),
                        source: "Picked",
                    });
                    this.art_checks[ix] = true;
                }
                this.slot_picker = None;
                this.slot_picker_sub = None;
                cx.notify();
            },
        ));
        self.slot_picker = Some((ix, picker));
        cx.notify();
    }

    fn render_field_check(
        &self,
        id: &'static str,
        label: SharedString,
        value: String,
        checked: bool,
        on_toggle: impl Fn(&mut Self, bool) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = if checked {
            theme.primary.opacity(0.5)
        } else {
            hairline_color(cx)
        };
        let bg = if checked {
            theme.primary.opacity(0.08)
        } else {
            theme.secondary.opacity(0.42)
        };
        h_flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(Checkbox::new(id).checked(checked).on_change(cx.listener(
                move |this, on: &bool, _, cx| {
                    on_toggle(this, *on);
                    cx.notify();
                },
            )))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(0.08))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child(value),
                    ),
            )
            .into_any_element()
    }

    fn render_art_tile(
        &self,
        ix: usize,
        bundle: &ResolvedBundle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = ART_SLOTS[ix];
        let asset = bundle.art[ix].as_ref();
        let checked = self.art_checks[ix] && asset.is_some();
        let preview_h = rems(3.8);
        let px_w = physical_width(rems(6.5), window);
        let loaded_art = asset.and_then(|a| {
            art_img(
                &a.url,
                px_w,
                matches!(kind, ArtKind::Logo | ArtKind::Icon),
                cx,
            )
        });
        let theme = cx.theme();
        let border = if checked {
            theme.primary.opacity(0.6)
        } else {
            hairline_color(cx)
        };
        let bg = if checked {
            theme.primary.opacity(0.10)
        } else {
            theme.secondary.opacity(0.45)
        };

        let preview = match (asset, loaded_art) {
            (Some(_), Some(img)) => img
                .w_full()
                .h(preview_h)
                .rounded_md()
                .object_fit(if matches!(kind, ArtKind::Logo | ArtKind::Icon) {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                })
                .into_any_element(),
            (Some(_), None) => div()
                .w_full()
                .h(preview_h)
                .rounded_md()
                .bg(theme.muted)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Image)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .into_any_element(),
            (None, _) => v_flex()
                .w_full()
                .h(preview_h)
                .rounded_md()
                .bg(theme.muted.opacity(0.6))
                .items_center()
                .justify_center()
                .gap_1()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::Globe).small())
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("library.edit.action_find")),
                )
                .into_any_element(),
        };

        let hover_border = theme.primary.opacity(0.55);
        let tile = v_flex()
            .id(SharedString::from(format!("meta-art-tile-{ix}")))
            .flex_1()
            .min_w_0()
            .p_1p5()
            .gap_1p5()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border))
            .keyboard_focusable(cx)
            .child(preview)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(slot_short_label(kind)),
                    )
                    .child(if checked {
                        h_flex()
                            .items_center()
                            .gap_1()
                            .when_some(asset, |r, a| {
                                r.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(a.source),
                                )
                            })
                            .child(
                                Icon::new(IconName::Check)
                                    .xsmall()
                                    .text_color(theme.primary),
                            )
                            .into_any_element()
                    } else if let Some(a) = asset {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(a.source)
                            .into_any_element()
                    } else {
                        Icon::new(IconName::Search)
                            .xsmall()
                            .text_color(theme.muted_foreground)
                            .into_any_element()
                    }),
            );

        let has_asset = asset.is_some();
        tile.on_click(cx.listener(move |this, _, window, cx| {
            if has_asset {
                this.art_checks[ix] = !this.art_checks[ix];
                cx.notify();
            } else {
                this.pick_slot_art(ix, window, cx);
            }
        }))
        .into_any_element()
    }

    pub(super) fn render_preview_step(
        &self,
        bundle: &ResolvedBundle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = cx.theme().primary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let selected = self.selected_count(bundle);
        let f = self.field_checks;

        let banner = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(primary.opacity(0.08))
            .border_1()
            .border_color(primary.opacity(0.35))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(0.1))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(bundle.title.clone()),
                            )
                            .when_some(bundle.year, |r, y| r.child(tag_pill(y.to_string(), cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(bundle.source_label.clone()),
                    ),
            );

        let mut meta_rows: Vec<AnyElement> = Vec::new();
        if !bundle.title.is_empty() {
            meta_rows.push(self.render_field_check(
                "meta-chk-title",
                t("library.edit.field.title"),
                bundle.title.clone(),
                f.title,
                |this, on| this.field_checks.title = on,
                cx,
            ));
        }
        if let Some(dev) = &bundle.developer {
            meta_rows.push(self.render_field_check(
                "meta-chk-dev",
                t("library.metadata.developer"),
                dev.clone(),
                f.developer,
                |this, on| this.field_checks.developer = on,
                cx,
            ));
        }
        if self.mode == FetcherMode::EditGame
            && let Some(pub_name) = &bundle.publisher
        {
            meta_rows.push(self.render_field_check(
                "meta-chk-pub",
                t("library.metadata.publisher"),
                pub_name.clone(),
                f.publisher,
                |this, on| this.field_checks.publisher = on,
                cx,
            ));
        }
        if self.mode == FetcherMode::Sideload
            && let Some(date) = &bundle.release_date
        {
            meta_rows.push(self.render_field_check(
                "meta-chk-date",
                t("library.sideload.field.release_date"),
                date.clone(),
                f.release_date,
                |this, on| this.field_checks.release_date = on,
                cx,
            ));
        }
        if !bundle.genres.is_empty() {
            meta_rows.push(self.render_field_check(
                "meta-chk-genres",
                t("library.sideload.field.genres"),
                bundle.genres.join(", "),
                f.genres,
                |this, on| this.field_checks.genres = on,
                cx,
            ));
        }
        if let Some(app_id) = bundle.steam_app_id {
            meta_rows.push(self.render_field_check(
                "meta-chk-steam-link",
                t("library.meta_fetch.link_steam"),
                format!("#{app_id}"),
                f.link_steam,
                |this, on| this.field_checks.link_steam = on,
                cx,
            ));
        }
        if let Some(igdb_id) = bundle.igdb_id {
            meta_rows.push(self.render_field_check(
                "meta-chk-igdb-link",
                t("library.meta_fetch.link_igdb"),
                format!("#{igdb_id}"),
                f.link_igdb,
                |this, on| this.field_checks.link_igdb = on,
                cx,
            ));
        }

        let mut meta_grid = v_flex().w_full().gap_1p5();
        let mut iter = meta_rows.into_iter();
        while let Some(left) = iter.next() {
            let mut row = h_flex()
                .w_full()
                .gap_2()
                .child(div().flex_1().min_w_0().child(left));
            if let Some(right) = iter.next() {
                row = row.child(div().flex_1().min_w_0().child(right));
            }
            meta_grid = meta_grid.child(row);
        }

        let slots = self.mode.slot_indices();
        let art_row = if slots.len() == 6 {
            v_flex()
                .w_full()
                .gap_2()
                .child(
                    h_flex().w_full().gap_2().children(
                        slots[0..3]
                            .iter()
                            .map(|&ix| self.render_art_tile(ix, bundle, window, cx)),
                    ),
                )
                .child(
                    h_flex().w_full().gap_2().children(
                        slots[3..6]
                            .iter()
                            .map(|&ix| self.render_art_tile(ix, bundle, window, cx)),
                    ),
                )
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .gap_2()
                .children(
                    slots
                        .iter()
                        .map(|&ix| self.render_art_tile(ix, bundle, window, cx)),
                )
                .into_any_element()
        };

        let apply_label = t_args(
            "library.meta_fetch.apply_count",
            &[("count", &selected.to_string())],
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(banner)
            .when(!bundle.title.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(t("library.meta_fetch.section_details")),
                        )
                        .child(meta_grid),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("library.meta_fetch.section_artwork")),
                    )
                    .child(art_row),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline_color(cx))
                    .child(
                        Button::new("meta-fetch-other-matches")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::ChevronLeft)
                            .label(t("library.meta_fetch.other_matches"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step = FetcherStep::Search;
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("meta-fetch-cancel-preview")
                                    .small()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MetadataFetchEvent::Cancelled);
                                    })),
                            )
                            .child(
                                Button::new("meta-fetch-apply")
                                    .primary()
                                    .small()
                                    .rounded_full()
                                    .icon(IconName::Check)
                                    .label(apply_label)
                                    .disabled(selected == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.apply_selected(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
