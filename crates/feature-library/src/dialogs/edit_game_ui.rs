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
        let media_btn = Button::new("edit-download-media")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Download)
            .label(t("library.scrape.button"))
            .tooltip(t("library.scrape.tooltip"))
            .on_click(cx.listener(|this, _, w, cx| {
                crate::dialogs::scrape::download_media_for_game(this.id.clone(), w, cx);
            }));
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(tabs)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(media_btn)
                    .child(download_btn),
            )
            .into_any_element()
    }

    fn render_art_card(
        &self,
        kind: ArtKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slot = match kind {
            ArtKind::Cover => ArtSlotKind::Cover,
            ArtKind::Square => ArtSlotKind::Square,
            ArtKind::Background => ArtSlotKind::Background,
            ArtKind::Wide => ArtSlotKind::Wide,
            ArtKind::Logo => ArtSlotKind::Logo,
            ArtKind::Icon => ArtSlotKind::Icon,
        };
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
                    .when(
                        is_custom || self.existing_cleared_art.contains(&slot),
                        |row| {
                            row.child(
                                icon_btn(
                                    SharedString::from(format!("clear-{name}")),
                                    IconName::Close,
                                    if is_custom {
                                        t("library.edit.action_clear")
                                    } else {
                                        t("library.edit.reset")
                                    },
                                    cx.listener(move |this, _, _, cx| {
                                        this.existing_cleared_art.remove(&slot);
                                        this.art[ix] = None;
                                        cx.notify();
                                    }),
                                )
                                .with_compact(),
                            )
                        },
                    ),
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
        let ss_video = backend(cx)
            .metadata
            .screenscraper_video_for(&self.id)
            .map(|p| p.to_string_lossy().into_owned());
        let (eff_video, video_origin, is_ss_video) =
            match (self.preview_video.as_deref(), ss_video.as_deref()) {
                (Some(v), _) => (Some(v), MediaOrigin::Custom, false),
                (None, Some(v)) => (Some(v), MediaOrigin::ScreenScraper, true),
                (None, None) => (None, MediaOrigin::Custom, false),
            };
        let entity = cx.entity().clone();
        let on_main: irori_ui::components::TrackSelectFn = Rc::new(move |next, _, cx: &mut App| {
            entity.update(cx, |this, cx| {
                this.preview_audio_main_track = next;
                cx.notify();
            });
        });
        let video_card = render_media_card(
            MediaCardSpec {
                id_prefix: "edit-preview-video",
                kind: MediaKind::Video,
                title: t("library.media.preview_video"),
                path: eff_video,
                origin: video_origin,
                probe: self.video_probe.info.as_ref(),
                poster: self.video_probe.poster.as_deref(),
                can_clear: eff_video.is_some(),
                tracks: &[],
                main_track: None,
                on_main_track: None,
            },
            cx.listener(|this, _, w, cx| this.browse_media(MediaKind::Video, false, w, cx)),
            None,
            cx.listener(move |this, _, _, cx| {
                if is_ss_video {
                    let (b, id) = (backend(cx), this.id.clone());
                    irori_ui::run(
                        cx,
                        async move { b.metadata.screenscraper_remove_game(id).await },
                    )
                    .detach();
                } else {
                    this.preview_video = None;
                }
                this.refresh_media_probes(cx);
                cx.notify();
            }),
            cx,
        );
        let audio_card = render_media_card(
            MediaCardSpec {
                id_prefix: "edit-preview-audio",
                kind: MediaKind::Audio,
                title: t("library.media.theme_music"),
                path: self.preview_audio.as_deref(),
                origin: MediaOrigin::Custom,
                probe: self.audio_probe.info.as_ref(),
                poster: None,
                can_clear: self.preview_audio.is_some(),
                tracks: &self.audio_probe.tracks,
                main_track: self.preview_audio_main_track.as_deref(),
                on_main_track: Some(on_main),
            },
            cx.listener(|this, _, w, cx| this.browse_media(MediaKind::Audio, false, w, cx)),
            Some(Box::new(cx.listener(|this, _, w, cx| {
                this.browse_media(MediaKind::Audio, true, w, cx)
            }))),
            cx.listener(|this, _, _, cx| {
                (this.preview_audio, this.preview_audio_main_track) = (None, None);
                this.refresh_media_probes(cx);
                cx.notify();
            }),
            cx,
        );
        let media_strip = v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(t("library.media.section_title")),
            )
            .children(render_ffmpeg_hint(
                self.ffmpeg_status,
                self.installing_ffmpeg,
                cx.listener(|this, _, w, cx| this.download_ffmpeg(w, cx)),
                cx,
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(video_card)
                    .child(audio_card),
            );
        let rem = window.rem_size();
        let max_h = (irori_ui::style::visible_size(window).height - rem * 14.).max(rem * 16.);
        let drop_bg = c.primary.opacity(0.06);
        let inner = v_flex()
            .id("edit-artwork-inner")
            .w_full()
            .pr_1p5()
            .gap_3()
            .drag_over::<gpui_kit::ExternalPaths>(move |s, _, _, _| s.bg(drop_bg))
            .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, _, cx| {
                this.handle_media_drop(paths.paths(), cx);
            }))
            .child(identity)
            .children(ART_SLOTS.chunks(3).map(|row| {
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .children(row.iter().map(|&k| self.render_art_card(k, window, cx)))
            }))
            .child(media_strip);
        irori_ui::style::max_h_scroll("edit-artwork-scroll", max_h, inner).into_any_element()
    }

    fn render_details_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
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
        let hidden = self.hide_from_home;
        let hide_row = h_flex()
            .id("edit-hide-from-home")
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(c.secondary.opacity(0.45))
            .border_1()
            .border_color(if hidden {
                c.primary.opacity(0.55)
            } else {
                c.hairline
            })
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.hide_from_home = !this.hide_from_home;
                cx.notify();
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(t("library.edit.hide_from_home")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("library.edit.hide_from_home_help")),
                    ),
            )
            .child(
                gpui_kit::component::switch::Switch::new("edit-hide-from-home-switch")
                    .checked(hidden)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.hide_from_home = *checked;
                        cx.notify();
                    })),
            );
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
            .child(hide_row)
            .into_any_element()
    }
}

impl Render for EditGameDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((_, picker)) = &self.picker {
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
