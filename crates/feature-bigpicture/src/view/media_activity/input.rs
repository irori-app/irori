//! 100% controller and keyboard navigation for Big Picture's Media & Activity hub.

use chrono::Local;
use gpui_kit::{Context, Window};
use irori_ui::models;

use super::data::{
    self, JournalBacklogFilter, MediaActivityTab, compute_activity_summary, filter_captures,
    summarize_achievements,
};
use crate::gamepad::GamepadInput;
use crate::nav_sound::Cue;
use crate::osk::OskState;
use crate::view::BigPictureView;

impl BigPictureView {
    pub(crate) fn media_activity_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .media_activity
            .as_ref()
            .is_some_and(|st| st.osk.is_some())
        {
            self.osk_input(input, window, cx);
            return;
        }
        if self.media_activity_lightbox_input(input, cx) {
            return;
        }
        if self.media_activity_note_input(input, cx) {
            return;
        }

        let compact = self.metrics(window).compact;
        let Some(tab) = self.media_activity.as_ref().map(|st| st.tab) else {
            self.overlay = None;
            return;
        };
        let cols = if tab == MediaActivityTab::Media && !compact {
            3
        } else {
            1
        };
        let total = self.media_activity_item_count(cx);

        match input {
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let delta = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                if let Some(st) = &mut self.media_activity {
                    st.tab = st.tab.step(delta);
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                }
                self.emit_cue(Cue::Tab, cx);
            }
            GamepadInput::Up => {
                if total == 0 {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(st) = &mut self.media_activity {
                    if st.ix < cols {
                        self.emit_cue(Cue::Bump, cx);
                    } else {
                        st.ix = st.ix.saturating_sub(cols);
                        st.scroll.scroll_to_item(st.ix / cols);
                        self.emit_cue(Cue::Move, cx);
                    }
                }
            }
            GamepadInput::Down => {
                if total == 0 {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(st) = &mut self.media_activity {
                    let next = (st.ix + cols).min(total.saturating_sub(1));
                    if next == st.ix {
                        self.emit_cue(Cue::Bump, cx);
                    } else {
                        st.ix = next;
                        st.scroll.scroll_to_item(next / cols);
                        self.emit_cue(Cue::Move, cx);
                    }
                }
            }
            GamepadInput::Left => {
                if total == 0 || cols == 1 {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(st) = &mut self.media_activity {
                    if st.ix % cols == 0 {
                        self.emit_cue(Cue::Bump, cx);
                    } else {
                        st.ix -= 1;
                        st.scroll.scroll_to_item(st.ix / cols);
                        self.emit_cue(Cue::Move, cx);
                    }
                }
            }
            GamepadInput::Right => {
                if total == 0 || cols == 1 {
                    self.emit_cue(Cue::Bump, cx);
                } else if let Some(st) = &mut self.media_activity {
                    if st.ix % cols == cols - 1 || st.ix + 1 >= total {
                        self.emit_cue(Cue::Bump, cx);
                    } else {
                        st.ix += 1;
                        st.scroll.scroll_to_item(st.ix / cols);
                        self.emit_cue(Cue::Move, cx);
                    }
                }
            }
            GamepadInput::Alt => {
                self.media_activity_cycle_filter(cx);
            }
            GamepadInput::Search if tab == MediaActivityTab::Activity => {
                self.media_activity_cycle_scope(cx);
            }
            GamepadInput::Search if tab == MediaActivityTab::Media => {
                if let Some(st) = &mut self.media_activity {
                    st.osk = Some(OskState::default());
                }
                self.emit_cue(Cue::KeyboardOpen, cx);
            }
            GamepadInput::Confirm => {
                self.media_activity_activate_selected(cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.close_media_activity(cx);
                return;
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn media_activity_cycle_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = &mut self.media_activity {
            match st.tab {
                MediaActivityTab::Activity => st.period = st.period.next(),
                MediaActivityTab::Media => st.media_filter = st.media_filter.next(),
                MediaActivityTab::JournalBacklog => {
                    st.journal_filter = st.journal_filter.next();
                }
                MediaActivityTab::Achievements => return,
            }
            st.ix = 0;
            st.scroll.scroll_to_item(0);
            self.emit_cue(Cue::Toggle, cx);
            cx.notify();
        }
    }

    pub(super) fn media_activity_cycle_scope(&mut self, cx: &mut Context<Self>) {
        let scopes = {
            let lib = models(cx).library.read(cx);
            data::activity_scopes(&lib.snapshot, &lib.user, &lib.categories)
        };
        if let Some(st) = &mut self.media_activity {
            st.activity_scope = data::next_activity_scope(&st.activity_scope, &scopes);
            st.ix = 0;
            st.scroll.scroll_to_item(0);
            self.emit_cue(Cue::Toggle, cx);
            cx.notify();
        }
    }

    fn media_activity_lightbox_input(
        &mut self,
        input: GamepadInput,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(cur) = self.media_activity.as_ref().and_then(|st| st.lightbox) else {
            return false;
        };
        let captures = self.media_activity_captures(cx);
        let len = captures.len();
        match input {
            GamepadInput::Left | GamepadInput::PrevPage => {
                if cur > 0 {
                    if let Some(st) = &mut self.media_activity {
                        st.lightbox = Some(cur - 1);
                        st.ix = cur - 1;
                    }
                    self.emit_cue(Cue::Move, cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Right | GamepadInput::NextPage => {
                if cur + 1 < len {
                    if let Some(st) = &mut self.media_activity {
                        st.lightbox = Some(cur + 1);
                        st.ix = cur + 1;
                    }
                    self.emit_cue(Cue::Move, cx);
                } else {
                    self.emit_cue(Cue::Bump, cx);
                }
            }
            GamepadInput::Confirm => {
                if let Some(cap) = captures.get(cur)
                    && cap.shot.video
                {
                    let url = format!("file://{}", cap.shot.path.display());
                    cx.open_url(&url);
                    self.emit_cue(Cue::Confirm, cx);
                }
            }
            GamepadInput::Alt => {
                if let Some(id) = captures.get(cur).and_then(|c| c.game_id.clone()) {
                    self.jump_from_media_activity_to_game(id, cx);
                    return true;
                }
            }
            GamepadInput::Back | GamepadInput::Menu => {
                if let Some(st) = &mut self.media_activity {
                    st.lightbox = None;
                }
                self.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn media_activity_note_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) -> bool {
        let Some(note) = self
            .media_activity
            .as_ref()
            .and_then(|st| st.note_reader.clone())
        else {
            return false;
        };
        match input {
            GamepadInput::Alt | GamepadInput::Confirm => {
                if let Some(id) = note.game_id {
                    self.jump_from_media_activity_to_game(id, cx);
                    return true;
                }
            }
            GamepadInput::Back | GamepadInput::Menu => {
                if let Some(st) = &mut self.media_activity {
                    st.note_reader = None;
                }
                self.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn media_activity_captures(&self, cx: &gpui_kit::App) -> Vec<data::CaptureRow> {
        let Some(st) = self.media_activity.as_ref() else {
            return Vec::new();
        };
        let games = &models(cx).library.read(cx).snapshot.games;
        filter_captures(&st.screenshots, games, st.media_filter, &st.media_query)
    }

    fn media_activity_activate_selected(&mut self, cx: &mut Context<Self>) {
        let Some((tab, ix, period, jfilter)) = self
            .media_activity
            .as_ref()
            .map(|st| (st.tab, st.ix, st.period, st.journal_filter))
        else {
            return;
        };
        match tab {
            MediaActivityTab::Activity => {
                let target_id = {
                    let lib = models(cx).library.read(cx);
                    self.media_activity.as_ref().and_then(|st| {
                        let scoped = data::games_for_activity_scope(
                            &st.activity_scope,
                            &lib.snapshot,
                            &lib.user,
                            &lib.categories,
                        );
                        compute_activity_summary(
                            &st.sessions,
                            &scoped,
                            &lib.user,
                            period,
                            Local::now().date_naive(),
                        )
                        .top_games
                        .get(ix)
                        .map(|r| r.game.id())
                    })
                };
                if let Some(id) = target_id {
                    self.jump_from_media_activity_to_game(id, cx);
                }
            }
            MediaActivityTab::Media => {
                let captures = self.media_activity_captures(cx);
                if let Some(cap) = captures.get(ix) {
                    if cap.shot.video {
                        let url = format!("file://{}", cap.shot.path.display());
                        cx.open_url(&url);
                        self.emit_cue(Cue::Confirm, cx);
                    } else if let Some(st) = &mut self.media_activity {
                        st.lightbox = Some(ix);
                        self.emit_cue(Cue::Confirm, cx);
                    }
                }
            }
            MediaActivityTab::Achievements => {
                let target_id = {
                    let lib = models(cx).library.read(cx);
                    self.media_activity.as_ref().and_then(|st| {
                        summarize_achievements(&st.achievements, &lib.snapshot.games)
                            .1
                            .get(ix)
                            .and_then(|u| u.game_id.clone())
                    })
                };
                if let Some(id) = target_id {
                    self.jump_from_media_activity_to_game(id, cx);
                }
            }
            MediaActivityTab::JournalBacklog => match jfilter {
                JournalBacklogFilter::Notes => {
                    let note = {
                        let lib = models(cx).library.read(cx);
                        data::collect_journal_notes(&lib.user, &lib.snapshot.games)
                            .get(ix)
                            .cloned()
                    };
                    if let Some(note) = note {
                        if let Some(st) = &mut self.media_activity {
                            st.note_reader = Some(note);
                        }
                        self.emit_cue(Cue::Confirm, cx);
                    }
                }
                other => {
                    let target_id = {
                        let lib = models(cx).library.read(cx);
                        data::collect_backlog_games(&lib.user, &lib.snapshot.games, other)
                            .get(ix)
                            .map(|r| r.game.id())
                    };
                    if let Some(id) = target_id {
                        self.jump_from_media_activity_to_game(id, cx);
                    }
                }
            },
        }
    }
}
