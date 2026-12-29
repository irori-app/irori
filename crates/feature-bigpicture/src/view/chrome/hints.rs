//! Bottom controller/keyboard hint bar for every Big Picture screen.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui_bigpicture::types::{FilePickerMode, SteamSyncStatus};

use super::super::welcome::WelcomeStep;
use super::super::{
    BigPictureView, Colors, HomeFocus, LibraryFocus, Overlay, PageView, Tab, uses_shelf_rail,
};
use super::{Hint, active_kind, glyph};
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
            return self.overlay_hints(overlay, cx);
        }
        if let Some(editor) = &self.look.editor {
            let mut out = vec![choose()];
            let community = self.community_available(cx);
            if community && editor.pane == crate::view::editor::EditorPane::Packs {
                out.push(pair(Left, Right, "bigpicture.hint.change"));
                out.push(select());
                out.push(pair(PrevTrigger, NextTrigger, "bigpicture.hint.switch_tab"));
                out.push(one(Back, "bigpicture.hint.done"));
                return out;
            }
            out.push(select());
            let rows = editor.rows();
            if rows.get(editor.ix) == Some(&crate::view::editor::EditorRow::SoundPack)
                && editor.sound_pack.is_some()
            {
                out.push(one(Alt, "bigpicture.osk.clear"));
            }
            if community {
                out.push(pair(PrevTrigger, NextTrigger, "bigpicture.hint.switch_tab"));
            }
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
            let mut out = vec![choose(), select(), one(Menu, "bigpicture.hint.menu")];
            if !irori_core::platform::in_standalone_session() {
                out.push(one(Back, "bigpicture.hint.exit"));
            }
            return out;
        }
        if let Some(page) = &self.page {
            return self.page_hints(page, &main_hint, cx);
        }
        let mut out = Vec::new();
        if self.tab == Tab::Home && self.no_home_matches() {
            return vec![
                one(Confirm, "bigpicture.osk.clear"),
                one(Search, "bigpicture.hint.search"),
                back(),
                one(Menu, "bigpicture.hint.menu"),
            ];
        }
        if self.tab == Tab::Home && self.hearth_index_enabled() {
            if let Some(index) = &self.hearth_index {
                out.push(pair(Left, Right, "bigpicture.sort.title"));
                if index.item.is_some() {
                    out.push(one(Confirm, "bigpicture.hint.details"));
                    main_hint(&mut out, self.tab_game().map(|g| &**g));
                    out.push(choose());
                } else {
                    out.push(select());
                }
                out.push(back());
                return out;
            }
            if self.home_focus == HomeFocus::Games && self.tab_game().is_some() {
                out.push(one(Down, "bigpicture.sort.title"));
            }
        }
        if self.tab == Tab::Home
            && let HomeFocus::DockBar(ix) = self.home_focus
            && let Some(action) = super::super::dock::DockAction::ALL.get(ix)
        {
            let label = self.frame_dock_label.clone().unwrap_or_else(|| {
                let label = action.presentation(self.tab_game().map(AsRef::as_ref)).1;
                if *action == super::super::dock::DockAction::Achievements {
                    self.trophy_status(label, cx).1
                } else {
                    label
                }
            });
            let mut hints = vec![(vec![Confirm], label), back()];
            if *action != super::super::dock::DockAction::QuickAccess {
                hints.push(one(Menu, "bigpicture.hint.menu"));
            }
            return hints;
        }
        let on_shelf_rail = self.tab == Tab::Home
            && (uses_shelf_rail(self.look.layout()) || self.hearth_shelves())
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
        out.push(one(Search, "bigpicture.hint.search"));
        match self.tab {
            Tab::Home if on_shelf_rail => out.push(back()),
            Tab::Home if !self.home_search.query.is_empty() => {
                out.push(one(Back, "bigpicture.osk.clear"));
            }
            Tab::Home => {}
            Tab::Library => out.push(back()),
        }
        out.push(one(Menu, "bigpicture.hint.menu"));
        out
    }

    fn overlay_hints(&self, overlay: &Overlay, cx: &App) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let pair = |a: GamepadInput, b: GamepadInput, key: &str| (vec![a, b], t(key));
        let select = || one(Confirm, "bigpicture.hint.select");
        let close = || one(Back, "bigpicture.hint.close");
        let cancel = || one(Back, "bigpicture.hint.cancel");
        let choose = || pair(Up, Down, "bigpicture.hint.choose");
        match overlay {
            Overlay::Uninstall { .. }
            | Overlay::DeleteTheme { .. }
            | Overlay::Power { .. }
            | Overlay::PowerMenu { .. } => vec![select(), cancel()],
            Overlay::ChooseExecutable { .. } => vec![choose(), select(), cancel()],
            Overlay::InstallSheet { .. } | Overlay::ManageGame { .. } => vec![select(), close()],
            Overlay::FilePicker => self.file_picker_hints(),
            Overlay::Menu { ix } => {
                let _g = self.enter_bridge_read(cx);
                self.quick_access
                    .as_ref()
                    .map(|qa| qa.hints(*ix, cx))
                    .unwrap_or_else(|| vec![select(), close()])
            }
            Overlay::TransferSheet | Overlay::ModStore | Overlay::MediaActivity => {
                let _g = self.enter_bridge_read(cx);
                self.store
                    .as_ref()
                    .and_then(|s| s.hints(overlay, cx))
                    .unwrap_or_else(|| vec![close()])
            }
            Overlay::PerfStudio
            | Overlay::HudCustomizer
            | Overlay::Picker
            | Overlay::DisplaySheet
            | Overlay::WifiSheet
            | Overlay::BluetoothSheet
            | Overlay::GameOsk
            | Overlay::Prefixes => {
                let _g = self.enter_bridge_read(cx);
                self.tuning
                    .as_ref()
                    .and_then(|t| t.hints(overlay, cx))
                    .unwrap_or_else(|| vec![close()])
            }
        }
    }

    fn page_hints(
        &self,
        page: &super::super::GamePage,
        main_hint: &impl Fn(&mut Vec<Hint>, Option<&irori_core::GameInfo>),
        cx: &App,
    ) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        let pair = |a: GamepadInput, b: GamepadInput, key: &str| (vec![a, b], t(key));
        let select = || one(Confirm, "bigpicture.hint.select");
        let back = || one(Back, "bigpicture.hint.back");
        let close = || one(Back, "bigpicture.hint.close");
        let switch_tab = || pair(PrevPage, NextPage, "bigpicture.hint.switch_tab");

        if page.screenshot_lightbox.is_some() {
            return vec![
                pair(Left, Right, "bigpicture.activity.hint.step"),
                pair(PrevPage, NextPage, "bigpicture.activity.hint.step"),
                close(),
            ];
        }
        match page.view {
            PageView::Hero => {
                let mut out = vec![select()];
                let in_achievements = page.hero_tab == crate::view::HeroTab::Achievements
                    && page.zone == crate::view::HeroZone::TabContent
                    && !self.show_log;
                if in_achievements {
                    if page.has_achievement_list() {
                        out.push(one(Search, "bigpicture.chip.sort"));
                    } else {
                        out.clear();
                    }
                } else if let Some(game) = self.page_game(cx) {
                    main_hint(&mut out, Some(&game));
                    if main_action(Self::game_state(&game, cx)) == GameAction::Play {
                        out.push(one(Search, "bigpicture.action.play_with_log"));
                    }
                }
                if self.show_log && self.log.is_some() {
                    out.push(pair(PrevPage, NextPage, "bigpicture.hint.scroll_log"));
                } else {
                    let news_enabled = irori_ui::models(cx).settings.read(cx).app.news;
                    let active_tab = page.active_hero_tab(news_enabled);
                    if page.available_tabs(news_enabled).len() > 1 {
                        out.push(switch_tab());
                    }
                    if active_tab == crate::view::HeroTab::News {
                        out.push(pair(Left, Right, "bigpicture.news.hint_switch"));
                    }
                    if active_tab == crate::view::HeroTab::Achievements
                        && page.has_achievement_list()
                    {
                        out.push(pair(
                            PrevTrigger,
                            NextTrigger,
                            "bigpicture.activity.hint.filter",
                        ));
                    }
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
                }) = self
                    .tuning
                    .as_ref()
                    .and_then(|t| t.page_perf_snapshot(cx))
                    .map(|s| s.steam_sync)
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
        }
    }

    pub(crate) fn render_hints(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind = active_kind(cx);
        let mut hints = self.hints(cx);
        if self.tab == Tab::Home
            && self.page.is_none()
            && self.overlay.is_none()
            && (self.look.layout() == crate::layout::HomeLayout::Showcase
                || (self.look.layout() == crate::layout::HomeLayout::Tiles
                    && Self::tile_actions(metrics)))
            && self.home_focus == HomeFocus::Games
            && self.hearth_index.is_none()
            && !self.home_search.searching
            && self.home_search.osk.is_none()
            && self.look.editor.is_none()
            && !metrics.compact
            && self.tab_game().is_some()
        {
            hints.retain(|(keys, _)| {
                !matches!(
                    keys.as_slice(),
                    [GamepadInput::Confirm] | [GamepadInput::Alt]
                )
            });
        }
        // Shoulder and trigger mappings are already visible next to their controls.
        if metrics.width < 82.
            && self.overlay.is_none()
            && self.page.as_ref().is_some_and(|p| {
                p.view == PageView::Hero && p.hero_tab == crate::view::HeroTab::Achievements
            })
        {
            hints.retain(|(keys, _)| {
                !matches!(
                    keys.as_slice(),
                    [GamepadInput::PrevPage, GamepadInput::NextPage]
                        | [GamepadInput::PrevTrigger, GamepadInput::NextTrigger]
                )
            });
        }
        let compact = metrics.width < 66. || hints.len() >= 5;
        let mut left = Vec::with_capacity(hints.len());
        let mut right = Vec::new();
        for (i, (inputs, label)) in hints.into_iter().enumerate() {
            let is_menu = inputs.len() == 1 && inputs[0] == GamepadInput::Menu;
            let first = inputs[0];
            let el = h_flex()
                .id(("bp-hint", i))
                .role(Role::Button)
                .aria_label(label.clone())
                .min_w_0()
                .gap_2()
                .when(compact, |d| d.gap_1())
                .items_center()
                .cursor_pointer()
                .children(inputs.into_iter().map(|input| glyph(input, kind, c, cx)))
                .child(
                    div()
                        .text_color(c.foreground.opacity(0.85))
                        .min_w_0()
                        .truncate()
                        .when(
                            i == 0
                                && matches!(self.home_focus, HomeFocus::DockBar(0))
                                && self.page.is_none(),
                            |d| {
                                d.max_w(rems((metrics.width - 2. * metrics.gutter - 24.).max(9.)))
                                    .truncate()
                            },
                        )
                        .child(label),
                )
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
        let bar = h_flex()
            .id("bp-hints")
            .when(c.hearth, |d| {
                d.bg(c.background).border_t_1().border_color(c.border)
            })
            .w_full()
            .flex_shrink_0()
            .h(rems(metrics.hints))
            .px(rems(metrics.gutter))
            .gap_6()
            .when(compact, |d| d.gap_2())
            .items_center()
            .overflow_hidden()
            .text_base()
            .child(
                h_flex()
                    .gap_6()
                    .min_w_0()
                    .when(compact, |d| d.gap_3())
                    .items_center()
                    .children(left),
            )
            .when(!right.is_empty(), |d| {
                d.child(div().flex_1()).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_6()
                        .items_center()
                        .children(right),
                )
            });
        self.theater_chrome(bar, "bp-hints-theater", cx)
    }

    fn file_picker_hints(&self) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |k, key| (vec![k], t(key));
        let select = one(Confirm, "bigpicture.hint.select");
        let back = one(Back, "bigpicture.hint.back");
        match self.file_picker.as_ref().map(|fp| &fp.mode) {
            Some(FilePickerMode::OpenFile { .. }) => vec![select, back],
            Some(FilePickerMode::SaveFile { .. }) => {
                vec![select, one(Alt, "bigpicture.picker.save_here"), back]
            }
            _ => vec![select, one(Alt, "bigpicture.picker.select_folder"), back],
        }
    }
}
