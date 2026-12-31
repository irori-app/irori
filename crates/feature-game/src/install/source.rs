//! Choose an owned copy for this installation without changing the library default.
use std::rc::Rc;

use super::{InstallMode, InstallSheet, ProtonDownload};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window,
};
use irori_core::{GameId, GameInfo, Runner, StatusKind};
use irori_ui::components::{ModalShellSpec, StoreLogo, open_modal_shell};
use irori_ui::i18n::t;
use irori_ui::{backend, models};
use irori_ui_dialogs::copies::{self, CopyAction};

struct Choice {
    id: GameId,
    label: String,
    client: bool,
}

fn eligible(game: &GameInfo, busy: bool) -> bool {
    !busy
        && !game.is_installed
        && !game.is_dlc
        && !game.runner().is_read_only()
        && !matches!(game.runner(), Runner::Sideload | Runner::Emulation)
        && game.installable
}

fn choices(current: &GameId, cx: &App) -> Vec<Choice> {
    let group = copies::of(current, cx);
    if group.len() < 2 {
        return Vec::new();
    }
    let stores = backend(cx);
    let statuses = models(cx).statuses.read(cx);
    let downloads = models(cx).downloads.read(cx);
    group
        .iter()
        .filter_map(|game| {
            let id = game.id();
            let busy = statuses.kind(&id).is_some_and(StatusKind::is_busy)
                || downloads.queue.active.iter().any(|item| item.id == id);
            let client = !stores.store_manages_installs(&id.runner);
            if !eligible(game, busy) || (client && !id.runner.has_client()) {
                return None;
            }
            let name = copies::copy_label(game, &group, None);
            let label = if client {
                copies::action_label(CopyAction::Install, &name).to_string()
            } else {
                name.text()
            };
            Some(Choice { id, label, client })
        })
        .collect()
}

fn locked(sheet: &InstallSheet) -> bool {
    sheet.is_modify()
        || sheet.submitting
        || sheet.password_busy
        || sheet.offline.is_busy()
        || matches!(
            sheet.proton,
            ProtonDownload::Finding | ProtonDownload::Running(_)
        )
}

fn select(from: &GameId, to: &GameId, path: Option<String>, window: &mut Window, cx: &mut App) {
    // Revalidate ownership and queue state after the menu has opened.
    if !choices(from, cx).iter().any(|c| &c.id == to) {
        return;
    }
    window.close_dialog(cx);
    super::open_sheet_at(to.clone(), InstallMode::Install, path, window, cx);
}

pub(super) fn selector(sheet: &Entity<InstallSheet>, cx: &App) -> Option<AnyElement> {
    let state = sheet.read(cx);
    if state.is_modify() {
        return None;
    }
    let id = state.id.clone();
    let options = choices(&id, cx);
    if !options.iter().any(|c| c.id == id) || !options.iter().any(|c| c.id.runner != id.runner) {
        return None;
    }
    let weak = sheet.downgrade();
    let runner = id.runner.clone();
    let debug_id = id.key();
    Some(
        Button::new("install-source")
            .debug_selector(move || format!("install-source-{debug_id}"))
            .small()
            .outline()
            .rounded_full()
            .disabled(locked(state))
            .when_some(StoreLogo::of_runner(&runner), |b, logo| b.icon(logo.icon()))
            .label(irori_ui::i18n::runner_name(&runner))
            .child(gpui_kit::component::Icon::new(IconName::ChevronDown).xsmall())
            .tooltip(t("game.install.choose_store"))
            .dropdown_menu(move |mut menu, _, _| {
                for option in &options {
                    let target = option.id.clone();
                    let weak = weak.clone();
                    let selected = target == id;
                    let mut entry = PopupMenuItem::new(option.label.clone()).checked(selected);
                    if option.client {
                        entry = entry.icon(IconName::ExternalLink);
                    }
                    menu = menu.item(entry.on_click(move |_, window, cx| {
                        let Some(sheet) = weak.upgrade() else { return };
                        let state = sheet.read(cx);
                        if selected || locked(state) {
                            return;
                        }
                        let from = state.id.clone();
                        let value = state.path.read(cx).value().to_string();
                        let path =
                            (!value.is_empty() && value != state.initial_path).then_some(value);
                        select(&from, &target, path, window, cx);
                    }));
                }
                menu
            })
            .into_any_element(),
    )
}

// External clients have no Irori install form. Offer the alternatives before handing off.
pub(super) fn choose_before_handoff(id: &GameId, window: &mut Window, cx: &mut App) -> bool {
    if !id.runner.has_client() || backend(cx).store_manages_installs(&id.runner) {
        return false;
    }
    let options = choices(id, cx);
    if !options.iter().any(|c| c.id == *id) || !options.iter().any(|c| c.id.runner != id.runner) {
        return false;
    }
    let from = id.clone();
    open_modal_shell(
        ModalShellSpec::new(t("game.install.choose_store"), 28.),
        Rc::new(move |_, _| {
            v_flex()
                .gap_2()
                .children(options.iter().enumerate().map(|(ix, option)| {
                    let target = option.id.clone();
                    let from = from.clone();
                    let key = target.key();
                    Button::new(("install-client-source", ix))
                        .debug_selector(move || format!("install-client-{key}"))
                        .outline()
                        .w_full()
                        .when_some(StoreLogo::of_runner(&target.runner), |b, logo| {
                            b.icon(logo.icon())
                        })
                        .label(option.label.clone())
                        .when(option.client, |b| {
                            b.child(gpui_kit::component::Icon::new(IconName::ExternalLink).small())
                        })
                        .on_click(move |_, window, cx| select(&from, &target, None, window, cx))
                }))
                .into_any_element()
        }),
        None,
        window,
        cx,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_available_install_targets_are_offered() {
        let mut game = GameInfo {
            runner: Some(Runner::Gog),
            installable: true,
            ..Default::default()
        };
        assert!(eligible(&game, false));
        assert!(!eligible(&game, true));
        game.is_installed = true;
        assert!(!eligible(&game, false));
        game.is_installed = false;
        game.is_dlc = true;
        assert!(!eligible(&game, false));
        game.is_dlc = false;
        game.installable = false;
        assert!(!eligible(&game, false));
        game.installable = true;
        for runner in [Runner::Sideload, Runner::Emulation, Runner::Psn] {
            game.runner = Some(runner);
            assert!(!eligible(&game, false));
        }
    }
}
