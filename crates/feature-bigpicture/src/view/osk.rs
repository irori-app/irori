//! Controller on-screen virtual keyboard (OSK) docked at the bottom of the
//! Home and Library tabs, plus the Home tab's inline keyboard search bar.
//! Every key press updates the search query immediately so the games above
//! filter live as the user types.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::row_helpers::{bp_chip, bp_h_box, bp_tag, bp_v_box};
use super::{BigPictureView, Colors, LibraryFocus, Tab};
use crate::gamepad::{ControllerKind, GamepadInput};
use crate::layout::{CHIPS, Metrics};
use crate::model::Chip;
use crate::nav_sound::Cue;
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
    FilePickerSaveName,
}

/// Height reserved at the bottom of Home layouts while the OSK is open so the
/// active shelf/collection stays visible directly above the floating keyboard deck.
pub(super) fn dock_height(m: Metrics) -> f32 {
    if m.compact { 15.8 } else { 18.4 }
}

fn format_match_count(count: usize) -> SharedString {
    if count == 1 {
        t("bigpicture.search.matches_one")
    } else {
        t_args(
            "bigpicture.search.matches_other",
            &[("count", count.to_string().as_str())],
        )
    }
}

fn osk_key_spec(
    key: OskKey,
    layer: OskLayer,
    matches: Option<usize>,
    kind: Option<ControllerKind>,
    compact: bool,
) -> (
    SharedString,
    Option<IconName>,
    Option<&'static str>,
    Option<f32>,
) {
    let g = |inp| kind.map(|k| k.glyph(inp));
    let w = |cw, fw| Some(if compact { cw } else { fw });
    match key {
        OskKey::Char(ch) => {
            let s = if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            };
            (s, None, None, None)
        }
        OskKey::Shift => (
            t("bigpicture.osk.shift"),
            Some(IconName::ArrowUp),
            None,
            w(5.4, 6.8),
        ),
        OskKey::Backspace => (
            SharedString::default(),
            Some(IconName::ArrowLeft),
            g(GamepadInput::Alt),
            w(5.4, 7.4),
        ),
        OskKey::Space => (
            t("bigpicture.osk.space"),
            None,
            g(GamepadInput::Search),
            None,
        ),
        OskKey::Enter => (t("bigpicture.osk.enter"), None, None, w(5.0, 6.2)),
        OskKey::Escape => (t("bigpicture.osk.esc"), None, None, w(5.0, 6.2)),
        OskKey::Clear => (t("bigpicture.osk.clear"), None, None, w(4.8, 5.8)),
        OskKey::ToggleLayer => (
            t(match layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            }),
            None,
            g(GamepadInput::NextPage),
            w(5.2, 6.6),
        ),
        OskKey::Done => (
            match matches {
                Some(n) => t_args("bigpicture.osk.done", &[("count", n.to_string().as_str())]),
                None => t("bigpicture.hint.done"),
            },
            Some(IconName::Check),
            None,
            w(10.5, 14.0),
        ),
    }
}

fn osk_key_colors(
    key: OskKey,
    focused: bool,
    shift_on: bool,
    c: Colors,
) -> (Hsla, Hsla, Hsla, Option<Hsla>) {
    if focused {
        return (c.primary, c.ring, c.primary_foreground, None);
    }
    let (base, bg_a, bd_a, fg, hv_a) = if key == OskKey::Done {
        (c.primary, 0.18, 0.55, c.foreground, 0.28)
    } else if shift_on {
        (c.primary, 0.22, 0.68, c.foreground, 0.30)
    } else if matches!(key, OskKey::Char(_)) {
        (c.foreground, 0.095, 0.13, c.foreground, 0.18)
    } else {
        (c.foreground, 0.045, 0.10, c.foreground.opacity(0.86), 0.12)
    };
    (
        base.opacity(bg_a),
        base.opacity(bd_a),
        fg,
        Some(base.opacity(hv_a)),
    )
}

impl BigPictureView {
    fn osk_input_entity(&self, target: OskTarget) -> Option<Entity<InputState>> {
        Some(match target {
            OskTarget::Home => self.home_search.input.clone(),
            OskTarget::Library => self.library.search.clone(),
            OskTarget::LogFilter => self.log_filter.input.clone(),
            _ => return None,
        })
    }

    fn osk_slot_mut(&mut self, target: OskTarget) -> Option<&mut Option<OskState>> {
        match target {
            OskTarget::Home => Some(&mut self.home_search.osk),
            OskTarget::Library => Some(&mut self.library.osk),
            OskTarget::LogFilter => Some(&mut self.log_filter.osk),
            OskTarget::ModStoreGames | OskTarget::ModStoreMods => {
                self.mod_store.as_mut().map(|ms| &mut ms.osk)
            }
            OskTarget::MediaActivityGames => self.media_activity.as_mut().map(|st| &mut st.osk),
            OskTarget::FilePickerSaveName => self.file_picker.as_mut().map(|fp| &mut fp.osk),
        }
    }

    /// Currently active OSK (if any) for the visible screen.
    pub(super) fn active_osk(&self) -> Option<(OskTarget, OskState)> {
        if self.overlay == Some(super::Overlay::FilePicker)
            && let Some(osk) = self.file_picker.as_ref().and_then(|fp| fp.osk)
        {
            return Some((OskTarget::FilePickerSaveName, osk));
        }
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
        self.emit_cue(Cue::KeyboardOpen, cx);
        cx.notify();
    }

    /// Close the active virtual keyboard and restore focus to the filtered
    /// games.
    pub(super) fn close_osk(&mut self, cx: &mut Context<Self>) {
        let Some((target, _)) = self.active_osk() else {
            return;
        };
        if let Some(slot) = self.osk_slot_mut(target) {
            *slot = None;
        }
        match target {
            OskTarget::Home if self.home_search.query.is_empty() => {
                self.home_search.row_id = None;
                self.home_search.games.clear();
            }
            OskTarget::Library => {
                self.library.focus = if self.library.games.is_empty() {
                    LibraryFocus::Chips(Chip::ALL.len().saturating_sub(1))
                } else {
                    LibraryFocus::Grid
                };
            }
            OskTarget::ModStoreGames | OskTarget::ModStoreMods => {
                if target == OskTarget::ModStoreGames
                    && let Some(ms) = &mut self.mod_store
                {
                    let visible = ms.filtered_game_indices().len();
                    ms.game_ix = ms.game_ix.min(visible.saturating_sub(1));
                }
                self.reload_mod_store(cx);
            }
            OskTarget::MediaActivityGames => {
                if let Some(st) = &mut self.media_activity {
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                }
            }
            _ => {}
        }
        self.after_focus_change(cx);
    }

    fn run_osk_action(
        &mut self,
        f: impl FnOnce(&mut OskState, &mut String) -> OskOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((target, mut osk)) = self.active_osk() else {
            return false;
        };
        let mut query = self.osk_query(target, cx);
        let prev_len = query.chars().count();
        let outcome = f(&mut osk, &mut query);
        if let Some(slot) = self.osk_slot_mut(target) {
            *slot = Some(osk);
        }
        self.apply_osk_outcome(target, outcome, query, prev_len, window, cx);
        true
    }

    /// Route a controller/keyboard action while the OSK is open.
    pub(super) fn osk_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_osk_action(|osk, q| osk.handle_input(input, q), window, cx);
    }

    fn osk_query(&self, target: OskTarget, cx: &Context<Self>) -> String {
        if let Some(input) = self.osk_input_entity(target) {
            return input.read(cx).value().to_string();
        }
        match target {
            OskTarget::ModStoreGames => self
                .mod_store
                .as_ref()
                .map_or_else(String::new, |ms| ms.game_query.clone()),
            OskTarget::ModStoreMods => self
                .mod_store
                .as_ref()
                .map_or_else(String::new, |ms| ms.query.clone()),
            OskTarget::MediaActivityGames => self
                .media_activity
                .as_ref()
                .map_or_else(String::new, |st| st.media_query.clone()),
            OskTarget::FilePickerSaveName => self
                .file_picker
                .as_ref()
                .and_then(|fp| match &fp.mode {
                    super::file_picker::FilePickerMode::SaveFile { filename, .. } => {
                        Some(filename.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default(),
            _ => String::new(),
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
                self.emit_cue(
                    if query.chars().count() < prev_len {
                        Cue::KeyboardBackspace
                    } else {
                        Cue::KeyboardKey
                    },
                    cx,
                );
                if let Some(input) = self.osk_input_entity(target) {
                    input.update(cx, |s, cx| s.set_value(query, window, cx));
                    if target == OskTarget::Home {
                        self.sync_home_search(cx);
                    } else if target == OskTarget::Library {
                        self.refresh(cx);
                    }
                } else if target == OskTarget::ModStoreGames {
                    if let Some(ms) = &mut self.mod_store {
                        ms.game_query = query;
                        ms.game_ix = 0;
                        ms.games_scroll.scroll_to_item(0);
                    }
                } else if target == OskTarget::ModStoreMods {
                    if let Some(ms) = &mut self.mod_store {
                        ms.query = query;
                    }
                } else if target == OskTarget::FilePickerSaveName {
                    if let Some(fp) = &mut self.file_picker
                        && let super::file_picker::FilePickerMode::SaveFile { filename, .. } =
                            &mut fp.mode
                    {
                        *filename = query;
                    }
                } else if let Some(st) = &mut self.media_activity {
                    st.media_query = query;
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                }
                self.after_focus_change(cx);
            }
            OskOutcome::CloseToGrid => {
                self.emit_cue(Cue::MenuClose, cx);
                self.close_osk(cx);
            }
            OskOutcome::LayerChanged => {
                self.emit_cue(Cue::Toggle, cx);
                cx.notify();
            }
            OskOutcome::Moved => cx.notify(),
            OskOutcome::SpecialKey(_) | OskOutcome::None => {}
        }
    }

    fn osk_matches_and_placeholder(
        &self,
        target: OskTarget,
        cx: &Context<Self>,
    ) -> (Option<usize>, SharedString) {
        match target {
            OskTarget::Home => (
                Some(self.home_search.games.len()),
                self.home_search_row_title()
                    .map(|n| t_args("bigpicture.search.in_collection", &[("name", n.as_str())]))
                    .unwrap_or_else(|| t("bigpicture.search.placeholder")),
            ),
            OskTarget::Library => (
                Some(self.library.games.len()),
                t("bigpicture.search.placeholder"),
            ),
            OskTarget::LogFilter => (None, t("bigpicture.log.filter_placeholder")),
            OskTarget::ModStoreGames => (
                self.mod_store
                    .as_ref()
                    .map(|ms| ms.filtered_game_indices().len()),
                t("bigpicture.mods.filter_games"),
            ),
            OskTarget::ModStoreMods => (None, t("bigpicture.mods.search_placeholder")),
            OskTarget::MediaActivityGames => (
                Some(self.media_activity_item_count(cx)),
                t("bigpicture.mods.filter_games"),
            ),
            OskTarget::FilePickerSaveName => (None, t("bigpicture.picker.filename_placeholder")),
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
        let (matches, placeholder) = self.osk_matches_and_placeholder(target, cx);
        let key_h = if m.compact { 2.45 } else { 2.9 };
        let kind = super::glyphs::active_kind(cx);
        let row_els = osk.rows().iter().enumerate().map(|(ri, row)| {
            h_flex()
                .w_full()
                .gap(rems(0.42))
                .children(row.iter().enumerate().map(|(ci, &key)| {
                    let focused = ri == osk.row && ci == osk.col;
                    let is_char = matches!(key, OskKey::Char(_));
                    let shift_on = key == OskKey::Shift && osk.layer == OskLayer::Upper;
                    let (label, icon, shortcut, fixed_w) =
                        osk_key_spec(key, osk.layer, matches, kind, m.compact);
                    let aria = if label.is_empty() {
                        t("bigpicture.osk.backspace")
                    } else {
                        label.clone()
                    };
                    let (bg, border, fg, hover_bg) = osk_key_colors(key, focused, shift_on, c);
                    let (badge_bg, badge_fg) = if focused {
                        (
                            c.primary_foreground.opacity(0.18),
                            c.primary_foreground.opacity(0.92),
                        )
                    } else {
                        (c.foreground.opacity(0.10), c.muted_foreground.opacity(0.92))
                    };
                    bp_h_box(0.55, bg, border)
                        .id(SharedString::from(format!("bp-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .aria_label(aria)
                        .aria_selected(focused)
                        .when(focused, |d| d.aria_active_descendant().shadow_md())
                        .map(|d| match fixed_w {
                            Some(w) => d.flex_shrink_0().w(rems(w)),
                            None => d.flex_1().min_w_0(),
                        })
                        .h(rems(key_h))
                        .px_2()
                        .gap_1p5()
                        .justify_center()
                        .border_b_2()
                        .cursor_pointer()
                        .font_semibold()
                        .map(|d| if is_char { d.text_lg() } else { d.text_sm() })
                        .text_color(fg)
                        .when_some(hover_bg, |d, hbg| d.hover(move |s| s.bg(hbg)))
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .when_some(shortcut, |d, glyph| {
                            d.child(
                                bp_tag(SharedString::new_static(glyph), badge_bg, badge_fg)
                                    .px_1p5()
                                    .rounded(rems(0.3))
                                    .font_bold(),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let ran = this.run_osk_action(
                                |osk, q| {
                                    osk.row = ri;
                                    osk.col = ci;
                                    osk.activate_key(key, q)
                                },
                                window,
                                cx,
                            );
                            if ran {
                                this.focus.focus(window, cx);
                            }
                        }))
                }))
        });

        let layer_tag = match osk.layer {
            OskLayer::Alpha => "abc",
            OskLayer::Upper => "ABC",
            OskLayer::Symbols => "123",
            OskLayer::Accents => "áéç",
        };
        let empty = query.is_empty();
        let (box_bd, icon_fg) = if empty {
            (c.border.opacity(0.8), c.muted_foreground)
        } else {
            (c.primary.opacity(0.65), c.primary)
        };
        let is_filename = target == OskTarget::FilePickerSaveName;
        let header_icon = if is_filename {
            IconName::Pencil
        } else {
            IconName::Search
        };
        let deck_aria = if is_filename {
            t("bigpicture.picker.filename_placeholder")
        } else {
            t("bigpicture.chip.search")
        };
        let header = h_flex()
            .w_full()
            .gap_2p5()
            .items_center()
            .child(
                bp_h_box(0.65, c.background.opacity(0.72), box_bd)
                    .flex_1()
                    .min_w_0()
                    .h(rems(2.9))
                    .px_3p5()
                    .gap_2p5()
                    .child(Icon::new(header_icon).small().text_color(icon_fg))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_0p5()
                            .text_lg()
                            .map(|d| {
                                if empty {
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
                        bp_tag(
                            SharedString::new_static(layer_tag),
                            c.foreground.opacity(0.08),
                            c.muted_foreground,
                        )
                        .rounded(rems(0.35))
                        .font_bold(),
                    ),
            )
            .when_some(matches.map(format_match_count), |d, label| {
                d.child(
                    bp_h_box(0.65, c.foreground.opacity(0.08), c.border.opacity(0.5))
                        .w_auto()
                        .flex_shrink_0()
                        .h(rems(2.9))
                        .px_3p5()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground.opacity(0.88))
                        .child(label),
                )
            });

        let deck = bp_v_box(1.05, c.popover.opacity(0.92), c.foreground.opacity(0.14))
            .id("bp-osk")
            .role(Role::Dialog)
            .aria_label(deck_aria)
            .max_w(rems(if m.compact { 46.0 } else { 54.0 }))
            .px(rems(if m.compact { 1.0 } else { 1.4 }))
            .py(rems(if m.compact { 0.85 } else { 1.05 }))
            .gap(rems(0.75))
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
                bp_h_box(0.0, c.foreground.opacity(0.08), c.border)
                    .flex_1()
                    .min_w_0()
                    .max_w(rems(36.))
                    .h(rems(2.6))
                    .px_3p5()
                    .rounded_full()
                    .child(
                        Input::new(&self.home_search.input)
                            .appearance(false)
                            .large()
                            .cleanable(true),
                    ),
            )
            .child(
                bp_chip(
                    format_match_count(self.home_search.games.len()),
                    c.foreground.opacity(0.08),
                    c.foreground.opacity(0.8),
                )
                .px_3()
                .py_1()
                .text_sm(),
            )
            .into_any_element()
    }
}
