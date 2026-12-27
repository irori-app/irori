//! Step 2 preview & selective apply UI for [`super::MetadataFetcher`].

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::super::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent};
use super::super::{
    CapsuleBtnExt as _, footer_bar, ghost_btn, icon_btn, muted_xs, outline_btn, primary_btn,
};
use super::ui::{image_placeholder, slot_short_label, tag_pill};
use super::{
    ART_SLOTS, FetchedArt, FetcherStep, MetadataFetchEvent, MetadataFetcher, ResolvedBundle,
};

type FieldToggleFn = fn(&mut MetadataFetcher, bool);

impl MetadataFetcher {
    pub(super) fn pick_slot_art(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&kind) = ART_SLOTS.get(ix) else {
            return;
        };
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
        let game_id = self.existing.game_id.clone();
        let picker = cx.new(|cx| ArtPicker::for_game(kind, game_id.as_ref(), &query, window, cx));
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.slot_picker_sub = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ArtPickerEvent, window, cx| {
                if let ArtPickerEvent::Picked(url) = event
                    && let FetcherStep::Preview(bundle) = &mut this.step
                    && let Some(slot) = bundle.art.get_mut(ix)
                {
                    *slot = Some(FetchedArt::new(url.clone(), t("library.meta_fetch.picked")));
                    if let Some(chk) = this.art_checks.get_mut(ix) {
                        *chk = true;
                    }
                }
                this.slot_picker = None;
                this.slot_picker_sub = None;
                this.focus.focus(window, cx);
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
        on_toggle: FieldToggleFn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover_border = c.primary.opacity(0.55);
        h_flex()
            .id(SharedString::from(format!("{id}-card")))
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded_lg()
            .border_1()
            .border_color(if checked {
                c.primary.opacity(0.5)
            } else {
                c.hairline
            })
            .bg(if checked {
                c.primary.opacity(0.08)
            } else {
                c.secondary.opacity(0.42)
            })
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border))
            .keyboard_focusable(cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                on_toggle(this, !checked);
                cx.notify();
            }))
            .child(Checkbox::new(id).checked(checked).on_change(cx.listener(
                move |this, on: &bool, _, cx| {
                    cx.stop_propagation();
                    on_toggle(this, *on);
                    cx.notify();
                },
            )))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(0.08))
                    .child(muted_xs(label, cx).font_semibold())
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_medium()
                            .text_color(c.fg)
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
        let Some(&kind) = ART_SLOTS.get(ix) else {
            return div().into_any_element();
        };
        let asset = bundle.art.get(ix).and_then(Option::as_ref);
        let checked = self.art_checks.get(ix).copied().unwrap_or(false) && asset.is_some();
        let keep_alpha = matches!(kind, ArtKind::Logo | ArtKind::Icon);
        let contain_fit = keep_alpha || matches!(kind, ArtKind::Cover | ArtKind::Square);
        let preview_h = if matches!(kind, ArtKind::Cover | ArtKind::Square) {
            rems(4.8)
        } else {
            rems(3.8)
        };
        let px_w = physical_width(rems(6.5), window);
        let loaded = asset.and_then(|a| art_img(&a.url, px_w, keep_alpha, cx));
        let c = UiColors::of(cx);

        let preview = match (asset, loaded) {
            (Some(_), Some(img)) => div()
                .w_full()
                .h(preview_h)
                .rounded_md()
                .overflow_hidden()
                .bg(c.muted_bg)
                .child(img.size_full().object_fit(if contain_fit {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                }))
                .into_any_element(),
            (Some(_), None) => image_placeholder(cx)
                .w_full()
                .h(preview_h)
                .rounded_md()
                .bg(c.muted_bg)
                .into_any_element(),
            (None, _) => v_flex()
                .w_full()
                .h(preview_h)
                .rounded_md()
                .bg(c.muted_bg.opacity(0.6))
                .items_center()
                .justify_center()
                .gap_1()
                .text_color(c.muted)
                .child(Icon::new(IconName::Globe).small())
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("library.edit.action_find")),
                )
                .into_any_element(),
        };

        let hover_border = c.primary.opacity(0.55);
        let trailing: AnyElement = match asset {
            Some(a) => h_flex()
                .items_center()
                .gap_1()
                .child(div().text_xs().text_color(c.muted).child(a.source.clone()))
                .child(
                    icon_btn(
                        SharedString::from(format!("meta-art-swap-{ix}")),
                        IconName::Search,
                        t("library.meta_fetch.swap_art"),
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.pick_slot_art(ix, window, cx);
                        }),
                    )
                    .with_size(gpui_kit::component::Size::XSmall),
                )
                .when(checked, |r| {
                    r.child(Icon::new(IconName::Check).xsmall().text_color(c.primary))
                })
                .into_any_element(),
            None => Icon::new(IconName::Search)
                .xsmall()
                .text_color(c.muted)
                .into_any_element(),
        };
        let has_asset = asset.is_some();

        v_flex()
            .id(SharedString::from(format!("meta-art-tile-{ix}")))
            .flex_1()
            .min_w_0()
            .p_1p5()
            .gap_1p5()
            .rounded_lg()
            .border_1()
            .border_color(if checked {
                c.primary.opacity(0.6)
            } else {
                c.hairline
            })
            .bg(if checked {
                c.primary.opacity(0.10)
            } else {
                c.secondary.opacity(0.45)
            })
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
                            .text_color(c.fg)
                            .child(slot_short_label(kind)),
                    )
                    .child(trailing),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if has_asset {
                    if let Some(chk) = this.art_checks.get_mut(ix) {
                        *chk = !*chk;
                    }
                    cx.notify();
                } else {
                    this.pick_slot_art(ix, window, cx);
                }
            }))
            .into_any_element()
    }

    fn render_description_check(
        &self,
        bundle: &ResolvedBundle,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let d = bundle
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let c = UiColors::of(cx);
        let checked = self.field_checks.description;
        let hover_border = c.primary.opacity(0.55);
        let expanded = self.desc_expanded;
        let is_long = d.chars().count() > 220;
        Some(
            h_flex()
                .id("meta-chk-desc-card")
                .w_full()
                .items_start()
                .gap_2p5()
                .px_2p5()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(if checked {
                    c.primary.opacity(0.5)
                } else {
                    c.hairline
                })
                .bg(if checked {
                    c.primary.opacity(0.08)
                } else {
                    c.secondary.opacity(0.42)
                })
                .cursor_pointer()
                .hover(move |s| s.border_color(hover_border))
                .keyboard_focusable(cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.field_checks.description = !checked;
                    cx.notify();
                }))
                .child(
                    Checkbox::new("meta-chk-desc")
                        .checked(checked)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            cx.stop_propagation();
                            this.field_checks.description = *on;
                            cx.notify();
                        })),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(rems(0.08))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    muted_xs(t("library.meta_fetch.field_description"), cx)
                                        .font_semibold(),
                                )
                                .when(is_long, |row| {
                                    row.child(
                                        icon_btn(
                                            "meta-desc-toggle",
                                            if expanded {
                                                IconName::ChevronUp
                                            } else {
                                                IconName::ChevronDown
                                            },
                                            if expanded {
                                                t("library.sideload.hide")
                                            } else {
                                                t("library.edit.tab.details")
                                            },
                                            cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.desc_expanded = !this.desc_expanded;
                                                cx.notify();
                                            }),
                                        )
                                        .with_size(gpui_kit::component::Size::XSmall),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .when(!expanded, |el| el.line_clamp(4))
                                .text_xs()
                                .text_color(c.fg)
                                .child(d.to_owned()),
                        ),
                )
                .into_any_element(),
        )
    }

    fn metadata_checks(&self, bundle: &ResolvedBundle, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.field_checks;
        let mut meta_rows = Vec::new();
        let mut push = |id, label, value: Option<String>, checked, set: FieldToggleFn| {
            if let Some(val) = value {
                meta_rows.push(self.render_field_check(id, label, val, checked, set, cx));
            }
        };
        push(
            "meta-chk-title",
            t("library.edit.field.title"),
            (bundle.wiki_url.is_none() && !bundle.title.is_empty()).then(|| bundle.title.clone()),
            f.title,
            |this, on| this.field_checks.title = on,
        );
        push(
            "meta-chk-dev",
            t("library.metadata.developer"),
            bundle.developer.clone(),
            f.developer,
            |this, on| this.field_checks.developer = on,
        );
        push(
            "meta-chk-pub",
            t("library.metadata.publisher"),
            bundle.publisher.clone(),
            f.publisher,
            |this, on| this.field_checks.publisher = on,
        );
        push(
            "meta-chk-date",
            t("library.sideload.field.release_date"),
            bundle.release_date.clone(),
            f.release_date,
            |this, on| this.field_checks.release_date = on,
        );
        push(
            "meta-chk-genres",
            t("library.sideload.field.genres"),
            (!bundle.genres.is_empty()).then(|| bundle.genres.join(", ")),
            f.genres,
            |this, on| this.field_checks.genres = on,
        );
        push(
            "meta-chk-series",
            t("library.meta_fetch.field_series"),
            bundle.series.clone(),
            f.series,
            |this, on| this.field_checks.series = on,
        );
        push(
            "meta-chk-themes",
            t("library.meta_fetch.field_themes"),
            (!bundle.themes.is_empty()).then(|| bundle.themes.join(", ")),
            f.themes,
            |this, on| this.field_checks.themes = on,
        );
        push(
            "meta-chk-screenshots",
            t("game.info.tab_screenshots"),
            (!bundle.screenshots.is_empty()).then(|| bundle.screenshots.len().to_string()),
            f.screenshots,
            |this, on| this.field_checks.screenshots = on,
        );
        meta_rows
    }
    pub(super) fn render_preview_step(
        &self,
        bundle: &ResolvedBundle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let selected = self.selected_count(bundle);

        let banner = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(c.primary.opacity(0.08))
            .border_1()
            .border_color(c.primary.opacity(0.35))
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
                                    .text_color(c.fg)
                                    .child(bundle.title.clone()),
                            )
                            .when_some(bundle.year, |r, y| r.child(tag_pill(y.to_string()))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(bundle.source_label.clone()),
                    ),
            );

        let meta_rows = self.metadata_checks(bundle, cx);
        let desc_row = self.render_description_check(bundle, cx);

        let mut meta_grid = v_flex().w_full().gap_1p5();
        let mut iter = meta_rows.into_iter();
        while let Some(left) = iter.next() {
            meta_grid = meta_grid.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(left))
                    .when_some(iter.next(), |r, right| {
                        r.child(div().flex_1().min_w_0().child(right))
                    }),
            );
        }
        if !bundle.screenshots.is_empty() {
            let mut strip = h_flex().w_full().gap_2();
            for url in bundle.screenshots.iter().take(3) {
                if let Some(image) = art_img(url, physical_width(rems(10.), window), false, cx) {
                    strip = strip.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(rems(5.))
                            .rounded_md()
                            .overflow_hidden()
                            .child(image.size_full().object_fit(ObjectFit::Cover)),
                    );
                }
            }
            meta_grid = meta_grid.child(strip);
        }
        if let Some(desc) = desc_row {
            meta_grid = meta_grid.child(desc);
        }

        let art_row = v_flex()
            .w_full()
            .gap_2()
            .children(self.mode.slot_indices().chunks(3).map(|chunk| {
                h_flex().w_full().gap_2().children(
                    chunk
                        .iter()
                        .map(|&ix| self.render_art_tile(ix, bundle, window, cx)),
                )
            }));

        let section = |title: SharedString, body: AnyElement| {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(muted_xs(title, cx).font_semibold())
                .child(body)
        };

        let apply_label = t_args(
            "library.meta_fetch.apply_count",
            &[("count", &selected.to_string())],
        );
        let footer = footer_bar(
            Some(
                ghost_btn(
                    "meta-fetch-other-matches",
                    t("library.meta_fetch.other_matches"),
                    cx.listener(|this, _, _, cx| {
                        this.step = FetcherStep::Search;
                        cx.notify();
                    }),
                )
                .with_icon(IconName::ChevronLeft)
                .into_any_element(),
            ),
            vec![
                outline_btn(
                    "meta-fetch-cancel-preview",
                    t("library.common.cancel"),
                    cx.listener(|_, _, _, cx| cx.emit(MetadataFetchEvent::Cancelled)),
                )
                .into_any_element(),
                primary_btn(
                    "meta-fetch-apply",
                    apply_label,
                    cx.listener(|this, _, _, cx| this.apply_selected(cx)),
                )
                .with_icon(IconName::Check)
                .with_disabled(selected == 0)
                .into_any_element(),
            ],
            cx,
        )
        .w_full()
        .items_center();

        v_flex()
            .w_full()
            .gap_3()
            .child(banner.when_some(
                bundle.wiki_url.clone().or_else(|| {
                    bundle
                        .vndb_id
                        .as_ref()
                        .map(|id| format!("https://vndb.org/{id}"))
                }),
                |row, url| {
                    row.child(
                        ghost_btn(
                            "meta-open-source",
                            t("library.platform.browser"),
                            move |_, _, cx| cx.open_url(&url),
                        )
                        .with_icon(IconName::ExternalLink),
                    )
                },
            ))
            .when(!bundle.title.is_empty(), |col| {
                col.child(section(
                    t("library.meta_fetch.section_details"),
                    meta_grid.into_any_element(),
                ))
            })
            .when(bundle.wiki_url.is_none(), |col| {
                col.child(section(
                    t("library.meta_fetch.section_artwork"),
                    art_row.into_any_element(),
                ))
            })
            .child(footer)
            .into_any_element()
    }
}
