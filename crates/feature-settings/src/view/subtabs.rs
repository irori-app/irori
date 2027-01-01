//! Context tabs and change indicators for the selected settings section.
use super::*;
use irori_ui::components::{CapsuleTab, CapsuleTabs};

impl SettingsView {
    pub(super) fn visible_subtabs(
        &self,
    ) -> Option<(&'static str, Vec<crate::layout::SubTab>, &'static str)> {
        Some(match self.section {
            SettingsSection::Controller if self.controller_tab != "test" => (
                "settings-controller-tabs",
                crate::layout::CONTROLLER_TABS
                    .iter()
                    .filter(|t| t.id != "test")
                    .cloned()
                    .collect(),
                self.controller_tab,
            ),
            SettingsSection::GameDefaults
                if matches!(self.defaults_tab, "performance" | "gamescope") =>
            {
                (
                    "settings-defaults-tabs",
                    crate::layout::supported_defaults_tabs()
                        .into_iter()
                        .filter(|t| matches!(t.id, "performance" | "gamescope"))
                        .map(|mut tab| {
                            if tab.id == "performance" {
                                tab.label_key = "settings.game.section.display_gpu";
                            }
                            tab
                        })
                        .collect(),
                    self.defaults_tab,
                )
            }
            _ => return None,
        })
    }
    pub(super) fn render_subtabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, tabs, current) = self.visible_subtabs()?;
        if tabs.len() <= 1 {
            return None;
        }
        let selected = tabs.iter().position(|tab| tab.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|tab| tab.id).collect();
        let warning = cx.theme().warning;
        let section = self.section;
        Some(
            div()
                .pb_2()
                .child(
                    CapsuleTabs::new(id)
                        .selected_index(selected)
                        .children(tabs.iter().map(|tab| {
                            let tab_id = tab.id;
                            let changed_dot = self
                                .changed_index
                                .as_ref()
                                .filter(|idx| idx.has_subtab(section, tab_id))
                                .map(|_| {
                                    div()
                                        .debug_selector(move || {
                                            format!("subtab-changed-dot-{tab_id}")
                                        })
                                        .flex_none()
                                        .size_1p5()
                                        .rounded_full()
                                        .bg(warning)
                                        .into_any_element()
                                });
                            CapsuleTab::new(t(tab.label_key))
                                .icon(tab.icon)
                                .opt_suffix(changed_dot)
                        }))
                        .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                            if let Some(&tab_id) = tab_ids.get(*ix) {
                                this.set_subtab(tab_id, window, cx);
                            }
                        })),
                )
                .into_any_element(),
        )
    }
}
