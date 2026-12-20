//! GPUI presentation for [`super::MetadataFetcher`]:
//! Step 1 (search & pick candidate across Libretro / LaunchBox / Steam / IGDB /
//! SteamGridDB, with an inline console system picker in Emulator mode and an
//! inline Web images fallback when structured sources return no matches) and
//! Step 2 (Playnite-style preview with selectable metadata rows and artwork strip).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::Select;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Focusable as _, InteractiveElement as _, IntoElement,
    KeyDownEvent, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_ui::components::{Pill, PillTone, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, legible, max_h_scroll};
use irori_ui::theme::UiColors;

use super::super::collection_look::icon_capsule;
use super::super::steamgrid::ArtKind;
use super::super::{
    CapsuleBtnExt as _, footer_bar, ghost_btn, muted_sm, outline_btn, primary_btn, spinner_notice,
    track_pill,
};
use super::{Candidate, FetchSource, FetcherStep, MetadataFetchEvent, MetadataFetcher};

pub(super) fn slot_short_label(kind: ArtKind) -> SharedString {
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
        FetchSource::GameDb => t("library.art.source.gamedb"),
        FetchSource::Igdb => "IGDB".into(),
        FetchSource::Lutris => t("library.art.source.lutris"),
        FetchSource::SteamGridDb => "SteamGridDB".into(),
    }
}

pub(super) fn source_badge(source: FetchSource, cx: &App) -> AnyElement {
    let tone = match source {
        FetchSource::Libretro | FetchSource::LaunchBox => PillTone::Custom(cx.theme().chart_5),
        FetchSource::Steam => PillTone::Info,
        FetchSource::GameDb | FetchSource::Igdb | FetchSource::SteamGridDb => PillTone::Primary,
        FetchSource::Lutris => PillTone::Success,
        FetchSource::All => PillTone::Neutral,
    };
    Pill::tonal(source_label(source), tone).into_any_element()
}

pub(super) fn tag_pill(text: impl Into<SharedString>) -> AnyElement {
    Pill::neutral(text.into()).into_any_element()
}

pub(super) fn segmented_pill_rail(items: Vec<AnyElement>, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .flex_shrink_0()
        .p(rems(0.16))
        .gap(rems(0.15))
        .rounded_full()
        .bg(c.secondary.opacity(0.55))
        .border_1()
        .border_color(c.hairline)
        .children(items)
        .into_any_element()
}

pub(super) fn image_placeholder(cx: &App) -> Div {
    div().flex().items_center().justify_center().child(
        Icon::new(IconName::Image)
            .small()
            .text_color(UiColors::of(cx).muted),
    )
}

impl MetadataFetcher {
    fn render_source_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let specifics: Vec<FetchSource> = self
            .available_sources()
            .into_iter()
            .filter(|&s| s != FetchSource::All)
            .collect();
        let entity = cx.entity().downgrade();
        let active = self.source;
        let all_pill = track_pill(
            SharedString::from("meta-fetch-src-All"),
            active == FetchSource::All,
            cx,
        )
        .on_click(cx.listener(|this, _, w, cx| this.set_source(FetchSource::All, w, cx)))
        .child(source_label(FetchSource::All))
        .into_any_element();
        let filter_label = if active == FetchSource::All {
            t("library.meta_fetch.source_filter")
        } else {
            source_label(active)
        };
        let mut filter_btn = Button::new("meta-fetch-src-menu")
            .xsmall()
            .rounded_full()
            .label(filter_label)
            .icon(IconName::ChevronDown);
        filter_btn = if active != FetchSource::All {
            filter_btn.primary()
        } else {
            filter_btn.ghost()
        };
        let dropdown = filter_btn
            .dropdown_menu(move |mut menu, _, _| {
                for &src in &specifics {
                    let entity = entity.clone();
                    menu = menu.item(
                        PopupMenuItem::new(source_label(src))
                            .checked(active == src)
                            .on_click(move |_, window, cx| {
                                entity
                                    .update(cx, |this, cx| {
                                        this.set_source(src, window, cx);
                                    })
                                    .ok();
                            }),
                    );
                }
                menu
            })
            .into_any_element();
        segmented_pill_rail(vec![all_pill, dropdown], cx)
    }

    fn render_system_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let select = self.rom_system_select.as_ref()?;
        let missing = self.selected_rom_system(cx).is_none();
        let c = UiColors::of(cx);
        let icon_color = legible(
            cx.theme().chart_5,
            &[c.bg, c.secondary],
            irori_ui::style::ICON_CONTRAST,
            cx,
        );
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
                .bg(c.secondary.opacity(0.4))
                .border_1()
                .border_color(if missing {
                    c.primary.opacity(0.45)
                } else {
                    c.hairline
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
                                .text_color(c.fg)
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
                .when(missing, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("library.meta_fetch.pick_system_hint")),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_candidate(
        &self,
        index: usize,
        cand: &Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (thumb_w, thumb_h) = (rems(2.1), rems(2.95));
        let px_w = physical_width(thumb_w, window);
        let loaded = cand
            .thumb_url
            .as_deref()
            .and_then(|url| art_img(url, px_w, false, cx));
        let c = UiColors::of(cx);
        let (hover_bg, primary_border) = (cx.theme().secondary_hover, c.primary.opacity(0.5));
        let thumb = match loaded {
            Some(img) => img
                .w(thumb_w)
                .h(thumb_h)
                .rounded_md()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => image_placeholder(cx)
                .w(thumb_w)
                .h(thumb_h)
                .rounded_md()
                .bg(c.secondary)
                .border_1()
                .border_color(c.hairline)
                .into_any_element(),
        };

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
            .bg(c.secondary.opacity(0.45))
            .border_1()
            .border_color(c.hairline)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).border_color(primary_border))
            .keyboard_focusable(cx)
            .on_click(cx.listener(move |this, _, w, cx| this.pick_candidate(index, w, cx)))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, w, cx| {
                if matches!(ev.keystroke.key.as_str(), "enter" | "space")
                    && !ev.keystroke.modifiers.modified()
                {
                    cx.stop_propagation();
                    this.pick_candidate(index, w, cx);
                }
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
                                    .text_color(c.fg)
                                    .child(cand.title.clone()),
                            )
                            .when_some(cand.year, |row, year| row.child(tag_pill(year.to_string())))
                            .child(source_badge(cand.source, cx)),
                    )
                    .when_some(cand.subtitle.clone(), |col, sub| {
                        col.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(c.muted)
                                .child(sub),
                        )
                    }),
            )
            .child(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .flex_shrink_0()
                    .text_color(c.muted),
            )
            .into_any_element()
    }

    fn render_search_step(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let search_bar = h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(div().flex_1().min_w(rems(12.)).child(icon_capsule(
                &self.search,
                IconName::Search,
                true,
                true,
                window,
                cx,
            )))
            .child(
                outline_btn(
                    "meta-fetch-go",
                    t("library.meta_fetch.search"),
                    cx.listener(|this, _, w, cx| this.run_search(w, cx)),
                )
                .with_icon(IconName::Search)
                .with_disabled(self.searching),
            )
            .child(self.render_source_rail(cx));

        let body: AnyElement = if self.searching {
            spinner_notice(t("library.meta_fetch.searching"), cx).into_any_element()
        } else if let Some(err) = &self.error {
            v_flex()
                .py_6()
                .items_center()
                .gap_3()
                .child(div().text_sm().text_color(c.danger).child(err.clone()))
                .child(
                    outline_btn(
                        "meta-fetch-web-err",
                        t("library.meta_fetch.search_web"),
                        cx.listener(|this, _, _, cx| {
                            cx.emit(MetadataFetchEvent::SearchWeb(this.query_text(cx)));
                        }),
                    )
                    .with_icon(IconName::Globe),
                )
                .into_any_element()
        } else if self.candidates.is_empty() && self.searched_once {
            self.render_web_fallback(window, cx)
        } else if self.candidates.is_empty() {
            v_flex()
                .py_8()
                .items_center()
                .gap_3()
                .child(muted_sm(t("library.meta_fetch.no_matches"), cx))
                .into_any_element()
        } else {
            max_h_scroll(
                "meta-fetch-results",
                rems(18.5),
                v_flex().w_full().gap_1p5().pr_1().children(
                    self.candidates
                        .iter()
                        .enumerate()
                        .map(|(ix, cand)| self.render_candidate(ix, cand, window, cx)),
                ),
            )
            .debug_selector(|| "meta-fetch-results".into())
            .into_any_element()
        };

        let web_picked = self.web_selected_count();
        let mut right = vec![
            outline_btn(
                "meta-fetch-back",
                t("library.common.cancel"),
                cx.listener(|_, _, _, cx| cx.emit(MetadataFetchEvent::Cancelled)),
            )
            .into_any_element(),
        ];
        if web_picked > 0 {
            right.push(
                primary_btn(
                    "meta-fetch-web-apply",
                    t_args(
                        "library.meta_fetch.apply_count",
                        &[("count", &web_picked.to_string())],
                    ),
                    cx.listener(|this, _, _, cx| this.apply_web_selected(cx)),
                )
                .with_icon(IconName::Check)
                .into_any_element(),
            );
        }
        let footer = footer_bar(
            Some(
                ghost_btn(
                    "meta-fetch-web-foot",
                    t("library.meta_fetch.search_web"),
                    cx.listener(|this, _, _, cx| {
                        cx.emit(MetadataFetchEvent::SearchWeb(this.query_text(cx)));
                    }),
                )
                .with_icon(IconName::Globe)
                .into_any_element(),
            ),
            right,
            cx,
        )
        .w_full()
        .items_center();

        v_flex()
            .w_full()
            .gap_3()
            .child(search_bar)
            .children(self.render_system_bar(cx))
            .child(body)
            .child(footer)
            .into_any_element()
    }
}

impl Render for MetadataFetcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((_, picker)) = &self.slot_picker {
            return div().w_full().child(picker.clone());
        }
        let content: AnyElement = match &self.step {
            FetcherStep::Search => self.render_search_step(window, cx),
            FetcherStep::Resolving(title) => v_flex()
                .w_full()
                .py_10()
                .items_center()
                .gap_3()
                .child(muted_sm(
                    t_args("library.meta_fetch.loading_game", &[("title", title)]),
                    cx,
                ))
                .child(ghost_btn(
                    "meta-fetch-cancel-load",
                    t("library.common.cancel"),
                    cx.listener(|this, _, _, cx| {
                        this.step = FetcherStep::Search;
                        cx.notify();
                    }),
                ))
                .into_any_element(),
            FetcherStep::Preview(bundle) => self.render_preview_step(bundle, window, cx),
        };
        div()
            .w_full()
            .image_cache(self.images.clone())
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &gpui_kit::component::dialog::Confirm, _, _| {}))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key != "enter" || ev.keystroke.modifiers.modified() {
                    return;
                }
                match &this.step {
                    FetcherStep::Search
                        if !this.searching
                            && !this.candidates.is_empty()
                            && !this.search.focus_handle(cx).is_focused(window) =>
                    {
                        cx.stop_propagation();
                        this.pick_candidate(0, window, cx);
                    }
                    FetcherStep::Preview(b) if this.selected_count(b) > 0 => {
                        cx.stop_propagation();
                        this.apply_selected(cx);
                    }
                    _ => {}
                }
            }))
            .child(content)
    }
}
