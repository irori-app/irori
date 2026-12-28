//! Scrollable review of a frozen text payload, with bounded per-frame text shaping.
//! The footer always acts on the snapshot displayed when the dialog opened.
use super::clamped_modal_width;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

pub struct TextReview {
    pub title: SharedString,
    pub detail: SharedString,
    pub accept: SharedString,
    pub cancel: SharedString,
    pub previous: SharedString,
    pub next: SharedString,
}

struct Pages {
    text: SharedString,
    offsets: Vec<usize>,
    page: usize,
    previous: SharedString,
    next: SharedString,
}

fn offsets(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut start = 0;
    while text.len() - start > 4096 {
        let end = text.floor_char_boundary(start + 4096);
        let lines = text.get(start..end).unwrap_or_default();
        start = lines
            .rfind('\n')
            .filter(|&at| at >= 2048)
            .map_or(end, |at| start + at + 1);
        starts.push(start);
    }
    starts.push(text.len());
    starts
}

impl Render for Pages {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.offsets.len() - 1;
        let end = self.offsets[self.page + 1];
        let line = self
            .text
            .get(self.offsets[self.page]..end)
            .unwrap_or_default();
        let height = (crate::style::visible_size(w).height * 0.40).min(w.rem_size() * 22.);
        v_flex()
            .gap_2()
            .w_full()
            .child(
                div()
                    .id(("review-text", self.page))
                    .w_full()
                    .h(height)
                    .overflow_scroll()
                    .bg(cx.theme().background)
                    .rounded_lg()
                    .p_3()
                    .text_sm()
                    .child(line.to_owned()),
            )
            .when(count > 1, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .items_center()
                        .child(
                            Button::new("review-prev")
                                .debug_selector(|| "review-prev".into())
                                .outline()
                                .icon(IconName::ChevronLeft)
                                .accessibility_label(self.previous.clone())
                                .disabled(self.page == 0)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.page = this.page.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(format!("{} / {}", self.page + 1, count))
                        .child(
                            Button::new("review-next")
                                .debug_selector(|| "review-next".into())
                                .outline()
                                .icon(IconName::ChevronRight)
                                .accessibility_label(self.next.clone())
                                .disabled(self.page + 1 == count)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.page = (this.page + 1).min(count - 1);
                                    cx.notify();
                                })),
                        ),
                )
            })
    }
}

impl TextReview {
    pub fn open(
        self,
        text: String,
        window: &mut Window,
        cx: &mut App,
        on_confirm: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) {
        let text: SharedString = text.into();
        let view = cx.new(|_| Pages {
            text: text.clone(),
            offsets: offsets(&text),
            page: 0,
            previous: self.previous,
            next: self.next,
        });
        let confirm = std::rc::Rc::new(on_confirm);
        crate::components::open_dialog(window, cx, move |d, w, _| {
            let apply = confirm.clone();
            let value = text.clone();
            d.w(clamped_modal_width(48., w))
                .title(self.title.clone())
                .child(div().text_sm().child(self.detail.clone()))
                .child(view.clone())
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("review-cancel")
                                .debug_selector(|| "review-cancel".into())
                                .ghost()
                                .label(self.cancel.clone())
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(
                            Button::new("review-accept")
                                .debug_selector(|| "review-accept".into())
                                .primary()
                                .label(self.accept.clone())
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    apply(&value, w, cx);
                                }),
                        ),
                )
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn review_pages_keep_unicode_and_blank_lines() {
        for text in [
            "".to_owned(),
            "a".repeat(4096),
            "á".repeat(4097),
            format!("{}\n\n{}", "⚠".repeat(1500), "漢".repeat(3200)),
        ] {
            let pieces = super::offsets(&text);
            let pages: Vec<_> = pieces
                .windows(2)
                .map(|w| text.get(w[0]..w[1]).expect("valid boundary"))
                .collect();
            assert!(pages.iter().all(|p| p.len() <= 4096));
            assert_eq!(pages.concat(), text);
        }
    }
}
