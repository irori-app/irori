//! Controller on-screen virtual keyboard (OSK) docked at the bottom of the
//! Home and Library tabs, plus the Home tab's inline keyboard search bar.
//! Every key press updates the search query immediately so the games above
//! filter live as the user types.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::{BigPictureView, Colors, LibraryFocus, Tab};
use crate::gamepad::GamepadInput;
use crate::layout::{CHIPS, Metrics};
use crate::model::Chip;
use crate::osk::{OskKey, OskLayer, OskOutcome, OskState};

/// Which tab owns the currently open virtual keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OskTarget {
    Home,
    Library,
}

/// Height reserved at the bottom of Home layouts while the OSK is open so the
/// active shelf/collection stays visible directly above the keyboard.
pub(super) fn dock_height(m: Metrics) -> f32 {
    if m.compact { 14.5 } else { 16.75 }
}

impl BigPictureView {
    /// Currently active OSK (if any) for the visible tab.
    pub(super) fn active_osk(&self) -> Option<(OskTarget, OskState)> {
        if self.page.is_some() {
            return None;
        }
        match self.tab {
            Tab::Home => self.home_search.osk.map(|o| (OskTarget::Home, o)),
            Tab::Library => self.library.osk.map(|o| (OskTarget::Library, o)),
        }
    }

    /// Open the virtual keyboard for controller search on the Library tab.
    pub(super) fn open_osk(&mut self, cx: &mut Context<Self>) {
        self.library.searching = false;
        self.library.osk = Some(OskState::default());
        cx.notify();
    }

    /// Close the active virtual keyboard and restore focus to the filtered
    /// games.
    pub(super) fn close_osk(&mut self, cx: &mut Context<Self>) {
        let Some((target, _)) = self.active_osk() else {
            return;
        };
        match target {
            OskTarget::Home => {
                self.home_search.osk = None;
                if self.home_search.query.is_empty() {
                    self.home_search.row_id = None;
                    self.home_search.games.clear();
                }
            }
            OskTarget::Library => {
                self.library.osk = None;
                self.library.focus = if self.library.games.is_empty() {
                    LibraryFocus::Chips(Chip::ALL.len().saturating_sub(1))
                } else {
                    LibraryFocus::Grid
                };
            }
        }
        self.after_focus_change(cx);
    }

    /// Route a controller/keyboard action while the OSK is open.
    pub(super) fn osk_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((target, mut osk)) = self.active_osk() else {
            return;
        };
        let mut query = self.osk_query(target, cx);
        let outcome = osk.handle_input(input, &mut query);
        self.set_osk_state(target, osk);
        self.apply_osk_outcome(target, outcome, query, window, cx);
    }

    fn click_osk_key(
        &mut self,
        row: usize,
        col: usize,
        key: OskKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((target, mut osk)) = self.active_osk() else {
            return;
        };
        osk.row = row;
        osk.col = col;
        let mut query = self.osk_query(target, cx);
        let outcome = osk.activate_key(key, &mut query);
        self.set_osk_state(target, osk);
        self.apply_osk_outcome(target, outcome, query, window, cx);
        self.focus.focus(window, cx);
    }

    fn osk_query(&self, target: OskTarget, cx: &Context<Self>) -> String {
        match target {
            OskTarget::Home => self.home_search.input.read(cx).value().to_string(),
            OskTarget::Library => self.library.search.read(cx).value().to_string(),
        }
    }

    fn set_osk_state(&mut self, target: OskTarget, osk: OskState) {
        match target {
            OskTarget::Home => self.home_search.osk = Some(osk),
            OskTarget::Library => self.library.osk = Some(osk),
        }
    }

    fn apply_osk_outcome(
        &mut self,
        target: OskTarget,
        outcome: OskOutcome,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            OskOutcome::QueryChanged => {
                match target {
                    OskTarget::Home => {
                        self.home_search
                            .input
                            .update(cx, |s, cx| s.set_value(query, window, cx));
                        self.sync_home_search(cx);
                    }
                    OskTarget::Library => {
                        self.library
                            .search
                            .update(cx, |s, cx| s.set_value(query, window, cx));
                        self.refresh(cx);
                    }
                }
                self.after_focus_change(cx);
            }
            OskOutcome::CloseToGrid => self.close_osk(cx),
            OskOutcome::LayerChanged | OskOutcome::Moved => cx.notify(),
            OskOutcome::None => {}
        }
    }

    pub(super) fn render_osk(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (target, osk) = self.active_osk()?;
        let query = self.osk_query(target, cx);
        let matches = match target {
            OskTarget::Home => self.home_search.games.len(),
            OskTarget::Library => self.library.games.len(),
        };
        let placeholder = match target {
            OskTarget::Home => self
                .home_search_row_title()
                .map(|name| {
                    t_args(
                        "bigpicture.search.in_collection",
                        &[("name", name.as_str())],
                    )
                })
                .unwrap_or_else(|| t("bigpicture.search.placeholder")),
            OskTarget::Library => t("bigpicture.search.placeholder"),
        };
        let match_label = if matches == 1 {
            t("bigpicture.search.matches_one")
        } else {
            t_args(
                "bigpicture.search.matches_other",
                &[("count", matches.to_string().as_str())],
            )
        };
        let key_h = if m.compact { 2.35 } else { 2.75 };
        let rows = osk.rows();
        let mut row_els = Vec::with_capacity(rows.len());
        for (ri, row) in rows.iter().enumerate() {
            let mut key_els = Vec::with_capacity(row.len());
            for (ci, &key) in row.iter().enumerate() {
                let focused = ri == osk.row && ci == osk.col;
                let (label, icon, weight_wide, is_done) = match key {
                    OskKey::Char(ch) => (SharedString::new_static(ch), None, 1u8, false),
                    OskKey::Backspace => {
                        (SharedString::default(), Some(IconName::ArrowLeft), 2, false)
                    }
                    OskKey::Space => (t("bigpicture.osk.space"), None, 4, false),
                    OskKey::Clear => (t("bigpicture.osk.clear"), None, 2, false),
                    OskKey::ToggleLayer => (
                        t(match osk.layer {
                            OskLayer::Alpha => "bigpicture.osk.symbols",
                            OskLayer::Symbols => "bigpicture.osk.letters",
                        }),
                        None,
                        2,
                        false,
                    ),
                    OskKey::Done => (
                        t_args(
                            "bigpicture.osk.done",
                            &[("count", matches.to_string().as_str())],
                        ),
                        Some(IconName::Check),
                        3,
                        true,
                    ),
                };
                let max_w = match weight_wide {
                    4 => 22.0,
                    3 => 13.0,
                    2 => 8.5,
                    _ => 4.75,
                };
                let aria = if label.is_empty() {
                    t("bigpicture.osk.backspace")
                } else {
                    label.clone()
                };
                key_els.push(
                    h_flex()
                        .id(SharedString::from(format!("bp-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .aria_label(aria)
                        .aria_selected(focused)
                        .when(focused, |d| d.aria_active_descendant())
                        .flex_1()
                        .max_w(rems(max_w))
                        .h(rems(key_h))
                        .px_2()
                        .gap_1p5()
                        .items_center()
                        .justify_center()
                        .rounded(c.radius)
                        .border_1()
                        .cursor_pointer()
                        .text_base()
                        .font_bold()
                        .map(|d| {
                            if focused {
                                d.bg(c.foreground)
                                    .border_color(c.foreground)
                                    .text_color(c.background)
                            } else if is_done {
                                d.bg(c.primary.opacity(0.2))
                                    .border_color(c.primary.opacity(0.55))
                                    .text_color(c.foreground)
                                    .hover(|s| s.bg(c.primary.opacity(0.3)))
                            } else {
                                d.bg(c.foreground.opacity(0.08))
                                    .border_color(c.border.opacity(0.6))
                                    .text_color(c.foreground)
                                    .hover(|s| s.bg(c.foreground.opacity(0.16)))
                            }
                        })
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.click_osk_key(ri, ci, key, window, cx);
                        }))
                        .into_any_element(),
                );
            }
            row_els.push(
                h_flex()
                    .w_full()
                    .justify_center()
                    .gap_1p5()
                    .children(key_els),
            );
        }

        let header = h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h(rems(2.6))
                    .px_3p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(c.radius)
                    .bg(c.background.opacity(0.75))
                    .border_1()
                    .border_color(c.ring.opacity(0.65))
                    .child(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(c.muted_foreground),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_0p5()
                            .text_base()
                            .map(|d| {
                                if query.is_empty() {
                                    d.text_color(c.muted_foreground).child(placeholder)
                                } else {
                                    d.font_bold()
                                        .text_color(c.foreground)
                                        .child(div().min_w_0().truncate().child(query))
                                        .child(
                                            div()
                                                .w(px(2.))
                                                .h(rems(1.1))
                                                .rounded_full()
                                                .bg(c.primary),
                                        )
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.1))
                    .text_sm()
                    .font_semibold()
                    .text_color(c.foreground.opacity(0.85))
                    .child(match_label),
            );

        let dock = v_flex()
            .id("bp-osk")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.chip.search"))
            .w_full()
            .px(rems(m.gutter))
            .py_3()
            .gap_2p5()
            .bg(c.popover.opacity(0.96))
            .border_t_1()
            .border_color(c.border)
            .shadow_lg()
            .child(header)
            .child(v_flex().w_full().gap_1p5().children(row_els));

        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(rems(m.hints))
                .child(rise_in(SharedString::new_static("bp-osk-dock"), dock, 16.))
                .into_any_element(),
        )
    }

    /// Physical-keyboard inline search bar for the active Home collection.
    pub(super) fn render_home_search(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.home_search.games.len();
        let count_label = if count == 1 {
            t("bigpicture.search.matches_one")
        } else {
            t_args(
                "bigpicture.search.matches_other",
                &[("count", count.to_string().as_str())],
            )
        };
        h_flex()
            .id("bp-home-search")
            .key_context(crate::SEARCH_CONTEXT)
            .on_action(cx.listener(|this, _: &crate::CloseSearch, window, cx| {
                this.close_home_search_input(window, cx);
            }))
            .absolute()
            .left_0()
            .right_0()
            .top(rems(m.top_bar))
            .h(rems(CHIPS))
            .px(rems(m.gutter))
            .gap_3()
            .items_center()
            .bg(c.background.opacity(0.96))
            .border_b_1()
            .border_color(c.border.opacity(0.75))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(rems(36.))
                    .child(Input::new(&self.home_search.input).large().cleanable(true)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.08))
                    .text_sm()
                    .font_semibold()
                    .text_color(c.foreground.opacity(0.8))
                    .child(count_label),
            )
            .into_any_element()
    }
}
