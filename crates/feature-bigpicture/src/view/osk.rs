//! Controller on-screen virtual keyboard (OSK) docked at the bottom of the
//! Home and Library tabs, plus the Home tab's inline keyboard search bar.
//! Every key press updates the search query immediately so the games above
//! filter live as the user types.

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::{t, t_args};
pub(super) use irori_ui_bigpicture::osk_deck::dock_height;
use irori_ui_bigpicture::osk_deck::{OskDeckProps, format_match_count, render_osk_deck};

use super::row_helpers::{bp_chip, bp_h_box};
use super::{BigPictureView, Colors, LibraryFocus, Tab};
use crate::layout::{CHIPS, Metrics};
use crate::model::Chip;
use crate::nav_sound::Cue;
use crate::osk::{OskOutcome, OskState};

/// Which input owns the currently open virtual keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OskTarget {
    Home,
    Library,
    LogFilter,
    FilePickerSaveName,
    ScreenScraper,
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
            OskTarget::ScreenScraper => Some(&mut self.media_panel.osk),
            OskTarget::FilePickerSaveName => self.file_picker.as_mut().map(|fp| &mut fp.osk),
        }
    }

    /// Currently active OSK (if any) for the visible screen.
    pub(super) fn active_osk(&self) -> Option<(OskTarget, OskState)> {
        if let Some(osk) = self.media_panel.osk {
            return Some((OskTarget::ScreenScraper, osk));
        }
        if self.overlay == Some(super::Overlay::FilePicker)
            && let Some(osk) = self.file_picker.as_ref().and_then(|fp| fp.osk)
        {
            return Some((OskTarget::FilePickerSaveName, osk));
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
        self.library.osk = Some(OskState::for_locale());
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
            OskTarget::Home => {
                let q = self.home_search.query.clone();
                if q.is_empty() {
                    self.home_search.row_id = None;
                    self.home_search.games.clear();
                } else {
                    self.record_recent_search(&q, cx);
                }
            }
            OskTarget::Library => {
                let q = self.library.filter.query.clone();
                if !q.is_empty() {
                    self.record_recent_search(&q, cx);
                }
                self.library.focus = if self.library.games.is_empty() {
                    LibraryFocus::Chips(Chip::ALL.len().saturating_sub(1))
                } else {
                    LibraryFocus::Grid
                };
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
        if self.handle_osk_recent_input(input, window, cx) {
            return;
        }
        self.run_osk_action(|osk, q| osk.handle_input(input, q), window, cx);
    }

    fn handle_osk_recent_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((target, mut osk)) = self.active_osk() else {
            return false;
        };
        if !matches!(target, OskTarget::Home | OskTarget::Library) {
            return false;
        }
        let empty = self.osk_query(target, cx).is_empty();
        let recents = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .recent_searches
            .clone();
        if !empty || recents.is_empty() {
            if osk.recent_ix.is_some() {
                osk.recent_ix = None;
                if let Some(slot) = self.osk_slot_mut(target) {
                    *slot = Some(osk);
                }
            }
            return false;
        }
        let total = recents.len() + 1;
        if let Some(rix) = osk.recent_ix {
            let rix = rix.min(total - 1);
            match input {
                GamepadInput::Left => {
                    osk.recent_ix = Some(rix.saturating_sub(1));
                    self.emit_cue(Cue::Move, cx);
                }
                GamepadInput::Right => {
                    osk.recent_ix = Some((rix + 1).min(total - 1));
                    self.emit_cue(Cue::Move, cx);
                }
                GamepadInput::Down => {
                    osk.recent_ix = None;
                    self.emit_cue(Cue::Move, cx);
                }
                GamepadInput::Up | GamepadInput::Back => {
                    self.emit_cue(Cue::MenuClose, cx);
                    self.close_osk(cx);
                    return true;
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if let Some(term) = recents.get(rix).cloned() {
                        self.apply_recent_search_term(target == OskTarget::Home, term, window, cx);
                        self.emit_cue(Cue::Confirm, cx);
                        self.close_osk(cx);
                    } else {
                        self.clear_recent_searches(cx);
                        osk.recent_ix = None;
                        self.emit_cue(Cue::Toggle, cx);
                        if let Some(slot) = self.osk_slot_mut(target) {
                            *slot = Some(osk);
                        }
                        cx.notify();
                    }
                    return true;
                }
                _ => return true,
            }
            if let Some(slot) = self.osk_slot_mut(target) {
                *slot = Some(osk);
            }
            cx.notify();
            return true;
        }
        if input == GamepadInput::Up && osk.row == 0 {
            osk.recent_ix = Some(0);
            if let Some(slot) = self.osk_slot_mut(target) {
                *slot = Some(osk);
            }
            self.emit_cue(Cue::Move, cx);
            cx.notify();
            return true;
        }
        false
    }

    fn osk_query(&self, target: OskTarget, cx: &Context<Self>) -> String {
        if let Some(input) = self.osk_input_entity(target) {
            return input.read(cx).value().to_string();
        }
        match target {
            OskTarget::ScreenScraper => self.media_panel.values[self.media_panel.field].clone(),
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
                } else if target == OskTarget::FilePickerSaveName
                    && let Some(fp) = &mut self.file_picker
                    && let super::file_picker::FilePickerMode::SaveFile { filename, .. } =
                        &mut fp.mode
                {
                    *filename = query;
                } else if target == OskTarget::ScreenScraper {
                    self.media_panel.values[self.media_panel.field] = query;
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

    fn osk_matches_and_placeholder(&self, target: OskTarget) -> (Option<usize>, SharedString) {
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
            OskTarget::ScreenScraper => (None, self.media_panel.label()),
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
        let query = if target == OskTarget::ScreenScraper && self.media_panel.field == 1 {
            "•".repeat(self.media_panel.values[1].chars().count())
        } else {
            self.osk_query(target, cx)
        };
        let empty = query.is_empty();
        let (matches, placeholder) = self.osk_matches_and_placeholder(target);
        let recent_strip = if empty && matches!(target, OskTarget::Home | OskTarget::Library) {
            self.render_recent_search_chips(target == OskTarget::Home, osk.recent_ix, c, cx)
        } else {
            None
        };
        let weak = cx.weak_entity();
        let on_key = Rc::new(
            move |ri, ci, key, window: &mut Window, cx: &mut gpui_kit::App| {
                if let Err(err) = weak.update(cx, |this, cx| {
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
                }) {
                    tracing::debug!(?err, "bp osk key click after view drop");
                }
            },
        );
        Some(render_osk_deck(
            OskDeckProps {
                osk,
                query,
                placeholder,
                matches,
                is_filename: target == OskTarget::FilePickerSaveName,
                recent_strip,
                on_key,
            },
            c,
            m,
            cx,
        ))
    }

    /// Physical-keyboard inline search bar for the active Home collection.
    pub(super) fn render_home_search(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let recents = self
            .home_search
            .query
            .is_empty()
            .then(|| self.render_recent_search_chips(true, None, c, cx))
            .flatten();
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
            .when_some(recents, |d, chips| {
                d.child(div().flex_1().min_w_0().overflow_hidden().child(chips))
            })
            .into_any_element()
    }
}
