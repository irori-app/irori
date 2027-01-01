//! Shared headers for existing destinations. Keep the original section IDs for
//! search, bookmarks, lazy loading and the log viewer's lifetime.
use super::*;
use irori_ui::components::{CapsuleTab, CapsuleTabs};

impl SettingsView {
    pub(super) fn in_system(&self) -> bool {
        matches!(self.section, SettingsSection::Logs | SettingsSection::About)
            || (self.section == SettingsSection::General && self.general_tab == "recovery")
    }

    pub(super) fn family(&self, cx: &Context<Self>) -> Option<(bool, usize)> {
        match self.section {
            SettingsSection::Media => Some((
                false,
                1 + usize::from(self.app_form.read(cx).playback_selected()),
            )),
            SettingsSection::General if self.general_tab == "library" => Some((false, 0)),
            SettingsSection::About => Some((true, 0)),
            SettingsSection::Logs => Some((true, 1)),
            SettingsSection::General if self.general_tab == "recovery" => Some((true, 2)),
            _ => None,
        }
    }

    pub(super) fn select_family(
        &mut self,
        system: bool,
        index: usize,
        sync: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = match (system, index) {
            (true, 0) => SettingsSection::About,
            (true, 1) => SettingsSection::Logs,
            (true, 2) | (false, 0) => {
                self.general_tab = if system { "recovery" } else { "library" };
                SettingsSection::General
            }
            (false, 1 | 2) => {
                self.app_form
                    .update(cx, |form, cx| form.select_media_tab(index == 2, cx));
                SettingsSection::Media
            }
            _ => return,
        };
        self.open(section, sync, window, cx);
    }

    pub(super) fn family_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (system, index) = self.family(cx)?;
        let tabs = if system {
            [
                ("system-about", t("settings.page.about")),
                ("system-logs", t("settings.game.section.log")),
                ("system-recovery", t("settings.nav.recovery")),
            ]
        } else {
            [
                ("library-behavior", t("settings.nav.behavior")),
                ("media-library", t("settings.nav.metadata")),
                ("media-display", t("settings.media.playback")),
            ]
        };
        Some(
            CapsuleTabs::new(if system { "system-tabs" } else { "media-tabs" })
                .selected_index(index)
                .children(
                    tabs.into_iter()
                        .map(|(id, label)| CapsuleTab::new(label).debug_selector(id)),
                )
                .on_click(cx.listener(move |this, ix: &usize, w, cx| {
                    this.select_family(system, *ix, true, w, cx)
                }))
                .into_any_element(),
        )
    }
}
