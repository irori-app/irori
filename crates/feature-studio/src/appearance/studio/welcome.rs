//! First visit only. Existing tabs and project commands stay directly reachable.
use super::*;
use crate::host::style::KeyboardFocusable as _;
use gpui_kit::{
    Div, StatefulInteractiveElement as _,
    component::{Icon, Sizable as _},
};

impl Sheet {
    pub(in crate::appearance) fn welcome(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.change_page(Page::Looks, w, cx);
        if let Some(s) = self.studio.as_mut() {
            s.welcome = true;
        }
    }
    pub(super) fn welcome_cards(
        &self,
        s: &State,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut cards = h_flex().w_full().gap_3();
        let c = cx.theme();
        let accent = c.primary;
        let compact = crate::host::style::visible_size(w).height / w.rem_size() < 40.;
        for (i, (page, id, icon, title, hint)) in [
            (
                Page::Looks,
                "studio-welcome-looks",
                I::Palette,
                t("addons.look.looks"),
                t("addons.look.palette"),
            ),
            (
                Page::Layout,
                "studio-welcome-create",
                I::LayoutGrid,
                t("addons.studio.create_theme"),
                t("addons.look.styles"),
            ),
            (
                Page::Start,
                "studio-welcome-projects",
                I::FolderOpen,
                t("addons.studio.my_projects"),
                t("addons.studio.open"),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let owner = cx.weak_entity();
            let active = s.index == i && s.focus.is_focused(w);
            let card = v_flex()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_2()
                .rounded_lg()
                .bg(if active {
                    accent.opacity(0.09)
                } else {
                    c.secondary.opacity(0.55)
                })
                .border_1()
                .border_color(if active { accent } else { c.border })
                .when(!compact, |d| d.child(Self::swatch_card(i, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(Icon::new(icon).small().text_color(accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .debug_selector(move || format!("studio-entry-title-{i}"))
                                .child(title.clone()),
                        )
                        .child(Icon::new(I::ChevronRight).small()),
                )
                .child(muted(cx, hint).truncate())
                .id(id)
                .role(gpui_kit::Role::Button)
                .aria_label(title)
                .debug_selector(move || id.into())
                .when(!self.busy, |d| {
                    d.keyboard_focusable(cx)
                        .cursor_pointer()
                        .hover(move |d| d.bg(accent.opacity(0.12)).border_color(accent))
                        .on_click(move |_, w, cx| {
                            if let Some(view) = owner.upgrade() {
                                view.update(cx, |ed, cx| ed.change_page(page, w, cx))
                            }
                        })
                });
            cards = cards.child(card);
        }
        let view = v_flex()
            .w_full()
            .gap_2()
            .child(cards)
            .when(!compact, |e| {
                e.child(
                    div()
                        .text_sm()
                        .text_color(c.muted_foreground)
                        .child(t("addons.studio.samples")),
                )
            })
            .when(!self.recent.is_empty(), |v| v.child(self.recents(cx)))
            .child(self.canvas(s, w, cx));
        if crate::host::style::reduce_motion(cx) {
            view.into_any_element()
        } else {
            crate::host::motion::content_in("studio-welcome", view)
        }
    }
    fn swatch_card(i: usize, cx: &App) -> Div {
        use gpui_kit::{ObjectFit, StyledImage as _, img};
        let image = |index: usize| {
            img(art::source(preview::sample(index).image(i == 0)))
                .object_fit(ObjectFit::Cover)
                .rounded_md()
                .size_full()
        };
        let mut row = h_flex()
            .w_full()
            .h(rems(5.))
            .overflow_hidden()
            .rounded_md()
            .gap_2();
        match i {
            0 => row.child(
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .rounded_md()
                    .child(image(0))
                    .child(
                        h_flex()
                            .absolute()
                            .left_2()
                            .bottom_2()
                            .gap_1()
                            .p_1()
                            .rounded_lg()
                            .bg(cx.theme().background)
                            .children(
                                [
                                    cx.theme().primary,
                                    cx.theme().muted_foreground,
                                    cx.theme().foreground,
                                ]
                                .map(|ink| div().size(rems(0.85)).rounded_full().bg(ink)),
                            ),
                    ),
            ),
            1 => workbench::looks::thumbnail(irori_packs::scenes::Preset::Compact, 5., cx),
            _ => {
                for k in [2, 0, 1] {
                    row = row.child(
                        div()
                            .h(rems(5.))
                            .overflow_hidden()
                            .rounded_md()
                            .min_w_0()
                            .flex_1()
                            .child(image(k))
                            .debug_selector(move || format!("studio-project-cover-{k}")),
                    )
                }
                row
            }
        }
    }
    pub(super) fn welcome_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = self.studio.as_mut() else {
            return false;
        };
        if !s.welcome || s.pane != Page::Looks || self.busy {
            return false;
        }
        match key {
            "left" | "up" => s.index = (s.index + 2) % 3,
            "right" | "down" => s.index = (s.index + 1) % 3,
            "enter" | "space" => {
                let page = match s.index {
                    0 => Page::Looks,
                    1 => Page::Layout,
                    _ => Page::Start,
                };
                self.change_page(page, w, cx);
                return true;
            }
            _ => return false,
        }
        s.focus.focus(w, cx);
        cx.notify();
        true
    }
}
