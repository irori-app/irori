//! Bottom controller/keyboard hint bar for every Big Picture screen.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::super::media_activity::MediaActivityTab;
use super::super::mod_store::{ModSourceTab, ModStoreFocus};
use super::super::perf_studio::steam_sync::SteamSyncStatus;
use super::super::picker::PickerKind;
use super::super::welcome::WelcomeStep;
use super::super::{
    BigPictureView, Colors, HomeFocus, LibraryFocus, Overlay, PageView, Tab, uses_shelf_rail,
};
use super::{Hint, active_kind, glyph};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{Chip, GameAction, main_action};
use crate::osk::OskLayer;

impl BigPictureView {
    /// The hints for what is focused now.
    pub(crate) fn hints(&self, cx: &App) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let pair = |a: GamepadInput, b: GamepadInput, key: &str| (vec![a, b], t(key));
        let select = || one(Confirm, "bigpicture.hint.select");
        let back = || one(Back, "bigpicture.hint.back");
        let close = || one(Back, "bigpicture.hint.close");
        let cancel = || one(Back, "bigpicture.hint.cancel");
        let switch_tab = || pair(PrevPage, NextPage, "bigpicture.hint.switch_tab");
        let choose = || pair(Up, Down, "bigpicture.hint.choose");
        let main_hint = |out: &mut Vec<Hint>, game: Option<&irori_core::GameInfo>| {
            if let Some(game) = game {
                let state = Self::game_state(game, cx);
                if state.playing {
                    out.push(one(Alt, "bigpicture.action.back_to_game"));
                } else {
                    match main_action(state) {
                        GameAction::Play => out.push(one(Alt, "bigpicture.hint.play")),
                        GameAction::Install if state.installable => {
                            out.push(one(Alt, "bigpicture.hint.install"))
                        }
                        _ => {}
                    }
                }
            }
        };

        if let Some(welcome) = self.welcome {
            let mut out = vec![choose()];
            if welcome.step == WelcomeStep::Intro && welcome.ix == 0 {
                out.push(pair(Left, Right, "bigpicture.hint.change"));
            }
            let back_h = if welcome.step == WelcomeStep::Intro {
                one(Back, "bigpicture.hint.skip")
            } else {
                back()
            };
            out.extend([select(), back_h]);
            return out;
        }
        if let Some((_, osk)) = self.active_osk() {
            let layer_key = match osk.layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            };
            return vec![
                one(Confirm, "bigpicture.osk.type"),
                one(Alt, "bigpicture.osk.backspace"),
                one(Search, "bigpicture.osk.space"),
                pair(PrevPage, NextPage, layer_key),
                one(Back, "bigpicture.hint.done"),
            ];
        }
        if self.library.searching || self.home_search.searching || self.log_filter.editing {
            return vec![one(Confirm, "bigpicture.hint.done")];
        }
        if let Some(overlay) = &self.overlay {
            return match overlay {
                Overlay::Uninstall { .. }
                | Overlay::DeleteTheme { .. }
                | Overlay::Power { .. }
                | Overlay::PowerMenu { .. } => vec![select(), cancel()],
                Overlay::ChooseExecutable { .. } => vec![choose(), select(), cancel()],
                Overlay::InstallSheet { .. }
                | Overlay::ManageGame { .. }
                | Overlay::TransferSheet => vec![select(), close()],
                Overlay::FilePicker => self.file_picker_hints(),
                Overlay::Music(_) => self.music_dialog_hints(),
                Overlay::ModStore => match self.mod_store.as_ref() {
                    None => vec![close()],
                    Some(ms) if ms.detail.is_some() || ms.confirm_remove.is_some() => {
                        vec![select(), back()]
                    }
                    Some(ms) if ms.focus == ModStoreFocus::Games => vec![
                        one(Confirm, "bigpicture.mods.browse_mods"),
                        one(Search, "bigpicture.mods.filter_games"),
                        switch_tab(),
                        close(),
                    ],
                    Some(ms) => {
                        let (confirm_key, alt_key) = if ms.tab == ModSourceTab::Installed {
                            ("bigpicture.mods.toggle_hint", "bigpicture.mods.remove")
                        } else {
                            ("bigpicture.hint.details", "bigpicture.action.install")
                        };
                        let back_hint = if ms.opened_from_menu {
                            one(Back, "bigpicture.mods.change_game")
                        } else {
                            close()
                        };
                        vec![
                            one(Confirm, confirm_key),
                            one(Alt, alt_key),
                            one(Search, "bigpicture.hint.search"),
                            switch_tab(),
                            back_hint,
                        ]
                    }
                },
                Overlay::MediaActivity => match self.media_activity.as_ref() {
                    None => vec![close()],
                    Some(st) if st.lightbox.is_some() => vec![
                        pair(Left, Right, "bigpicture.activity.hint.step"),
                        one(Alt, "bigpicture.activity.open_game"),
                        back(),
                    ],
                    Some(st) if st.note_reader.is_some() => {
                        vec![one(Confirm, "bigpicture.activity.open_game"), back()]
                    }
                    Some(st) => {
                        let mut out = match st.tab {
                            MediaActivityTab::Activity => vec![
                                one(Confirm, "bigpicture.activity.open_game"),
                                one(Alt, "bigpicture.activity.hint.period"),
                                one(Search, "bigpicture.activity.hint.filter"),
                            ],
                            MediaActivityTab::Media => vec![
                                one(Confirm, "bigpicture.activity.hint.view"),
                                one(Alt, "bigpicture.activity.hint.filter"),
                                one(Search, "bigpicture.mods.filter_games"),
                            ],
                            MediaActivityTab::Achievements => {
                                vec![one(Confirm, "bigpicture.activity.open_game")]
                            }
                            MediaActivityTab::JournalBacklog => {
                                vec![select(), one(Alt, "bigpicture.activity.hint.filter")]
                            }
                        };
                        out.extend([switch_tab(), close()]);
                        out
                    }
                },
                Overlay::PerfStudio => {
                    let mut out = vec![select()];
                    if self
                        .perf_studio
                        .as_ref()
                        .is_some_and(|s| s.candidate_game.is_some())
                    {
                        out.push(one(Search, "bigpicture.perf.scope"));
                    }
                    out.extend([switch_tab(), close()]);
                    out
                }
                Overlay::HudCustomizer => vec![
                    select(),
                    pair(PrevPage, NextPage, "bigpicture.perf.preset"),
                    one(Alt, "bigpicture.perf.reset"),
                    one(Back, "bigpicture.hint.done"),
                ],
                Overlay::Picker => match self.picker.as_ref().map(|p| &p.kind) {
                    Some(PickerKind::Slider { .. }) => {
                        vec![
                            pair(Left, Right, "bigpicture.hint.change"),
                            select(),
                            cancel(),
                        ]
                    }
                    Some(PickerKind::RestoreConfirm { .. }) => vec![select(), cancel()],
                    _ => vec![choose(), select(), cancel()],
                },
                Overlay::Menu { .. } => vec![select(), switch_tab(), close()],
            };
        }
        if let Some(editor) = &self.look.editor {
            let mut out = vec![choose(), select()];
            if !editor.history.is_empty() {
                out.push(one(PrevPage, "bigpicture.hint.undo"));
            }
            if !editor.undone.is_empty() {
                out.push(one(NextPage, "bigpicture.hint.redo"));
            }
            out.push(one(Back, "bigpicture.hint.done"));
            return out;
        }
        if models(cx).library.read(cx).snapshot.games.is_empty() {
            return vec![
                choose(),
                select(),
                one(Menu, "bigpicture.hint.menu"),
                one(Back, "bigpicture.hint.exit"),
            ];
        }
        let mut out = Vec::new();
        if let Some(page) = &self.page {
            if page.screenshot_lightbox.is_some() {
                return vec![
                    pair(Left, Right, "bigpicture.activity.hint.step"),
                    pair(PrevPage, NextPage, "bigpicture.activity.hint.step"),
                    close(),
                ];
            }
            return match page.view {
                PageView::Hero => {
                    let mut out = vec![select()];
                    if let Some(game) = self.page_game(cx) {
                        main_hint(&mut out, Some(&game));
                        if main_action(Self::game_state(&game, cx)) == GameAction::Play {
                            out.push(one(Search, "bigpicture.action.play_with_log"));
                        }
                    }
                    if self.log.is_some() {
                        out.push(pair(PrevPage, NextPage, "bigpicture.hint.scroll_log"));
                    }
                    out.extend([back(), one(Menu, "bigpicture.hint.menu")]);
                    out
                }
                PageView::Options => {
                    let mut out = vec![select()];
                    if page.opt_tab.is_perf() {
                        out.push(one(Alt, "bigpicture.perf.reset"));
                    }
                    let needs_restart = self.enhancer_restart_needed
                        && self
                            .page_game(cx)
                            .is_some_and(|g| Self::game_state(&g, cx).playing);
                    if needs_restart {
                        out.push(one(Search, "bigpicture.quick.save_and_restart"));
                    } else if let Some(SteamSyncStatus::OutOfSync {
                        can_close_steam, ..
                    }) = self.perf_studio.as_ref().map(|s| &s.steam_sync)
                    {
                        out.push(one(
                            Search,
                            if !can_close_steam {
                                "bigpicture.perf.steam_copy_btn"
                            } else {
                                "bigpicture.perf.steam_apply_btn"
                            },
                        ));
                    }
                    out.extend([switch_tab(), back()]);
                    out
                }
                PageView::Achievements => vec![
                    select(),
                    pair(PrevPage, NextPage, "bigpicture.activity.hint.filter"),
                    back(),
                ],
                PageView::News => vec![
                    pair(Left, Right, "bigpicture.news.hint_switch"),
                    pair(PrevPage, NextPage, "bigpicture.activity.hint.filter"),
                    back(),
                ],
            };
        }
        let on_shelf_rail = self.tab == Tab::Home
            && uses_shelf_rail(self.look.layout())
            && self.home_focus == HomeFocus::ShelfBar;
        match (self.tab, self.library.focus) {
            (Tab::Home, _) if on_shelf_rail => out.push(select()),
            (Tab::Library, LibraryFocus::Chips(ix)) => {
                out.push(one(
                    Confirm,
                    if Chip::ALL.get(ix) == Some(&Chip::Search) {
                        "bigpicture.hint.search"
                    } else {
                        "bigpicture.hint.change"
                    },
                ));
            }
            _ => {
                out.push(one(Confirm, "bigpicture.hint.details"));
                main_hint(&mut out, self.tab_game().map(|g| &**g));
            }
        }
        out.extend([
            one(Search, "bigpicture.hint.search"),
            match self.tab {
                Tab::Home if on_shelf_rail => back(),
                Tab::Home if !self.home_search.query.is_empty() => {
                    one(Back, "bigpicture.osk.clear")
                }
                Tab::Home => one(Back, "bigpicture.hint.exit"),
                Tab::Library => back(),
            },
            one(Menu, "bigpicture.hint.menu"),
        ]);
        out
    }

    pub(crate) fn render_hints(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind = active_kind(cx);
        let hints = self.hints(cx);
        let mut left = Vec::with_capacity(hints.len());
        let mut right = Vec::new();
        for (i, (inputs, label)) in hints.into_iter().enumerate() {
            let is_menu = inputs.len() == 1 && inputs[0] == GamepadInput::Menu;
            let first = inputs[0];
            let el = h_flex()
                .id(("bp-hint", i))
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_shrink_0()
                .gap_2()
                .items_center()
                .cursor_pointer()
                .children(inputs.into_iter().map(|input| glyph(input, kind, c, cx)))
                .child(div().text_color(c.foreground.opacity(0.85)).child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.library.searching {
                        this.close_search(window, cx);
                    } else if this.home_search.searching {
                        this.close_home_search_input(window, cx);
                    } else if this.log_filter.editing {
                        this.close_log_filter(window, cx);
                    } else {
                        this.on_input(first, window, cx);
                    }
                }))
                .into_any_element();
            if is_menu {
                right.push(el);
            } else {
                left.push(el);
            }
        }
        h_flex()
            .id("bp-hints")
            .w_full()
            .flex_shrink_0()
            .h(rems(metrics.hints))
            .px(rems(metrics.gutter))
            .gap_6()
            .items_center()
            .overflow_hidden()
            .text_base()
            .child(h_flex().gap_6().items_center().children(left))
            .when(!right.is_empty(), |d| {
                d.child(div().flex_1()).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_6()
                        .items_center()
                        .children(right),
                )
            })
    }

    fn file_picker_hints(&self) -> Vec<Hint> {
        use crate::view::file_picker::{FilePickerMode, FilePickerTarget};
        use GamepadInput::*;
        let one = |k, key| (vec![k], t(key));
        let select = one(Confirm, "bigpicture.hint.select");
        let back = one(Back, "bigpicture.hint.back");
        match self.file_picker.as_ref().map(|fp| (&fp.mode, &fp.target)) {
            Some((FilePickerMode::OpenFile { .. }, FilePickerTarget::AddMusic(_)))
                if self
                    .file_picker
                    .as_ref()
                    .is_some_and(|fp| !fp.files.is_empty()) =>
            {
                vec![select, one(Search, "bigpicture.music.add_all"), back]
            }
            Some((FilePickerMode::OpenFile { .. }, _)) => vec![select, back],
            Some((FilePickerMode::SaveFile { .. }, _)) => {
                vec![select, one(Alt, "bigpicture.picker.save_here"), back]
            }
            _ => vec![select, one(Alt, "bigpicture.picker.select_folder"), back],
        }
    }
}
