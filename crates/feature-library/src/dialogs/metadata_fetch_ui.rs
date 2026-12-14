//! GPUI presentation for [`super::metadata_fetch::MetadataFetcher`]:
//! Step 1 (search & pick candidate across Libretro / LaunchBox / Steam / IGDB /
//! SteamGridDB, with an inline console system picker in Emulator mode and an
//! inline Web images fallback when structured sources return no matches) and
//! Step 2 (Playnite-style preview with selectable metadata rows and artwork strip).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::select::Select;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems, transparent_black,
};
use irori_extras::web_images::WebImage;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::hairline_color;

use super::collection_look::capsule_input;
use super::metadata_fetch::web_fallback::WebSlot;
use super::metadata_fetch::{
    ART_SLOTS, Candidate, FetchSource, FetchedArt, FetcherMode, FetcherStep, MetadataFetchEvent,
    MetadataFetcher, ResolvedBundle,
};
use super::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent, ArtSource};

fn slot_short_label(kind: ArtKind) -> SharedString {
    t(match kind {
        ArtKind::Cover => "library.edit.slot.cover",
        ArtKind::Square => "library.edit.slot.square",
        ArtKind::Wide => "library.edit.slot.wide",
        ArtKind::Background => "library.edit.slot.background",
        ArtKind::Logo => "library.edit.slot.logo",
        ArtKind::Icon => "library.edit.slot.icon",
    })
}

fn source_label(source: FetchSource) -> SharedString {
    match source {
        FetchSource::All => t("library.art.source_all"),
        FetchSource::Libretro => "Libretro".into(),
        FetchSource::LaunchBox => "LaunchBox".into(),
        FetchSource::Steam => "Steam".into(),
        FetchSource::Igdb => "IGDB".into(),
        FetchSource::SteamGridDb => "SGDB".into(),
    }
}

fn source_badge(source: FetchSource, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tone = match source {
        FetchSource::Libretro | FetchSource::LaunchBox => theme.chart_5,
        FetchSource::Steam => theme.info,
        FetchSource::Igdb | FetchSource::SteamGridDb => theme.primary,
        FetchSource::All => theme.muted_foreground,
    };
    let bg = tone.opacity(0.16);
    div()
        .px_2()
        .py(rems(0.06))
        .rounded_full()
        .border_1()
        .border_color(tone.opacity(0.45))
        .bg(bg)
        .text_xs()
        .font_semibold()
        .text_color(legible(tone, &[bg, theme.background], TEXT_CONTRAST, cx))
        .child(source_label(source))
        .into_any_element()
}

fn tag_pill(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .px_2()
        .py(rems(0.06))
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(theme.secondary.opacity(0.65))
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
        .child(text.into())
        .into_any_element()
}

impl MetadataFetcher {
    fn render_source_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let options = self.available_sources();
        let theme = cx.theme();
        let active_bg = theme.primary.opacity(0.16);
        let active_border = theme.primary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover = theme.secondary_hover;

        h_flex()
            .flex_shrink_0()
            .p(rems(0.16))
            .gap(rems(0.15))
            .rounded_full()
            .bg(theme.secondary.opacity(0.55))
            .border_1()
            .border_color(hairline_color(cx))
            .children(options.into_iter().map(|src| {
                let active = self.source == src;
                let id = SharedString::from(format!("meta-fetch-src-{src:?}"));
                div()
                    .id(id)
                    .px_2p5()
                    .py(rems(0.2))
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
                        this.set_source(src, window, cx);
                    }))
                    .child(source_label(src))
            }))
            .into_any_element()
    }

    fn render_system_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let select = self.rom_system_select.as_ref()?;
        let missing_system = self.selected_rom_system(cx).is_none();
        let theme = cx.theme();
        let icon_color = legible(
            theme.chart_5,
            &[theme.background, theme.secondary],
            irori_ui::style::ICON_CONTRAST,
            cx,
        );
        let muted = theme.muted_foreground;
        let fg = theme.foreground;

        Some(
            h_flex()
                .id("meta-fetch-system-bar")
                .w_full()
                .items_center()
                .flex_wrap()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded_lg()
                .bg(theme.secondary.opacity(0.4))
                .border_1()
                .border_color(if missing_system {
                    theme.primary.opacity(0.45)
                } else {
                    hairline_color(cx)
                })
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .child(
                            Icon::new(IconName::Gamepad2)
                                .xsmall()
                                .text_color(icon_color),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .child(t("library.sideload.field.system")),
                        ),
                )
                .child(
                    div().w(rems(15.5)).flex_shrink_0().child(
                        Select::new(select)
                            .small()
                            .placeholder(t("library.sideload.system_placeholder")),
                    ),
                )
                .when(missing_system, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(t("library.meta_fetch.pick_system_hint")),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_candidate(
        &self,
        index: usize,
        c: &Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thumb_w = rems(2.1);
        let thumb_h = rems(2.95);
        let px_w = physical_width(thumb_w, window);
        let loaded_thumb = c
            .thumb_url
            .as_deref()
            .and_then(|url| art_img(url, px_w, false, cx));
        let theme = cx.theme();
        let thumb = match loaded_thumb {
            Some(img) => img
                .w(thumb_w)
                .h(thumb_h)
                .rounded_md()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .w(thumb_w)
                .h(thumb_h)
                .rounded_md()
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline_color(cx))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Image)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .into_any_element(),
        };

        let hover_bg = theme.secondary_hover;
        let primary_border = theme.primary.opacity(0.5);
        let muted = theme.muted_foreground;

        h_flex()
            .id(SharedString::from(format!("meta-fetch-row-{index}")))
            .when(index + 1 == self.candidates.len(), |row| {
                row.debug_selector(|| "meta-fetch-row-last".into())
            })
            .w_full()
            .items_center()
            .gap_3()
            .px_2p5()
            .py_2()
            .rounded_lg()
            .bg(theme.secondary.opacity(0.45))
            .border_1()
            .border_color(hairline_color(cx))
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).border_color(primary_border))
            .keyboard_focusable(cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_candidate(index, window, cx);
            }))
            .child(div().flex_shrink_0().child(thumb))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(0.16))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child(c.title.clone()),
                            )
                            .when_some(c.year, |row, year| {
                                row.child(tag_pill(year.to_string(), cx))
                            })
                            .child(source_badge(c.source, cx)),
                    )
                    .when_some(c.subtitle.clone(), |col, sub| {
                        col.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(sub),
                        )
                    }),
            )
            .child(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .flex_shrink_0()
                    .text_color(muted),
            )
            .into_any_element()
    }

    fn render_search_step(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let search_icon = Icon::new(IconName::Search)
            .small()
            .text_color(muted_fg)
            .into_any_element();
        let source_rail = self.render_source_rail(cx);
        let system_bar = self.render_system_bar(cx);
        let search_bar = h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(div().flex_1().min_w(rems(12.)).child(capsule_input(
                &self.search,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            )))
            .child(
                Button::new("meta-fetch-go")
                    .small()
                    .rounded_full()
                    .icon(IconName::Search)
                    .label(t("library.meta_fetch.search"))
                    .disabled(self.searching)
                    .on_click(cx.listener(|this, _, window, cx| this.run_search(window, cx))),
            )
            .child(source_rail);

        let body: AnyElement = if self.searching {
            div()
                .py_8()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(muted_fg)
                .child(t("library.meta_fetch.searching"))
                .into_any_element()
        } else if let Some(err) = &self.error {
            v_flex()
                .py_6()
                .items_center()
                .gap_3()
                .child(div().text_sm().text_color(danger).child(err.clone()))
                .child(
                    Button::new("meta-fetch-web-err")
                        .small()
                        .rounded_full()
                        .icon(IconName::Globe)
                        .label(t("library.meta_fetch.search_web"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let q = this.query_text(cx);
                            cx.emit(MetadataFetchEvent::SearchWeb(q));
                        })),
                )
                .into_any_element()
        } else if self.candidates.is_empty() && self.searched_once {
            self.render_web_fallback(window, cx)
        } else if self.candidates.is_empty() {
            v_flex()
                .py_8()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_fg)
                        .child(t("library.meta_fetch.no_matches")),
                )
                .into_any_element()
        } else {
            max_h_scroll(
                "meta-fetch-results",
                rems(18.5),
                v_flex().w_full().gap_1p5().pr_1().children(
                    self.candidates
                        .iter()
                        .enumerate()
                        .map(|(ix, c)| self.render_candidate(ix, c, window, cx)),
                ),
            )
            .debug_selector(|| "meta-fetch-results".into())
            .into_any_element()
        };

        let web_picked = self.web_selected_count();
        let web_apply_label = t_args(
            "library.meta_fetch.apply_count",
            &[("count", &web_picked.to_string())],
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(search_bar)
            .children(system_bar)
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline_color(cx))
                    .child(
                        Button::new("meta-fetch-web-foot")
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::Globe)
                            .label(t("library.meta_fetch.search_web"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let q = this.query_text(cx);
                                cx.emit(MetadataFetchEvent::SearchWeb(q));
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("meta-fetch-back")
                                    .small()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(MetadataFetchEvent::Cancelled);
                                    })),
                            )
                            .when(web_picked > 0, |row| {
                                row.child(
                                    Button::new("meta-fetch-web-apply")
                                        .primary()
                                        .small()
                                        .rounded_full()
                                        .icon(IconName::Check)
                                        .label(web_apply_label)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_web_selected(cx);
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}

#[path = "metadata_fetch_preview.rs"]
mod preview;
#[path = "metadata_fetch_web_ui.rs"]
mod web_ui;

impl Render for MetadataFetcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((_, picker)) = &self.slot_picker {
            return div().w_full().child(picker.clone());
        }
        let content: AnyElement = match &self.step {
            FetcherStep::Search => self.render_search_step(window, cx),
            FetcherStep::Resolving(title) => {
                let msg = t_args("library.meta_fetch.loading_game", &[("title", title)]);
                v_flex()
                    .w_full()
                    .py_10()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(msg),
                    )
                    .child(
                        Button::new("meta-fetch-cancel-load")
                            .ghost()
                            .small()
                            .rounded_full()
                            .label(t("library.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step = FetcherStep::Search;
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            FetcherStep::Preview(bundle) => self.render_preview_step(bundle, window, cx),
        };
        div()
            .w_full()
            .image_cache(self.images.clone())
            .track_focus(&self.focus)
            .child(content)
    }
}
