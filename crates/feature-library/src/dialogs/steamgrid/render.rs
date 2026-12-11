//! Root `Render` implementation for the online Art Picker dialog:
//! source pill rail, capsule search bar, results grid, empty/loading states,
//! and footer bar.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::MoveDown;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px, rems,
    uniform_list,
};
use irori_extras::web_images;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::super::collection_look::capsule_input;
use super::parts::{halo, source_icon};
use super::{
    ART_PICKER_CONTEXT, ArtPicker, ArtPickerEvent, ArtSource, Found, Phase, Step, shown,
    web_search_query, web_search_suffix,
};

impl Render for ArtPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, primary, primary_ink, secondary, foreground, success, warning, mono_font) = {
            let theme = cx.theme();
            let surface = theme.popover;
            (
                theme.muted_foreground,
                theme.primary,
                irori_ui::style::legible(theme.primary, &[surface], 4.5, cx),
                theme.secondary,
                theme.foreground,
                theme.success,
                theme.warning,
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let has_key = self.key.is_some() || !matches!(self.phase, Phase::NoKey);
        let source = self.source;
        let offered = self.offered();
        let busy = matches!(
            self.phase,
            Phase::Searching | Phase::Loading(_) | Phase::Downloading
        );
        let can_go_back =
            matches!(self.phase, Phase::Images(..) | Phase::Loading(_)) && self.games.len() > 1;

        let mut header = None;
        let content: AnyElement = match &self.phase {
            Phase::Images(name, found) => {
                let name = name.clone();
                let found = found.clone();
                let visible_count = shown(&found, self.filter).count();
                let sub_filters = self.render_source_filter(&found, cx);
                header = Some(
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
                                .child(div().text_xs().font_semibold().truncate().child(name))
                                .child(
                                    div()
                                        .px_2()
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(secondary.opacity(0.55))
                                        .border_1()
                                        .border_color(border)
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .text_color(muted)
                                        .child(visible_count.to_string()),
                                ),
                        )
                        .children(sub_filters)
                        .into_any_element(),
                );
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
                        let visible: Vec<Found> = shown(found, this.filter).cloned().collect();
                        range
                            .map(|row_ix| {
                                let start = row_ix * cols;
                                let end = (start + cols).min(visible.len());
                                let tiles: Vec<AnyElement> = (start..end)
                                    .map(|ix| {
                                        this.render_image_tile(
                                            ix,
                                            &visible[ix],
                                            any_caption,
                                            window,
                                            cx,
                                        )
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
            Phase::Idle => v_flex()
                .py_8()
                .gap_2()
                .items_center()
                .justify_center()
                .child(halo(IconName::Search, muted, 2.2, true, cx))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("library.art.idle")),
                )
                .into_any_element(),
            Phase::Searching | Phase::Loading(_) | Phase::Downloading => h_flex()
                .gap_2()
                .py_8()
                .justify_center()
                .items_center()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new())
                .child(match &self.phase {
                    Phase::Loading(name) => t_args("library.art.loading", &[("name", name)]),
                    Phase::Downloading => t("library.art.launchbox.downloading"),
                    _ => t("library.art.searching"),
                })
                .into_any_element(),
            Phase::Games => self.render_games(cx),
            Phase::Message(text) => {
                let text = text.clone();
                let browser_href = (source == ArtSource::Web).then(|| {
                    let web_q = web_search_query(&self.query.read(cx).value(), self.kind);
                    web_images::browser_search_url(&web_q)
                });
                v_flex()
                    .py_8()
                    .gap_2p5()
                    .items_center()
                    .justify_center()
                    .child(halo(IconName::ImageOff, muted, 2.3, true, cx))
                    .child(div().text_sm().text_color(muted).text_center().child(text))
                    .when_some(browser_href, |col, href| {
                        col.child(
                            Button::new("web-art-open-browser")
                                .small()
                                .outline()
                                .rounded_full()
                                .icon(IconName::ExternalLink)
                                .label(t("library.art.open_in_browser"))
                                .on_click(move |_, _, cx| cx.open_url(&href)),
                        )
                    })
                    .into_any_element()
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

        let web_suffix = (source == ArtSource::Web)
            .then(|| web_search_suffix(&self.query.read(cx).value(), self.kind))
            .flatten();
        let footer_browser_href = (source == ArtSource::Web).then(|| {
            let web_q = web_search_query(&self.query.read(cx).value(), self.kind);
            web_images::browser_search_url(&web_q)
        });
        let sgdb_ready = self.key.is_some();

        v_flex()
            .image_cache(self.images.clone())
            .id("art-picker")
            .key_context(ART_PICKER_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::ArtPickerUp, window, cx| {
                this.move_cursor(Step::Up, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::ArtPickerDown, window, cx| {
                this.move_cursor(Step::Down, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::ArtPickerLeft, window, cx| {
                this.move_cursor(Step::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::ArtPickerRight, window, cx| {
                this.move_cursor(Step::Right, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &crate::UseArt, window, cx| this.use_cursor(window, cx)),
            )
            // Keep Dialog's default `Confirm` (`enter`) from closing any host
            // dialog while the picker is open.
            .on_action(cx.listener(|_, _: &Confirm, _, _| {}))
            .on_action(
                cx.listener(|this, _: &crate::SearchArt, window, cx| this.focus_search(window, cx)),
            )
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
            .when(offered.len() > 1, |el| {
                let mut row = h_flex().gap_1p5().flex_wrap();
                for option in offered {
                    let id = match option {
                        ArtSource::All => "art-source-all",
                        ArtSource::Steam => "art-source-steam",
                        ArtSource::SteamGridDb => "art-source-sgdb",
                        ArtSource::Igdb => "art-source-igdb",
                        ArtSource::LaunchBox => "art-source-launchbox",
                        ArtSource::Vndb => "art-source-vndb",
                        ArtSource::Web => "art-source-web",
                    };
                    let active = source == option;
                    let text_col = if active { primary_ink } else { muted };
                    row = row.child(
                        div()
                            .id(id)
                            .debug_selector(move || id.into())
                            .cursor_pointer()
                            .flex()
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
                                pill.bg(primary.opacity(0.16))
                                    .border_color(primary.opacity(0.55))
                            })
                            .when(!active, |pill| {
                                pill.bg(secondary.opacity(0.45)).border_color(border).hover(
                                    move |s| s.bg(secondary.opacity(0.8)).text_color(foreground),
                                )
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.set_source(option, cx)),
                            )
                            .child(source_icon(option, text_col))
                            .child(option.name())
                            .when(option == ArtSource::SteamGridDb, |pill| {
                                pill.child(div().size(px(6.)).rounded_full().bg(if sgdb_ready {
                                    success
                                } else {
                                    warning
                                }))
                            }),
                    );
                }
                el.child(row)
            })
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
                        .child(
                            div().flex_1().min_w_0().child(capsule_input(
                                &self.query,
                                Some(
                                    Icon::new(IconName::Search)
                                        .xsmall()
                                        .text_color(muted)
                                        .into_any_element(),
                                ),
                                false,
                                true,
                                window,
                                cx,
                            )),
                        )
                        .when_some(web_suffix, |row, suffix| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .bg(primary.opacity(0.14))
                                    .border_1()
                                    .border_color(primary.opacity(0.4))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(primary_ink)
                                    .child(format!("+ {suffix}")),
                            )
                        })
                        .child(
                            Button::new("sgdb-search")
                                .primary()
                                .rounded_full()
                                .icon(IconName::Search)
                                .label(t("library.art.search"))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                        ),
                )
            })
            .children(header)
            .child(content)
            .child(
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .min_w_0()
                            .when(has_key, |el| {
                                el.child(
                                    div()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_full()
                                        .bg(secondary.opacity(0.4))
                                        .border_1()
                                        .border_color(border)
                                        .text_xs()
                                        .text_color(muted)
                                        .child(self.attribution()),
                                )
                            })
                            .when_some(footer_browser_href, |el, href| {
                                el.child(
                                    Button::new("web-art-footer-browser")
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .icon(IconName::ExternalLink)
                                        .label(t("library.art.open_in_browser_short"))
                                        .on_click(move |_, _, cx| cx.open_url(&href)),
                                )
                            }),
                    )
                    .child(
                        Button::new("sgdb-cancel")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ArrowLeft)
                            .label(t("library.art.back_to_form"))
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(ArtPickerEvent::Cancelled)),
                            ),
                    ),
            )
    }
}
