//! Overlay confirmation dialog, toast host, and controller hint bar.

use super::*;

impl OverlayView {
    pub(super) fn render_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choice = self.nav.confirm()?;
        let theme = cx.theme();
        let button = |id: &'static str, label: SharedString, focused: bool, danger: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .aria_selected(focused)
                .px_4()
                .py_2()
                .min_w_0()
                .truncate()
                .rounded(theme.radius)
                .border_2()
                .cursor_pointer()
                .map(|d| match (focused, danger) {
                    (true, true) => d
                        .bg(theme.danger)
                        .text_color(theme.background)
                        .border_color(theme.ring),
                    (true, false) => d.bg(theme.secondary).border_color(theme.ring),
                    (false, true) => d.text_color(theme.danger).border_color(theme.border),
                    (false, false) => d.border_color(theme.border),
                })
                .child(label)
        };
        let cancel = button(
            "overlay-quit-cancel",
            t("bigpicture.overlay.cancel"),
            choice == Choice::Cancel,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.nav.cancel_quit();
            cx.notify();
        }));
        let quit = button(
            "overlay-quit-confirm",
            t("bigpicture.overlay.quit_confirm"),
            choice == Choice::Quit,
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.nav.cancel_quit();
            this.quit(window, cx);
            cx.notify();
        }));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.background.opacity(0.85))
                .child(
                    v_flex()
                        .id("overlay-quit")
                        .role(Role::AlertDialog)
                        .aria_label(t_args(
                            "bigpicture.overlay.quit_title",
                            &[("title", self.title.as_ref())],
                        ))
                        .max_w(rems(28.))
                        .p_6()
                        .gap_4()
                        .rounded(theme.radius_lg)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .child(div().text_lg().font_semibold().child(t_args(
                            "bigpicture.overlay.quit_title",
                            &[("title", self.title.as_ref())],
                        )))
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(t("bigpicture.overlay.quit_description")),
                        )
                        .child(h_flex().gap_2().justify_end().child(cancel).child(quit)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_toast(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let toast = super::super::toasts(cx).current().cloned()?;
        let waiting = super::super::toasts(cx).waiting();
        Some(
            super::super::notice::card("overlay-toast", &toast, waiting, window, cx)
                .absolute()
                .top_4()
                .right_4()
                .w(rems(24.))
                .into_any_element(),
        )
    }

    pub(super) fn render_hints(&self, kind: ControllerKind, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hint = |input: GamepadInput, label: SharedString| {
            h_flex()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .rounded(theme.radius)
                        .bg(theme.muted)
                        .text_color(theme.foreground)
                        .child(kind.glyph(input)),
                )
                .child(div().min_w_0().truncate().child(label))
        };
        h_flex()
            .w_full()
            .gap_4()
            .justify_end()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(hint(GamepadInput::Confirm, t("bigpicture.overlay.select")))
            .child(hint(GamepadInput::Back, t("bigpicture.overlay.close")))
            .child(hint(GamepadInput::Guide, t("bigpicture.overlay.close")))
            .into_any_element()
    }
}

pub(super) fn tab_label(tab: Tab) -> SharedString {
    match tab {
        Tab::Home => t("bigpicture.overlay.tab.home"),
        Tab::Screenshots => t("bigpicture.overlay.tab.screenshots"),
        Tab::Achievements => t("bigpicture.overlay.tab.achievements"),
        Tab::Journal => t("bigpicture.overlay.tab.journal"),
        Tab::Controllers => t("bigpicture.overlay.tab.controllers"),
    }
}

/// How a note reads as an overlay row: its title, else the start of its
/// text, else that it is a moment marked to write later.
pub(super) fn note_label(note: &JournalEntry) -> SharedString {
    let words = if note.title.trim().is_empty() {
        note.text.lines().next().unwrap_or_default().trim()
    } else {
        note.title.trim()
    };
    if words.is_empty() {
        t("bigpicture.overlay.journal_marked")
    } else {
        SharedString::from(words.to_string())
    }
}
