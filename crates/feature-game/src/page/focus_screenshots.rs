//! Glanceable single-row Screenshots filmstrip with an on-demand expandable
//! 16:9 trailer stage for Focus mode (`GamePanel::Focus`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    rems,
};
use irori_ui::components::{ArtImage, art_image, art_loading, art_missing};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::GamePage;
use super::focus_body::header_pill;

/// Maximum screenshot thumbnails shown inline in the Focus screenshot strip.
const FOCUS_SHOTS_VISIBLE: usize = 4;

impl GamePage {
    /// Glanceable single-row Screenshots filmstrip with an on-demand expandable
    /// 16:9 trailer stage.
    pub(super) fn render_focus_screenshots_strip(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shots = self.screenshots();
        let videos = self
            .extra
            .ready()
            .map_or_else(Vec::new, |e| e.videos.clone());
        if shots.is_empty() && videos.is_empty() {
            return None;
        }
        let ink = self.ink;
        let (rad, muted_bg) = {
            let theme = cx.theme();
            (theme.radius, theme.muted)
        };
        let hairline = irori_ui::surface::hairline_color(cx);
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
            Button::new("focus-toggle-trailer")
                .debug_selector(|| "focus-toggle-trailer".into())
                .xsmall()
                .outline()
                .rounded_full()
                .selected(expanded)
                .icon(if expanded {
                    IconName::ChevronUp
                } else {
                    IconName::Play
                })
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.focus_trailer_expanded = !this.focus_trailer_expanded;
                    if !this.focus_trailer_expanded {
                        this.pause_trailer(cx);
                    }
                    cx.notify();
                }))
        });

        let view_all = (!shots.is_empty()).then(|| {
            let cnt = shots.len().to_string();
            Button::new("focus-shots-all")
                .xsmall()
                .ghost()
                .rounded_full()
                .label(t_args("game.media.all_shots", &[("count", &cnt)]))
                .on_click(cx.listener(|this, _, w, cx| this.open_screenshot(0, w, cx)))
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
                            Button::new(("focus-trailer-pick", ix))
                                .xsmall()
                                .outline()
                                .rounded_full()
                                .selected(ix == cur)
                                .label(title)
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
                        .child(div().w_full().max_w(rems(52.)).child(player))
                        .children(switcher),
                )
            })
            .flatten();

        let visible_shots = shots.len().min(FOCUS_SHOTS_VISIBLE);
        let overflow = shots.len().saturating_sub(visible_shots);
        let thumbs = (!shots.is_empty()).then(|| {
            let cols = (visible_shots as u16).max(1);
            let items = shots
                .iter()
                .take(visible_shots)
                .enumerate()
                .map(|(ix, url)| {
                    let art: AnyElement = match art_image(url, 640, false, cx) {
                        ArtImage::Ready(img) => img
                            .image_cache(&self.image_cache)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                        ArtImage::Loading => art_loading(),
                        ArtImage::Missing => art_missing(cx),
                    };
                    let badge = (ix + 1 == visible_shots && overflow > 0).then(|| {
                        div()
                            .absolute()
                            .bottom_1p5()
                            .right_1p5()
                            .px_2()
                            .py(px(1.))
                            .rounded_full()
                            .bg(gpui_kit::black().opacity(0.72))
                            .text_xs()
                            .font_bold()
                            .text_color(gpui_kit::white())
                            .child(format!("+{overflow}"))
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
                        .bg(muted_bg)
                        .border_1()
                        .border_color(hairline)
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
                .grid_cols(cols)
                .gap_2p5()
                .children(items)
        });

        Some(
            super::panel(ink.panel, cx)
                .id("focus-screenshots-strip")
                .debug_selector(|| "focus-screenshots-strip".into())
                .p_3p5()
                .gap_3()
                .child(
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
                                .child(super::section_title(
                                    t("game.info.tab_screenshots"),
                                    ink.text,
                                ))
                                .children(count_pill),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .children(trailer_btn)
                                .children(view_all),
                        ),
                )
                .children(trailer_stage)
                .children(thumbs)
                .into_any_element(),
        )
    }
}
