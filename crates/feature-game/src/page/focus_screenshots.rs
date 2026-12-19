//! Glanceable single-row Screenshots filmstrip with an on-demand expandable
//! 16:9 trailer stage for Focus mode (`GamePanel::Focus`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::GamePage;
use super::focus_body::header_pill;
use super::ui::{art_cover_tile, between_row, chip_btn, xs};

impl GamePage {
    /// Glanceable single-row Screenshots filmstrip with an on-demand expandable
    /// 16:9 trailer stage. `cols` thumbnails fit across, whatever the count,
    /// on the same gap as the cards above so their edges line up.
    pub(super) fn render_focus_screenshots_strip(
        &mut self,
        cols: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shots = self.screenshots_slice();
        let videos = self.extra.ready().map_or(&[][..], |e| e.videos.as_slice());
        if shots.is_empty() && videos.is_empty() {
            return None;
        }
        let ink = self.ink;
        let c = UiColors::of(cx);
        let rad = cx.theme().radius;
        let cols = cols.max(1);
        let expanded = self.focus_trailer_expanded;

        let count_pill = (!shots.is_empty())
            .then(|| header_pill(shots.len().to_string().into(), None, ink.panel_muted, cx));

        let trailer_btn = (!videos.is_empty()).then(|| {
            let label = if expanded {
                t("game.focus.hide_trailer")
            } else if videos.len() > 1 {
                format!("{} ({})", t("game.focus.watch_trailer"), videos.len()).into()
            } else {
                t("game.focus.watch_trailer")
            };
            chip_btn(
                "focus-toggle-trailer",
                Some(if expanded {
                    IconName::ChevronUp
                } else {
                    IconName::Play
                }),
                label,
            )
            .debug_selector(|| "focus-toggle-trailer".into())
            .selected(expanded)
            .on_click(cx.listener(|this, _, _, cx| {
                this.focus_trailer_expanded = !this.focus_trailer_expanded;
                if !this.focus_trailer_expanded {
                    this.pause_trailer(cx);
                }
                cx.notify();
            }))
        });

        let trailer_stage = (expanded && !videos.is_empty())
            .then(|| {
                let player = self.trailer.clone()?;
                let switcher = (videos.len() > 1).then(|| {
                    let cur = self.trailer_index;
                    h_flex().w_full().flex_wrap().gap_1p5().children(
                        videos.iter().enumerate().take(6).map(|(ix, v)| {
                            let title: SharedString = if v.name.trim().is_empty() {
                                format!("#{}", ix + 1).into()
                            } else {
                                v.name.clone().into()
                            };
                            chip_btn(("focus-trailer-pick", ix), None, title)
                                .selected(ix == cur)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.select_trailer(ix, Some(w), cx);
                                }))
                        }),
                    )
                });
                Some(
                    v_flex()
                        .id("focus-trailer-stage")
                        .debug_selector(|| "focus-trailer-stage".into())
                        .w_full()
                        .gap_2()
                        .child(div().w_full().child(player))
                        .children(switcher),
                )
            })
            .flatten();

        let visible_shots = shots.len().min(cols);
        let overflow = shots.len().saturating_sub(visible_shots);
        let thumbs = (!shots.is_empty()).then(|| {
            let items = shots
                .iter()
                .take(visible_shots)
                .enumerate()
                .map(|(ix, url)| {
                    let art = art_cover_tile(url, 480, &self.image_cache, cx);
                    let badge = (ix + 1 == visible_shots && overflow > 0).then(|| {
                        xs(format!("+{overflow}"), gpui_kit::white())
                            .absolute()
                            .bottom_1p5()
                            .right_1p5()
                            .px_2()
                            .py(px(1.))
                            .rounded_full()
                            .bg(gpui_kit::black().opacity(0.72))
                            .font_bold()
                    });
                    div()
                        .id(("focus-shot", ix))
                        .debug_selector(move || format!("focus-shot-{ix}"))
                        .role(Role::Button)
                        .aria_label(t("game.media.fullscreen"))
                        .keyboard_focusable(cx)
                        .relative()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .rounded(rad)
                        .overflow_hidden()
                        .bg(c.muted_bg)
                        .border_1()
                        .border_color(c.hairline)
                        .cursor_pointer()
                        .child(art)
                        .children(badge)
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.open_screenshot(ix, w, cx)),
                        )
                });
            div()
                .w_full()
                .grid()
                .grid_cols(cols as u16)
                .gap_5()
                .children(items)
        });

        Some(
            super::panel(ink.panel, cx)
                .id("focus-screenshots-strip")
                .debug_selector(|| "focus-screenshots-strip".into())
                .w_full()
                .p_4()
                .gap_3()
                .child(
                    between_row()
                        .flex_wrap()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(super::section_title(
                                    t("game.info.tab_screenshots"),
                                    ink.text,
                                ))
                                .children(count_pill),
                        )
                        .child(h_flex().items_center().gap_1p5().children(trailer_btn)),
                )
                .children(trailer_stage)
                .children(thumbs)
                .into_any_element(),
        )
    }
}
