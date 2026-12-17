//! The library with no games at all: what Irori found on this computer
//! (Steam, emulators and ROM folders, other launchers, stores to log in
//! to; drawn by the management screens through
//! `irori_ui::hooks::found_sources`), with Refresh, Add game and Add games
//! from a folder below. Without the hook (tests) it says the library is
//! empty and offers the same ways in.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div,
};
use irori_ui::components::EmptyState;
use irori_ui::i18n::t;
use irori_ui::{Route, models, navigate};

use super::LibraryView;
use crate::dialogs;

fn outline_btn(
    id: &'static str,
    icon: IconName,
    key: &'static str,
    on_click: fn(&mut Window, &mut App),
) -> Button {
    Button::new(id)
        .outline()
        .icon(icon)
        .label(t(key))
        .on_click(move |_, w, cx| on_click(w, cx))
}

impl LibraryView {
    /// The body of a library without games.
    pub(super) fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.found_sources.is_none() {
            self.found_sources = irori_ui::hooks::found_sources(window, cx);
        }
        let body: AnyElement = if let Some(found) = self.found_sources.clone() {
            type QuickAction = (
                &'static str,
                IconName,
                &'static str,
                fn(&mut Window, &mut App),
            );
            let quick: [QuickAction; 4] = [
                (
                    "empty-add",
                    IconName::Plus,
                    "library.header.add_game",
                    dialogs::sideload::open_add_game_dialog,
                ),
                (
                    "empty-folder",
                    IconName::FolderPlus,
                    "library.folder.title",
                    dialogs::folder::open_add_folder_dialog,
                ),
                (
                    "empty-refresh",
                    IconName::RefreshCw,
                    "library.header.refresh",
                    |_, cx| irori_ui::models::refresh_library(false, cx),
                ),
                (
                    "empty-stores",
                    IconName::Store,
                    "library.empty.log_in",
                    |_, cx| navigate(Route::Stores, cx),
                ),
            ];
            let actions = h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .justify_center()
                .children(quick.into_iter().map(|(id, icon, key, on_click)| {
                    Button::new(id)
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(icon)
                        .label(t(key))
                        .on_click(move |_, w, cx| on_click(w, cx))
                }));
            div()
                .id("library-empty")
                .size_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .px_6()
                        .py_10()
                        .gap_4()
                        .child(found)
                        .child(actions),
                )
                .into_any_element()
        } else {
            let logged_in = models(cx).accounts.read(cx).any_logged_in();
            let (icon, title, desc, lead) = if logged_in {
                (
                    IconName::Gamepad2,
                    "library.empty.title",
                    "library.empty.description",
                    Button::new("empty-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t("library.header.refresh"))
                        .on_click(|_, _, cx| irori_ui::models::refresh_library(false, cx)),
                )
            } else {
                (
                    IconName::LogIn,
                    "library.empty.no_stores_title",
                    "library.empty.no_stores_description",
                    Button::new("empty-accounts")
                        .primary()
                        .icon(IconName::LogIn)
                        .label(t("library.empty.log_in"))
                        .on_click(|_, _, cx| navigate(Route::Stores, cx)),
                )
            };
            EmptyState::new(icon, t(title))
                .description(t(desc))
                .action(
                    h_flex()
                        .gap_2()
                        .child(lead)
                        .child(outline_btn(
                            "empty-add",
                            IconName::Plus,
                            "library.header.add_game",
                            dialogs::sideload::open_add_game_dialog,
                        ))
                        .child(outline_btn(
                            "empty-emulation",
                            IconName::Joystick,
                            "library.empty.set_up_emulation",
                            irori_ui::hooks::open_emulation_setup,
                        )),
                )
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .child(body)
            .child(irori_ui::tour::mark(irori_ui::tour::anchors::LIBRARY_GAMES))
            .into_any_element()
    }
}
