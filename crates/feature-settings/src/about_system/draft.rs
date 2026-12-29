//! Keep the draft editable underneath its review so Back preserves every edit.
use super::*;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Textarea, TextareaState};
use irori_ui::components::{clamped_modal_width, review_text::TextReview};

pub(super) fn edit(
    way: Feedback,
    label: &'static str,
    body: String,
    window: &mut Window,
    cx: &mut App,
) {
    let draft = cx.new(|cx| TextareaState::new(window, cx).default_value(body));
    irori_ui::components::open_dialog(window, cx, move |dialog, w, _| {
        let field = draft.clone();
        dialog
            .w(clamped_modal_width(34., w))
            .title(t(way.label_key()))
            .child(div().h(rems(12.)).child(Textarea::new(&draft)))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("about-cancel-draft")
                            .debug_selector(|| "about-cancel-draft".into())
                            .ghost()
                            .label(t("settings.common.cancel"))
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        Button::new("about-review-draft")
                            .debug_selector(|| "about-review-draft".into())
                            .primary()
                            .label(t("settings.storage.review"))
                            .on_click(move |_, w, cx| {
                                let text = field.read(cx).value().to_string();
                                TextReview {
                                    title: t(way.label_key()),
                                    detail: t("settings.about.feedback.review"),
                                    accept: t("settings.about.feedback.github"),
                                    cancel: t("settings.common.cancel"),
                                    previous: t("ui.collections.previous"),
                                    next: t("ui.collections.next"),
                                }
                                .open(
                                    text,
                                    w,
                                    cx,
                                    move |reviewed, w, cx| {
                                        w.close_dialog(cx);
                                        cx.open_url(&feedback::new_issue(label, reviewed));
                                    },
                                );
                            }),
                    ),
            )
    });
}
