//! Screenshots: a strip of the store's screenshots across the page, the last
//! tile counting those that don't fit ("+13"), and a viewer that shows one
//! at a time over the page with a filmstrip of the rest. The viewer follows
//! the arrow keys, Home, End and Escape, which is also how a controller
//! reaches it.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnchoredPositionMode, AnyElement, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    ObjectFit, ParentElement, StatefulInteractiveElement as _, Styled, StyledImage as _, Window,
    anchored, deferred, div, rems,
};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};

use super::GamePage;

/// Pixel width screenshots are decoded at in the filmstrip.
const THUMB_WIDTH: u32 = 320;
/// Largest pixel width screenshots are decoded at in the viewer.
const FULL_WIDTH: u32 = 1920;
/// Height of a filmstrip thumbnail in the viewer, in rem.
const FILMSTRIP_REM: f32 = 4.5;

impl GamePage {
    pub(super) fn screenshots_slice(&self) -> &[String] {
        self.extra.ready().map_or(&[], |e| e.screenshots.as_slice())
    }

    pub(super) fn screenshots(&self) -> Vec<String> {
        self.screenshots_slice().to_vec()
    }

    pub(super) fn open_screenshot(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.viewer = Some(index);
        self.viewer_focus.focus(window, cx);
        self.viewer_strip.scroll_to_item(index);
        cx.notify();
    }

    fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.viewer = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Move the viewer by `step` screenshots, wrapping around.
    fn step_viewer(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.screenshots_slice().len() as isize;
        if let (Some(index), true) = (self.viewer, count > 0) {
            self.show_in_viewer((index as isize + step).rem_euclid(count) as usize, cx);
        }
    }

    fn show_in_viewer(&mut self, index: usize, cx: &mut Context<Self>) {
        self.viewer = Some(index);
        self.viewer_strip.scroll_to_item(index);
        cx.notify();
    }

    /// The open screenshot over the whole page (or anchored over the full
    /// visible window when embedded inside a Focus/Drawer panel), or nothing.
    pub(super) fn render_viewer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let viewer = self.render_viewer_body(window, cx)?;
        if self.panel.is_none() {
            return Some(viewer);
        }
        // Embedded panels (Focus, Drawer) sit beside sidebars or narrow edges:
        // anchor the lightbox across the full visible window.
        // Inside the visible window: client-side decorations keep a margin
        // around it for their shadow.
        let frame = irori_ui::style::visible_bounds(window);
        Some(
            deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Window)
                    .position(frame.origin)
                    .child(
                        div()
                            .relative()
                            .w(frame.size.width)
                            .h(frame.size.height)
                            .child(viewer),
                    ),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn render_viewer_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let index = self.viewer?;
        let shots = self.screenshots();
        let Some(url) = shots.get(index) else {
            self.viewer = None;
            return None;
        };
        let width = irori_ui::components::physical_width(rems(80.), window).min(FULL_WIDTH);
        let img = art_img(url, width, false, cx);
        let theme = cx.theme();
        Some(
            v_flex()
                .id("screenshot-viewer")
                .debug_selector(|| "screenshot-viewer".into())
                .track_focus(&self.viewer_focus)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .p_6()
                .gap_3()
                .bg(theme.background.opacity(0.95))
                .occlude()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" => this.close_viewer(window, cx),
                        "left" | "up" | "pageup" => this.step_viewer(-1, cx),
                        "right" | "down" | "pagedown" | "space" => this.step_viewer(1, cx),
                        "home" => this.show_in_viewer(0, cx),
                        "end" => {
                            let last = this.screenshots().len().saturating_sub(1);
                            this.show_in_viewer(last, cx)
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(t_args(
                                    "game.screenshots.counter",
                                    &[
                                        ("index", &(index + 1).to_string()),
                                        ("count", &shots.len().to_string()),
                                    ],
                                )),
                        )
                        .child(
                            Button::new("screenshot-close")
                                .ghost()
                                .icon(IconName::X)
                                .accessibility_label(t("game.screenshots.close"))
                                .tooltip(t("game.screenshots.close"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_viewer(window, cx)
                                    }),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .gap_3()
                        .child(
                            Button::new("screenshot-previous")
                                .ghost()
                                .large()
                                .icon(IconName::ChevronLeft)
                                .accessibility_label(t("game.screenshots.previous"))
                                .tooltip(t("game.screenshots.previous"))
                                .on_click(cx.listener(|this, _, _, cx| this.step_viewer(-1, cx))),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .h_full()
                                .overflow_hidden()
                                .when_some(img, |d, img| {
                                    d.child(
                                        img.image_cache(&self.image_cache)
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                }),
                        )
                        .child(
                            Button::new("screenshot-next")
                                .ghost()
                                .large()
                                .icon(IconName::ChevronRight)
                                .accessibility_label(t("game.screenshots.next"))
                                .tooltip(t("game.screenshots.next"))
                                .on_click(cx.listener(|this, _, _, cx| this.step_viewer(1, cx))),
                        ),
                )
                .child(self.render_filmstrip(&shots, index, cx))
                .into_any_element(),
        )
    }
}

impl GamePage {
    /// Every screenshot small under the open one, the open one outlined;
    /// choosing one shows it.
    fn render_filmstrip(
        &self,
        shots: &[String],
        current: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thumbs: Vec<AnyElement> = shots
            .iter()
            .enumerate()
            .map(|(index, url)| {
                let image = art_img(url, THUMB_WIDTH, false, cx);
                let theme = cx.theme();
                div()
                    .id(("filmstrip", index))
                    .flex_shrink_0()
                    .h(rems(FILMSTRIP_REM))
                    .aspect_ratio(16. / 9.)
                    .rounded_md()
                    .overflow_hidden()
                    .border_2()
                    .border_color(if index == current {
                        theme.primary
                    } else {
                        theme.transparent
                    })
                    .bg(theme.muted)
                    .cursor_pointer()
                    .when(index != current, |d| d.opacity(0.6))
                    .when_some(image, |d, img| {
                        d.child(
                            img.image_cache(&self.image_cache)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.show_in_viewer(index, cx)))
                    .into_any_element()
            })
            .collect();
        div()
            .id("screenshot-filmstrip")
            .w_full()
            .flex_shrink_0()
            .overflow_x_scroll()
            .track_scroll(&self.viewer_strip)
            .child(
                h_flex()
                    .gap_2()
                    .justify_center()
                    .min_w_full()
                    .children(thumbs),
            )
            .into_any_element()
    }
}

/// Art for the full page's blurred backdrop: the first screenshot unless it
/// is the banner's image, else [`GameInfo::backdrop_art`].
///
/// [`GameInfo::backdrop_art`]: irori_core::GameInfo::backdrop_art
pub(super) fn backdrop_art<'a>(
    game: &'a irori_core::GameInfo,
    screenshots: &'a [String],
) -> Option<&'a str> {
    let banner = game.hero_art();
    screenshots
        .first()
        .map(String::as_str)
        .filter(|s| !s.is_empty() && Some(*s) != banner)
        .or_else(|| game.backdrop_art())
}

#[cfg(test)]
mod tests {
    use irori_core::GameInfo;

    use super::backdrop_art;

    #[test]
    fn page_backdrop_prefers_a_screenshot_then_the_game_backdrop() {
        let game = GameInfo {
            art_wide: Some("wide".into()),
            art_background: Some("hero".into()),
            ..Default::default()
        };
        assert_eq!(backdrop_art(&game, &["shot".to_owned()]), Some("shot"));
        assert_eq!(backdrop_art(&game, &["hero".to_owned()]), Some("wide"));
        assert_eq!(backdrop_art(&game, &[]), Some("wide"));
    }
}
