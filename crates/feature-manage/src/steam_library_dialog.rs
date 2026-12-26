//! Dialog for choosing how Irori connects to the local Steam client (full
//! library with optional auto-sync, or installed games only when local
//! detection is still off).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core::Runner;
use irori_ui::components::{ModalShellSpec, Pill, PillTone, open_modal_shell};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::store_ports::steam::ClientLibraryMode;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};
use irori_ui::theme::UiColors;

use super::{start, steam_store};
use crate::accounts::store_icon;
use crate::common::info_tip;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SteamDialogChoice {
    FullLibrary,
    InstalledOnly,
}

struct OptionRowSpec {
    choice: SteamDialogChoice,
    selector: &'static str,
    icon: Icon,
    title: SharedString,
    badge: SharedString,
    description: SharedString,
    extra: Option<AnyElement>,
}

struct SteamLibraryDialog {
    steam_local_off: bool,
    selected: SteamDialogChoice,
    auto_sync: bool,
}

impl SteamLibraryDialog {
    fn select(&mut self, choice: SteamDialogChoice, cx: &mut Context<Self>) {
        if self.selected != choice {
            self.selected = choice;
            cx.notify();
        }
    }

    fn toggle_auto_sync(&mut self, cx: &mut Context<Self>) {
        self.auto_sync = !self.auto_sync;
        cx.notify();
    }

    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.selected;
        let mode = if self.auto_sync {
            ClientLibraryMode::Keep
        } else {
            ClientLibraryMode::Once
        };
        window.close_dialog(cx);
        match choice {
            SteamDialogChoice::FullLibrary => start(mode, false, window, cx),
            SteamDialogChoice::InstalledOnly => {
                crate::accounts::connect_steam_one_click(window, cx)
            }
        }
    }

    fn render_auto_sync_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover_wash = irori_ui::surface::hover_wash(cx);
        h_flex()
            .id("steam-library-auto-sync-row")
            .debug_selector(|| "steam-library-auto-sync".into())
            .w_full()
            .px_3p5()
            .py_2p5()
            .border_t_1()
            .border_color(hairline)
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_wash))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_auto_sync(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_medium()
                    .child(t("manage.steam_library.dialog.auto_sync")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Switch::new("steam-library-auto-sync")
                            .small()
                            .checked(self.auto_sync)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.auto_sync = *on;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_option_row(&self, spec: OptionRowSpec, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let active = self.selected == spec.choice;
        let badge_tone = match spec.choice {
            SteamDialogChoice::FullLibrary => PillTone::Primary,
            SteamDialogChoice::InstalledOnly => PillTone::Success,
        };
        let primary_icon_fg = legible(c.primary, &[theme.popover], ICON_CONTRAST, cx);
        let icon_fg = if active { primary_icon_fg } else { c.muted };
        let radio = div()
            .size_4()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(if active {
                c.primary.opacity(0.65)
            } else {
                c.hairline
            })
            .flex_shrink_0()
            .when(active, |el| {
                el.bg(c.primary.opacity(0.16)).child(
                    Icon::new(IconName::Check)
                        .xsmall()
                        .text_color(primary_icon_fg),
                )
            });
        let choice = spec.choice;
        let selector = spec.selector;
        v_flex()
            .id(selector)
            .debug_selector(move || selector.into())
            .keyboard_focusable(cx)
            .cursor_pointer()
            .w_full()
            .overflow_hidden()
            .rounded(theme.radius)
            .border_1()
            .border_color(if active {
                c.primary.opacity(0.55)
            } else {
                c.hairline
            })
            .bg(if active {
                c.primary.opacity(0.10)
            } else {
                c.muted_bg
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(choice, cx)))
            .child(
                h_flex()
                    .w_full()
                    .px_3p5()
                    .py_3()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(rems(2.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if active {
                                c.primary.opacity(0.16)
                            } else {
                                theme.muted
                            })
                            .border_1()
                            .border_color(if active {
                                c.primary.opacity(0.45)
                            } else {
                                c.hairline
                            })
                            .child(spec.icon.small().text_color(icon_fg)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().text_sm().font_semibold().child(spec.title))
                                    .child(Pill::tonal(spec.badge, badge_tone)),
                            )
                            .child(div().text_xs().text_color(c.muted).child(spec.description)),
                    )
                    .child(radio),
            )
            .when_some(spec.extra, |col, row| {
                col.child(
                    div()
                        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(row),
                )
            })
            .into_any_element()
    }
}

impl Render for SteamLibraryDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let radius = theme.radius;
        let primary_icon = legible(c.primary, &[theme.popover], ICON_CONTRAST, cx);
        let warning_icon = legible(c.warning, &[theme.popover], ICON_CONTRAST, cx);
        let auto_sync_row = self.render_auto_sync_row(cx);

        let body: AnyElement = if self.steam_local_off {
            v_flex()
                .gap_2()
                .child(
                    self.render_option_row(
                        OptionRowSpec {
                            choice: SteamDialogChoice::FullLibrary,
                            selector: "steam-library-opt-full",
                            icon: store_icon(&Runner::Steam),
                            title: t("manage.steam_library.dialog.full_library"),
                            badge: t("manage.steam_library.dialog.badge_recommended"),
                            description: t("manage.steam_library.dialog.full_library_help"),
                            extra: (self.selected == SteamDialogChoice::FullLibrary)
                                .then_some(auto_sync_row),
                        },
                        cx,
                    ),
                )
                .child(self.render_option_row(
                    OptionRowSpec {
                        choice: SteamDialogChoice::InstalledOnly,
                        selector: "steam-library-dialog-installed-only",
                        icon: Icon::new(IconName::HardDrive),
                        title: t("manage.steam_library.dialog.installed_only"),
                        badge: t("manage.steam_library.dialog.badge_offline"),
                        description: t("manage.steam_library.dialog.installed_only_help"),
                        extra: None,
                    },
                    cx,
                ))
                .into_any_element()
        } else {
            v_flex()
                .overflow_hidden()
                .rounded(radius)
                .border_1()
                .border_color(c.hairline)
                .bg(c.muted_bg)
                .child(
                    h_flex()
                        .px_3p5()
                        .py_3()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .size(rems(2.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(c.primary.opacity(0.14))
                                .border_1()
                                .border_color(c.primary.opacity(0.32))
                                .child(store_icon(&Runner::Steam).small().text_color(primary_icon)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("manage.steam_library.dialog.full_library")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted)
                                        .child(t("manage.steam_library.dialog.full_library_help")),
                                ),
                        ),
                )
                .child(auto_sync_row)
                .into_any_element()
        };

        let show_restart_note = self.selected == SteamDialogChoice::FullLibrary;
        let detail_tip = if self.auto_sync {
            t("manage.steam_library.dialog.warning_keep")
        } else {
            t("manage.steam_library.dialog.warning_once")
        };
        let cta_label = match self.selected {
            SteamDialogChoice::FullLibrary => t("manage.steam_library.dialog.cta_once"),
            SteamDialogChoice::InstalledOnly => t("manage.steam_library.dialog.cta_installed"),
        };

        let online = models(cx).accounts.read(cx).online;
        let left = Button::new("steam-library-sign-in")
            .debug_selector(|| "steam-library-sign-in".into())
            .ghost()
            .small()
            .rounded_full()
            .icon(IconName::LogIn)
            .label(t("manage.steam_library.dialog.sign_in"))
            .disabled(!online)
            .on_click(|_, window, cx| {
                window.close_dialog(cx);
                crate::open_login_dialog(Runner::Steam, window, cx);
            })
            .into_any_element();
        let right = vec![
            Button::new("steam-library-cancel")
                .debug_selector(|| "steam-library-dialog-cancel".into())
                .outline()
                .small()
                .rounded_full()
                .label(t("manage.steam_library.dialog.cancel"))
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element(),
            Button::new("steam-library-confirm")
                .debug_selector(|| "steam-library-dialog-confirm".into())
                .primary()
                .small()
                .rounded_full()
                .label(cta_label)
                .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)))
                .into_any_element(),
        ];

        v_flex()
            .gap_3()
            .child(body)
            .when(show_restart_note, |col| {
                col.child(
                    h_flex()
                        .debug_selector(|| "steam-library-dialog-warning".into())
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(radius)
                        .bg(c.warning.opacity(0.08))
                        .border_1()
                        .border_color(c.warning.opacity(0.24))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .flex_shrink_0()
                                .text_color(warning_icon),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("manage.steam_library.dialog.restart_note")),
                        )
                        .child(info_tip("steam-library-cef", detail_tip, cx)),
                )
            })
            .child(
                h_flex()
                    .debug_selector(|| "steam-library-dialog-footer".into())
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(left)
                    .child(h_flex().gap_2().items_center().children(right)),
            )
    }
}

/// Choose how to connect Steam (full library with optional auto-sync, or
/// installed games only when local detection is still off).
pub fn open_steam_library_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    if steam_store(cx).is_none() {
        return;
    }
    let steam_local_off = !models(cx).settings.read(cx).app.steam_local;
    let title = if steam_local_off {
        t("manage.steam_library.dialog.title_connect")
    } else {
        t("manage.steam_library.dialog.title")
    };
    let dialog = cx.new(|_| SteamLibraryDialog {
        steam_local_off,
        selected: SteamDialogChoice::FullLibrary,
        auto_sync: false,
    });
    open_modal_shell(
        ModalShellSpec::new(title, 34.),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}
