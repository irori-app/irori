//! The library with no games at all: header with quick actions (Add game,
//! Add games from a folder, Refresh) above what Irori found on this computer
//! (drawn by the management screens through `irori_ui::hooks::found_sources`).
//! Without the hook (tests) it says the library is empty and offers the same
//! ways in.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, rems,
};
use irori_ui::components::{BrandMark, EmptyState};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};
use irori_ui_dialogs::tour;

use super::LibraryView;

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
            let c = UiColors::of(cx);
            let quick_actions = h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .child(
                    Button::new("empty-add")
                        .debug_selector(|| "empty-add".into())
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::Plus)
                        .label(t("library.header.add_game"))
                        .on_click(|_, w, cx| irori_ui::import_dialogs::open_add_game_dialog(w, cx)),
                )
                .child(
                    Button::new("empty-folder")
                        .debug_selector(|| "empty-folder".into())
                        .outline()
                        .small()
                        .rounded_full()
                        .icon(IconName::FolderPlus)
                        .label(t("library.folder.title"))
                        .on_click(|_, w, cx| {
                            irori_ui::import_dialogs::open_add_folder_dialog(w, cx)
                        }),
                )
                .child(
                    Button::new("empty-refresh")
                        .debug_selector(|| "empty-refresh".into())
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("library.header.refresh"))
                        .on_click(|_, _, cx| irori_ui::models::refresh_library(false, cx)),
                );

            let header = h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_3()
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .min_w_0()
                        .child(
                            h_flex()
                                .size(rems(2.6))
                                .rounded_full()
                                .bg(c.secondary)
                                .border_1()
                                .border_color(c.hairline)
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(BrandMark::new(rems(1.65))),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_xl().font_bold().child(t("library.empty.title")))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(t("library.empty.sources_hint")),
                                ),
                        ),
                )
                .child(quick_actions);

            div()
                .id("library-empty")
                .size_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .w_full()
                        .min_h_full()
                        .items_center()
                        .justify_center()
                        .px_6()
                        .py_6()
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(rems(64.))
                                .gap_4()
                                .child(header)
                                .child(found),
                        ),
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
                            irori_ui::import_dialogs::open_add_game_dialog,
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
            .child(tour::mark(tour::anchors::LIBRARY_GAMES))
            .into_any_element()
    }
}
