//! Root `Render` implementation for the online Art Picker dialog:
//! source pill rail, capsule search bar, results grid, empty/loading states,
//! and footer bar.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, rems,
    uniform_list,
};
use irori_extras::web_images;
use irori_ui::components::{Pill, PillTone, icon_capsule};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::super::{
    CapsuleBtnExt as _, centered_empty, footer_bar, outline_btn, primary_btn, spinner_notice,
};
use super::parts::source_icon;
use super::{
    ART_PICKER_CONTEXT, ArtKindExt as _, ArtPicker, ArtPickerEvent, ArtSource, ArtSourceExt as _,
    Phase, Step, web_search_query, web_search_suffix,
};

impl ArtPicker {
    fn render_source_bar(
        &self,
        offered: Vec<ArtSource>,
        primary_ink: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let source = self.source;
        let sgdb_ready = self.sources.key.is_some();
        let has_all = offered.contains(&ArtSource::All);
        let has_web = offered.contains(&ArtSource::Web);
        let specifics: Vec<ArtSource> = offered
            .iter()
            .copied()
            .filter(|s| !matches!(s, ArtSource::All | ArtSource::Web))
            .collect();
        let specific_active = !matches!(source, ArtSource::All | ArtSource::Web);
        let pill_el = |option: ArtSource, cx: &mut Context<Self>| {
            let id = format!("art-source-{}", option.slug());
            let dbg = id.clone();
            let active = source == option;
            let text_col = if active { primary_ink } else { c.muted };
            h_flex()
                .id(SharedString::from(id))
                .debug_selector(move || dbg.clone())
                .cursor_pointer()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .font_semibold()
                .text_color(text_col)
                .when(active, |pill| {
                    pill.bg(c.primary.opacity(0.16))
                        .border_color(c.primary.opacity(0.55))
                })
                .when(!active, |pill| {
                    pill.bg(c.secondary.opacity(0.45))
                        .border_color(c.hairline)
                        .hover(move |s| s.bg(c.secondary.opacity(0.8)).text_color(c.fg))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_source(option, cx)))
                .child(source_icon(option).xsmall().text_color(text_col))
                .child(option.name())
                .when(option == ArtSource::SteamGridDb, |pill| {
                    pill.child(div().size(rems(0.375)).rounded_full().bg(if sgdb_ready {
                        c.success
                    } else {
                        c.warning
                    }))
                })
                .into_any_element()
        };
        let mut bar = h_flex().gap_1p5().items_center();
        if self.sources.web_first && has_web {
            bar = bar.child(pill_el(ArtSource::Web, cx));
        }
        if has_all {
            bar = bar.child(pill_el(ArtSource::All, cx));
        }
        if specifics.len() == 1 {
            if let Some(&only) = specifics.first() {
                bar = bar.child(pill_el(only, cx));
            }
        } else if !specifics.is_empty() {
            let entity = cx.entity().downgrade();
            let label = if specific_active {
                source.name()
            } else {
                t("library.meta_fetch.source_filter")
            };
            let mut menu_btn = Button::new("art-source-menu-btn")
                .ghost()
                .small()
                .rounded_full()
                .px_3()
                .py_1()
                .border_1()
                .text_xs()
                .font_semibold()
                .label(label)
                .dropdown_caret(true);
            menu_btn = if specific_active {
                menu_btn
                    .icon(source_icon(source))
                    .bg(c.primary.opacity(0.16))
                    .border_color(c.primary.opacity(0.55))
                    .text_color(primary_ink)
            } else {
                menu_btn
                    .bg(c.secondary.opacity(0.45))
                    .border_color(c.hairline)
                    .text_color(c.muted)
            };
            bar = bar.child(
                div()
                    .id("art-source-menu")
                    .debug_selector(|| "art-source-menu".to_string())
                    .child(menu_btn.dropdown_menu(move |mut menu, _, _| {
                        // The left side holds each source's mark.
                        menu = menu.check_side(gpui_kit::component::Side::Right);
                        for &opt in &specifics {
                            let entity = entity.clone();
                            menu = menu.item(
                                PopupMenuItem::new(opt.name())
                                    .icon(source_icon(opt))
                                    .checked(source == opt)
                                    .on_click(move |_, _, cx| {
                                        entity
                                            .update(cx, |this, cx| {
                                                this.set_source(opt, cx);
                                            })
                                            .ok();
                                    }),
                            );
                        }
                        menu
                    })),
            );
        }
        if !self.sources.web_first && has_web {
            bar = bar.child(pill_el(ArtSource::Web, cx));
        }
        bar.into_any_element()
    }

    fn render_images_header(
        &self,
        name: &SharedString,
        visible_count: usize,
        found: &[super::Found],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sub_filters = self.render_source_filter(found, cx);
        let anim_filters = self.render_animation_filter(found, cx);
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(name.clone()),
                    )
                    .child(Pill::neutral(visible_count.to_string().into()).mono()),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .children(anim_filters)
                    .children(sub_filters),
            )
            .into_any_element()
    }
}

impl Render for ArtPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let primary_ink = irori_ui::style::legible(c.primary, &[cx.theme().popover], 4.5, cx);
        let has_key = self.sources.key.is_some() || !matches!(self.phase, Phase::NoKey);
        let source = self.source;
        let offered = self.offered();
        let source_bar =
            (offered.len() > 1).then(|| self.render_source_bar(offered, primary_ink, cx));
        let busy = matches!(
            self.phase,
            Phase::Searching | Phase::Loading(_) | Phase::Downloading
        );
        let can_go_back = matches!(self.phase, Phase::Images(..) | Phase::Loading(_))
            && self.found.games.len() > 1;
        let query_str = self.query.read(cx).value();
        let web_browser_href = (source == ArtSource::Web)
            .then(|| web_images::browser_search_url(&web_search_query(&query_str, self.kind)));
        let web_suffix = (source == ArtSource::Web)
            .then(|| web_search_suffix(&query_str, self.kind))
            .flatten();

        let mut header = None;
        let content: AnyElement = match &self.phase {
            Phase::Images(name, found) => {
                let visible_count = self.filtered_indices.len();
                header = Some(self.render_images_header(name, visible_count, found, cx));
                let width = self.results_width.clone();
                let cols = self.columns(window);
                let row_count = visible_count.div_ceil(cols);
                let any_caption = !self.captions.is_empty();
                let (_, tile_h) = self.kind.thumb_rem();
                let row_h_est = tile_h + if any_caption { 3.6 } else { 2.6 };
                let list_h = ((row_count.max(1) as f32) * row_h_est).min(24.0);
                let list = uniform_list(
                    "art-picker-results",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        let Phase::Images(_, found) = &this.phase else {
                            return Vec::new();
                        };
                        let visible_len = this.filtered_indices.len();
                        range
                            .map(|row_ix| {
                                let start = row_ix * cols;
                                let end = (start + cols).min(visible_len);
                                let tiles: Vec<AnyElement> = (start..end)
                                    .filter_map(|ix| {
                                        let item = found.get(*this.filtered_indices.get(ix)?)?;
                                        Some(this.render_image_tile(
                                            ix,
                                            item,
                                            any_caption,
                                            window,
                                            cx,
                                        ))
                                    })
                                    .collect();
                                h_flex()
                                    .w_full()
                                    .gap_1p5()
                                    .pb_1()
                                    .children(tiles)
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.results);
                div()
                    .relative()
                    .w_full()
                    .h(rems(list_h))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if width.replace(bounds.size.width) != bounds.size.width {
                                    window.refresh();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(list)
                    .into_any_element()
            }
            Phase::NoKey => self.render_no_key(window, cx),
            Phase::NoLaunchBox => self.render_no_launchbox(cx),
            Phase::Idle => {
                centered_empty(IconName::Search, t("library.art.idle"), None, cx).into_any_element()
            }
            Phase::Searching | Phase::Loading(_) | Phase::Downloading => spinner_notice(
                match &self.phase {
                    Phase::Loading(name) => t_args("library.art.loading", &[("name", name)]),
                    Phase::Downloading => t("library.art.launchbox.downloading"),
                    _ => t("library.art.searching"),
                },
                cx,
            )
            .into_any_element(),
            Phase::Games => self.render_games(cx),
            Phase::Message(msg) => {
                let action = if let Some(href) = web_browser_href.clone() {
                    Some(
                        outline_btn(
                            "web-art-open-browser",
                            t("library.art.open_in_browser"),
                            move |_, _, cx| cx.open_url(&href),
                        )
                        .with_icon(IconName::ExternalLink)
                        .into_any_element(),
                    )
                } else if source != ArtSource::Web && !query_str.trim().is_empty() {
                    Some(
                        primary_btn(
                            "art-search-web-fallback",
                            t("library.art.search_web_now"),
                            cx.listener(|this, _, _, cx| this.set_source(ArtSource::Web, cx)),
                        )
                        .with_icon(IconName::Globe)
                        .into_any_element(),
                    )
                } else {
                    None
                };
                centered_empty(IconName::ImageOff, msg.clone(), action, cx).into_any_element()
            }
        };
        let content = match header {
            Some(_) => content,
            None => div()
                .id("art-picker-results")
                .max_h(rems(24.))
                .overflow_y_scroll()
                .child(content)
                .into_any_element(),
        };

        v_flex()
            .image_cache(self.images.clone())
            .id("art-picker")
            .key_context(ART_PICKER_CONTEXT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &crate::ArtPickerUp, w, cx| {
                    this.move_cursor(Step::Up, w, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &crate::ArtPickerDown, w, cx| {
                this.move_cursor(Step::Down, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::ArtPickerLeft, w, cx| {
                this.move_cursor(Step::Left, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::ArtPickerRight, w, cx| {
                this.move_cursor(Step::Right, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::UseArt, w, cx| this.use_cursor(w, cx)))
            // Keep Dialog's default `Confirm` (`enter`) from closing any host dialog.
            .on_action(cx.listener(|_, _: &Confirm, _, _| {}))
            .on_action(cx.listener(|this, _: &crate::SearchArt, w, cx| this.focus_search(w, cx)))
            .on_action(
                cx.listener(|this, _: &crate::PrevArtSource, _, cx| this.cycle_source(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &crate::NextArtSource, _, cx| this.cycle_source(true, cx)),
            )
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.query.focus_handle(cx).is_focused(window) && this.shown_count() > 0 {
                    cx.stop_propagation();
                    this.move_cursor(Step::Down, window, cx);
                }
            }))
            .gap_3()
            .children(source_bar)
            .when(has_key, |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .when(can_go_back, |el| {
                            el.child(
                                Button::new("sgdb-back")
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::ArrowLeft)
                                    .tooltip(t("library.art.back_to_games"))
                                    .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(icon_capsule(
                            &self.query,
                            IconName::Search,
                            false,
                            true,
                            window,
                            cx,
                        )))
                        .when_some(web_suffix, |row, suffix| {
                            row.child(Pill::tonal(format!("+ {suffix}").into(), PillTone::Primary))
                        })
                        .child(
                            primary_btn(
                                "sgdb-search",
                                t("library.art.search"),
                                cx.listener(|this, _, _, cx| this.search(cx)),
                            )
                            .with_size(Size::Medium)
                            .with_icon(IconName::Search)
                            .with_disabled(busy),
                        ),
                )
            })
            .children(header)
            .child(content)
            .child(
                footer_bar(
                    Some(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .min_w_0()
                            .when(has_key, |el| el.child(Pill::neutral(self.attribution())))
                            .when_some(web_browser_href, |el, href| {
                                el.child(
                                    outline_btn(
                                        "web-art-footer-browser",
                                        t("library.art.open_in_browser_short"),
                                        move |_, _, cx| cx.open_url(&href),
                                    )
                                    .with_icon(IconName::ExternalLink),
                                )
                            })
                            .into_any_element(),
                    ),
                    self.back_actions(cx),
                    cx,
                )
                .w_full()
                .pt_2p5()
                .items_center()
                .flex_wrap(),
            )
    }
}

impl ArtPicker {
    fn back_actions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.selection.is_some() {
            vec![]
        } else {
            vec![
                outline_btn(
                    "sgdb-cancel",
                    t("library.art.back_to_form"),
                    cx.listener(|_, _, _, cx| cx.emit(ArtPickerEvent::Cancelled)),
                )
                .with_icon(IconName::ArrowLeft)
                .into_any_element(),
            ]
        }
    }
}
