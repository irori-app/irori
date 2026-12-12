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

/// Which input owns the currently open virtual keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OskTarget {
    Home,
    Library,
    LogFilter,
    ModStoreGames,
    ModStoreMods,
    MediaActivityGames,
}

/// Height reserved at the bottom of Home layouts while the OSK is open so the
/// active shelf/collection stays visible directly above the floating keyboard deck.
pub(super) fn dock_height(m: Metrics) -> f32 {
    if m.compact { 15.8 } else { 18.4 }
}

impl BigPictureView {
    /// Currently active OSK (if any) for the visible screen.
    pub(super) fn active_osk(&self) -> Option<(OskTarget, OskState)> {
        if self.overlay == Some(super::Overlay::MediaActivity)
            && let Some(osk) = self.media_activity.as_ref().and_then(|st| st.osk)
        {
            return Some((OskTarget::MediaActivityGames, osk));
        }
        if self.overlay == Some(super::Overlay::ModStore)
            && let Some(ms) = self.mod_store.as_ref()
            && let Some(osk) = ms.osk
        {
            let target = if ms.osk_for_games {
                OskTarget::ModStoreGames
            } else {
                OskTarget::ModStoreMods
            };
            return Some((target, osk));
        }
        if self.page.is_some() {
            return self.log_filter.osk.map(|o| (OskTarget::LogFilter, o));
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
        self.emit_cue(crate::nav_sound::Cue::KeyboardOpen, cx);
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
            OskTarget::LogFilter => {
                self.log_filter.osk = None;
            }
            OskTarget::ModStoreGames => {
                if let Some(ms) = &mut self.mod_store {
                    ms.osk = None;
                    let visible = ms.filtered_game_indices().len();
                    ms.game_ix = ms.game_ix.min(visible.saturating_sub(1));
                }
                self.reload_mod_store(cx);
            }
            OskTarget::ModStoreMods => {
                if let Some(ms) = &mut self.mod_store {
                    ms.osk = None;
                }
                self.reload_mod_store(cx);
            }
            OskTarget::MediaActivityGames => {
                if let Some(st) = &mut self.media_activity {
                    st.osk = None;
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                }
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
        let prev_len = query.chars().count();
        let outcome = osk.handle_input(input, &mut query);
        self.set_osk_state(target, osk);
        self.apply_osk_outcome(target, outcome, query, prev_len, window, cx);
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
        let prev_len = query.chars().count();
        let outcome = osk.activate_key(key, &mut query);
        self.set_osk_state(target, osk);
        self.apply_osk_outcome(target, outcome, query, prev_len, window, cx);
        self.focus.focus(window, cx);
    }

    fn osk_query(&self, target: OskTarget, cx: &Context<Self>) -> String {
        match target {
            OskTarget::Home => self.home_search.input.read(cx).value().to_string(),
            OskTarget::Library => self.library.search.read(cx).value().to_string(),
            OskTarget::LogFilter => self.log_filter.input.read(cx).value().to_string(),
            OskTarget::ModStoreGames => self
                .mod_store
                .as_ref()
                .map(|ms| ms.game_query.clone())
                .unwrap_or_default(),
            OskTarget::ModStoreMods => self
                .mod_store
                .as_ref()
                .map(|ms| ms.query.clone())
                .unwrap_or_default(),
            OskTarget::MediaActivityGames => self
                .media_activity
                .as_ref()
                .map(|st| st.media_query.clone())
                .unwrap_or_default(),
        }
    }

    fn set_osk_state(&mut self, target: OskTarget, osk: OskState) {
        match target {
            OskTarget::Home => self.home_search.osk = Some(osk),
            OskTarget::Library => self.library.osk = Some(osk),
            OskTarget::LogFilter => self.log_filter.osk = Some(osk),
            OskTarget::ModStoreGames | OskTarget::ModStoreMods => {
                if let Some(ms) = &mut self.mod_store {
                    ms.osk = Some(osk);
                }
            }
            OskTarget::MediaActivityGames => {
                if let Some(st) = &mut self.media_activity {
                    st.osk = Some(osk);
                }
            }
        }
    }

    fn apply_osk_outcome(
        &mut self,
        target: OskTarget,
        outcome: OskOutcome,
        query: String,
        prev_len: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            OskOutcome::QueryChanged => {
                let cue = if query.chars().count() < prev_len {
                    crate::nav_sound::Cue::KeyboardBackspace
                } else {
                    crate::nav_sound::Cue::KeyboardKey
                };
                self.emit_cue(cue, cx);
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
                    OskTarget::LogFilter => {
                        self.log_filter
                            .input
                            .update(cx, |s, cx| s.set_value(query, window, cx));
                    }
                    OskTarget::ModStoreGames => {
                        if let Some(ms) = &mut self.mod_store {
                            ms.game_query = query;
                            ms.game_ix = 0;
                            ms.games_scroll.scroll_to_item(0);
                        }
                    }
                    OskTarget::ModStoreMods => {
                        if let Some(ms) = &mut self.mod_store {
                            ms.query = query;
                        }
                    }
                    OskTarget::MediaActivityGames => {
                        if let Some(st) = &mut self.media_activity {
                            st.media_query = query;
                            st.ix = 0;
                            st.scroll.scroll_to_item(0);
                        }
                    }
                }
                self.after_focus_change(cx);
            }
            OskOutcome::CloseToGrid => {
                self.emit_cue(crate::nav_sound::Cue::MenuClose, cx);
                self.close_osk(cx);
            }
            OskOutcome::LayerChanged => {
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                cx.notify();
            }
            OskOutcome::Moved => cx.notify(),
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
            OskTarget::Home => Some(self.home_search.games.len()),
            OskTarget::Library => Some(self.library.games.len()),
            OskTarget::LogFilter => None,
            OskTarget::ModStoreGames => self
                .mod_store
                .as_ref()
                .map(|ms| ms.filtered_game_indices().len()),
            OskTarget::ModStoreMods => None,
            OskTarget::MediaActivityGames => Some(self.media_activity_item_count(cx)),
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
            OskTarget::LogFilter => t("bigpicture.log.filter_placeholder"),
            OskTarget::ModStoreGames | OskTarget::MediaActivityGames => {
                t("bigpicture.mods.filter_games")
            }
            OskTarget::ModStoreMods => t("bigpicture.mods.search_placeholder"),
        };
        let match_label = matches.map(|m| {
            if m == 1 {
                t("bigpicture.search.matches_one")
            } else {
                t_args(
                    "bigpicture.search.matches_other",
                    &[("count", m.to_string().as_str())],
                )
            }
        });
        let key_h = if m.compact { 2.45 } else { 2.9 };
        let kind = super::glyphs::active_kind(cx);
        let rows = osk.rows();
        let mut row_els = Vec::with_capacity(rows.len());
        for (ri, row) in rows.iter().enumerate() {
            let mut key_els = Vec::with_capacity(row.len());
            for (ci, &key) in row.iter().enumerate() {
                let focused = ri == osk.row && ci == osk.col;
                let (label, icon, is_char, is_shift_on, is_done, shortcut) = match key {
                    OskKey::Char(ch) => {
                        let shown = if osk.layer == OskLayer::Alpha {
                            SharedString::from(ch.to_lowercase())
                        } else {
                            SharedString::new_static(ch)
                        };
                        (shown, None, true, false, false, None)
                    }
                    OskKey::Shift => (
                        t("bigpicture.osk.shift"),
                        Some(IconName::ArrowUp),
                        false,
                        osk.layer == OskLayer::Upper,
                        false,
                        None,
                    ),
                    OskKey::Backspace => (
                        SharedString::default(),
                        Some(IconName::ArrowLeft),
                        false,
                        false,
                        false,
                        kind.map(|k| k.glyph(GamepadInput::Alt)),
                    ),
                    OskKey::Space => (
                        t("bigpicture.osk.space"),
                        None,
                        false,
                        false,
                        false,
                        kind.map(|k| k.glyph(GamepadInput::Search)),
                    ),
                    OskKey::Clear => (t("bigpicture.osk.clear"), None, false, false, false, None),
                    OskKey::ToggleLayer => (
                        t(match osk.layer {
                            OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                            OskLayer::Symbols => "bigpicture.osk.accents",
                            OskLayer::Accents => "bigpicture.osk.letters",
                        }),
                        None,
                        false,
                        false,
                        false,
                        kind.map(|k| k.glyph(GamepadInput::NextPage)),
                    ),
                    OskKey::Done => (
                        match matches {
                            Some(count) => t_args(
                                "bigpicture.osk.done",
                                &[("count", count.to_string().as_str())],
                            ),
                            None => t("bigpicture.hint.done"),
                        },
                        Some(IconName::Check),
                        false,
                        false,
                        true,
                        None,
                    ),
                };
                let aria = if label.is_empty() {
                    t("bigpicture.osk.backspace")
                } else {
                    label.clone()
                };
                // Edge-to-edge console keyboard geometry: letter keys share equal
                // flex columns while utility/action keys hold crisp fixed proportions.
                let fixed_w: Option<f32> = match key {
                    OskKey::Backspace => Some(if m.compact { 5.4 } else { 7.4 }),
                    OskKey::Shift => Some(if m.compact { 5.4 } else { 6.8 }),
                    OskKey::ToggleLayer => Some(if m.compact { 5.2 } else { 6.6 }),
                    OskKey::Clear => Some(if m.compact { 4.8 } else { 5.8 }),
                    OskKey::Done => Some(if m.compact { 10.5 } else { 14.0 }),
                    OskKey::Char(_) | OskKey::Space => None,
                };
                let badge_bg = if focused {
                    c.primary_foreground.opacity(0.18)
                } else {
                    c.foreground.opacity(0.10)
                };
                let badge_fg = if focused {
                    c.primary_foreground.opacity(0.92)
                } else {
                    c.muted_foreground.opacity(0.92)
                };
                key_els.push(
                    h_flex()
                        .id(SharedString::from(format!("bp-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .aria_label(aria)
                        .aria_selected(focused)
                        .when(focused, |d| d.aria_active_descendant())
                        .map(|d| match fixed_w {
                            Some(w) => d.flex_shrink_0().w(rems(w)),
                            None => d.flex_1().min_w_0(),
                        })
                        .h(rems(key_h))
                        .px_2()
                        .gap_1p5()
                        .items_center()
                        .justify_center()
                        .rounded(rems(0.55))
                        .border_1()
                        .border_b_2()
                        .cursor_pointer()
                        .map(|d| {
                            if is_char {
                                d.text_lg().font_semibold()
                            } else {
                                d.text_sm().font_semibold()
                            }
                        })
                        .map(|d| {
                            if focused {
                                d.bg(c.primary)
                                    .border_color(c.ring)
                                    .text_color(c.primary_foreground)
                                    .shadow_md()
                            } else if is_done {
                                d.bg(c.primary.opacity(0.18))
                                    .border_color(c.primary.opacity(0.55))
                                    .text_color(c.foreground)
                                    .hover(|s| s.bg(c.primary.opacity(0.28)))
                            } else if is_shift_on {
                                d.bg(c.primary.opacity(0.22))
                                    .border_color(c.primary.opacity(0.68))
                                    .text_color(c.foreground)
                                    .hover(|s| s.bg(c.primary.opacity(0.30)))
                            } else if is_char {
                                d.bg(c.foreground.opacity(0.095))
                                    .border_color(c.foreground.opacity(0.13))
                                    .text_color(c.foreground)
                                    .hover(|s| s.bg(c.foreground.opacity(0.18)))
                            } else {
                                d.bg(c.foreground.opacity(0.045))
                                    .border_color(c.foreground.opacity(0.10))
                                    .text_color(c.foreground.opacity(0.86))
                                    .hover(|s| s.bg(c.foreground.opacity(0.12)))
                            }
                        })
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .when_some(shortcut, |d, glyph| {
                            d.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(rems(0.3))
                                    .bg(badge_bg)
                                    .text_xs()
                                    .font_bold()
                                    .text_color(badge_fg)
                                    .child(glyph),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.click_osk_key(ri, ci, key, window, cx);
                        }))
                        .into_any_element(),
                );
            }
            row_els.push(h_flex().w_full().gap(rems(0.42)).children(key_els));
        }

        let layer_tag = match osk.layer {
            OskLayer::Alpha => "abc",
            OskLayer::Upper => "ABC",
            OskLayer::Symbols => "123",
            OskLayer::Accents => "áéç",
        };
        let header =
            h_flex()
                .w_full()
                .gap_2p5()
                .items_center()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .h(rems(2.9))
                        .px_3p5()
                        .gap_2p5()
                        .items_center()
                        .rounded(rems(0.65))
                        .bg(c.background.opacity(0.72))
                        .border_1()
                        .border_color(if query.is_empty() {
                            c.border.opacity(0.8)
                        } else {
                            c.primary.opacity(0.65)
                        })
                        .child(Icon::new(IconName::Search).small().text_color(
                            if query.is_empty() {
                                c.muted_foreground
                            } else {
                                c.primary
                            },
                        ))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_0p5()
                                .text_lg()
                                .map(|d| {
                                    if query.is_empty() {
                                        d.text_base()
                                            .text_color(c.muted_foreground)
                                            .child(placeholder)
                                    } else {
                                        d.font_semibold()
                                            .text_color(c.foreground)
                                            .child(div().min_w_0().truncate().child(query))
                                            .child(
                                                div()
                                                    .w(px(2.5))
                                                    .h(rems(1.25))
                                                    .rounded_full()
                                                    .bg(c.primary),
                                            )
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_2()
                                .py_0p5()
                                .rounded(rems(0.35))
                                .bg(c.foreground.opacity(0.08))
                                .text_xs()
                                .font_bold()
                                .text_color(c.muted_foreground)
                                .child(layer_tag),
                        ),
                )
                .when_some(match_label, |d, label| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .h(rems(2.9))
                            .px_3p5()
                            .flex()
                            .items_center()
                            .rounded(rems(0.65))
                            .bg(c.foreground.opacity(0.08))
                            .border_1()
                            .border_color(c.border.opacity(0.5))
                            .text_sm()
                            .font_semibold()
                            .text_color(c.foreground.opacity(0.88))
                            .child(label),
                    )
                });

        let deck = v_flex()
            .id("bp-osk")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.chip.search"))
            .w_full()
            .max_w(rems(if m.compact { 46.0 } else { 54.0 }))
            .px(rems(if m.compact { 1.0 } else { 1.4 }))
            .py(rems(if m.compact { 0.85 } else { 1.05 }))
            .gap(rems(0.75))
            .rounded(rems(1.05))
            .bg(c.popover.opacity(0.92))
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .child(header)
            .child(v_flex().w_full().gap(rems(0.42)).children(row_els));

        Some(
            h_flex()
                .absolute()
                .left_0()
                .right_0()
                .bottom(rems(m.hints + 0.65))
                .px(rems(m.gutter))
                .justify_center()
                .child(rise_in(SharedString::new_static("bp-osk-dock"), deck, 16.))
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
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .max_w(rems(36.))
                    .h(rems(2.6))
                    .px_3p5()
                    .items_center()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.08))
                    .border_1()
                    .border_color(c.border)
                    .child(
                        Input::new(&self.home_search.input)
                            .appearance(false)
                            .large()
                            .cleanable(true),
                    ),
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
