//! Dialog for creating an Irori-managed macOS Windows Steam prefix with a
//! chosen Wine/Sikarugir runtime and optional folder name so users can keep
//! multiple managed Steam prefixes side by side.

use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, WeakEntity, Window, div,
};
use irori_core::WineInstallation;
use irori_ui::i18n::t;
use irori_ui::style::visible_size;

use crate::common::PILL;
use crate::launchers::WineChoice;

use super::super::AccountsView;

/// Open the "Create managed Steam prefix" dialog, letting the user pick a
/// compatible macOS Wine/Sikarugir runtime and an optional prefix folder name.
pub(super) fn open_create_steam_bottle_dialog(
    owner: WeakEntity<AccountsView>,
    online: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| CreateSteamBottleDialog::new(owner, online, window, cx));
    let title = t("manage.steam_bottle.create_dialog.title");
    let rem = window.rem_size();
    let vis = visible_size(window);
    let width = (rem * 32.).min((vis.width - rem * 4.).max(rem * 20.));
    window.open_dialog(cx, move |d, _, _| {
        d.title(title.clone()).w(width).child(view.clone())
    });
}

struct CreateSteamBottleDialog {
    owner: WeakEntity<AccountsView>,
    online: bool,
    runtimes: Vec<WineInstallation>,
    runtime_select: Entity<SelectState<Vec<WineChoice>>>,
    name_input: Entity<InputState>,
}

impl CreateSteamBottleDialog {
    fn new(
        owner: WeakEntity<AccountsView>,
        online: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_items = vec![WineChoice {
            value: "".into(),
            title: t("manage.steam_bottle.create_dialog.runtime_auto"),
        }];
        let runtime_select = cx.new(|cx| {
            SelectState::new(initial_items, Some(IndexPath::default().row(0)), window, cx)
        });
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.steam_bottle.create_dialog.name_placeholder"))
        });

        if let Some(steam) = crate::steam_library::steam_store(cx) {
            let task = irori_ui::run(
                cx,
                async move { Ok(steam.list_mac_bottle_runtimes().await) },
            );
            cx.spawn_in(window, async move |this, cx| {
                let Ok(found) = task.await else { return };
                let _ = this.update_in(cx, |this, window, cx| {
                    let mut items = Vec::with_capacity(1 + found.len());
                    items.push(WineChoice {
                        value: "".into(),
                        title: t("manage.steam_bottle.create_dialog.runtime_auto"),
                    });
                    for w in &found {
                        let label = if w.name.is_empty() {
                            w.bin.clone()
                        } else {
                            w.name.clone()
                        };
                        items.push(WineChoice {
                            value: w.bin.clone().into(),
                            title: label.into(),
                        });
                    }
                    this.runtimes = found;
                    this.runtime_select.update(cx, |s, cx| {
                        s.set_items(items, window, cx);
                        s.set_selected_index(Some(IndexPath::default().row(0)), window, cx);
                    });
                    cx.notify();
                });
            })
            .detach();
        }

        Self {
            owner,
            online,
            runtimes: Vec::new(),
            runtime_select,
            name_input,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_bin = self
            .runtime_select
            .read(cx)
            .selected_value()
            .map(|v| v.to_string())
            .filter(|s| !s.is_empty());
        let chosen_wine =
            selected_bin.and_then(|bin| self.runtimes.iter().find(|w| w.bin == bin).cloned());
        let raw_name = self.name_input.read(cx).value().to_string();
        let chosen_name = (!raw_name.trim().is_empty()).then(|| raw_name.trim().to_string());
        let owner = self.owner.clone();

        window.close_dialog(cx);
        cx.defer_in(window, move |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.start_create_managed_steam_bottle(chosen_wine, chosen_name, window, cx);
            });
        });
    }
}

impl Render for CreateSteamBottleDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .id("steam-bottle-create-dialog")
            .debug_selector(|| "steam-bottle-create-dialog".into())
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .child(t("manage.steam_bottle.create_dialog.runtime_label")),
                    )
                    .child(Select::new(&self.runtime_select).small())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.steam_bottle.create_dialog.runtime_help")),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .child(t("manage.steam_bottle.create_dialog.name_label")),
                    )
                    .child(Input::new(&self.name_input).small())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.steam_bottle.create_dialog.name_help")),
                    ),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("steam-bottle-create-cancel")
                            .small()
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.steam_bottle.create_dialog.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("steam-bottle-create-submit")
                            .debug_selector(|| "steam-bottle-create-submit".into())
                            .small()
                            .primary()
                            .rounded(PILL)
                            .label(t("manage.steam_bottle.create_dialog.submit"))
                            .disabled(!self.online)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}
