//! File/folder picker rows and executable path auto-detection for `SideloadDialog`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{Context, Entity, ParentElement as _, Styled as _, Window, div};
use irori_ui::i18n::t;
use irori_ui::wine_choice::WineChoice;

use crate::dialogs::{pick_path, text};

use super::SideloadDialog;
use super::helpers::{InstallerState, title_from_executable};
use super::openers::new_app_prefix;

impl SideloadDialog {
    pub(super) fn sync_new_app_prefix(
        &self,
        state: &Entity<InputState>,
        event: &InputEvent,
        wine: &Entity<WineChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && self.provisional.is_none()
            && !self.installer.is_busy()
        {
            let title = state.read(cx).value().trim().to_string();
            let prefix = new_app_prefix(&title, cx);
            wine.update(cx, |w, cx| w.set_default_prefix(&prefix, window, cx));
        }
    }

    pub(super) fn browse(
        &mut self,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = pick_path(directories, t("library.sideload.picker.select"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                let value = path.to_string_lossy().into_owned();
                let input = target(this).clone();
                input.update(cx, |s, cx| s.set_value(value, window, cx));
                // Suggest a title from the executable when none was entered.
                if std::ptr::eq(target(this), &this.executable) {
                    if text(&this.title, cx).is_empty()
                        && let Some(title) = title_from_executable(&path)
                    {
                        this.title
                            .update(cx, |s, cx| s.set_value(title, window, cx));
                    }
                    if this.editing.is_none()
                        && let Some(wine) = &this.wine
                        && wine.read(cx).setup(cx).prefix.is_empty()
                        && let Some(detected) = irori_runtime::enclosing_wine_prefix(&path)
                    {
                        wine.update(cx, |w, cx| w.set_prefix(&detected, window, cx));
                    }
                    if matches!(
                        this.installer,
                        InstallerState::Choose { .. } | InstallerState::Manual { .. }
                    ) {
                        this.installer = InstallerState::Idle;
                    }
                }
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn path_row(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        self.path_row_inner(id, target, directories, cx)
    }

    pub(super) fn path_row_inner(
        &self,
        id: &'static str,
        target: fn(&Self) -> &Entity<InputState>,
        directories: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        h_flex()
            .w_full()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(target(self))))
            .child(
                Button::new(id)
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("library.common.browse"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.browse(target, directories, window, cx)
                    })),
            )
    }
}
