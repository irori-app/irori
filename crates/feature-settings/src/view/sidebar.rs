//! Settings sidebar navigation, highlight-changed toggle, and footer controls
//! for [`SettingsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::changed_defaults::ChangedSettingsIndex;
use crate::widgets::{
    CAPSULE_RADIUS, HighlightChangedBtnSpec, highlight_changed_button, nav_button_with_dot,
    sidebar_section_label,
};

use super::{SettingsSection, SettingsView};

impl SettingsView {
    pub(super) fn toggle_highlight_changed(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let next = !b.settings.app().ui.highlight_changed_settings;
        b.settings
            .update_app(|s| s.ui.highlight_changed_settings = next);
        self.changed_index = next.then(|| ChangedSettingsIndex::compute(&b.settings.app()));
        cx.notify();
    }

    pub(super) fn refresh_changed_index(&mut self, cx: &mut Context<Self>) {
        let app = models(cx).settings.read(cx).app.clone();
        self.changed_index = app
            .ui
            .highlight_changed_settings
            .then(|| ChangedSettingsIndex::compute(&app));
    }

    #[cfg(test)]
    pub(crate) fn changed_index_for_test(&self) -> Option<&ChangedSettingsIndex> {
        self.changed_index.as_ref()
    }

    pub(super) fn render_nav(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let searching = !self.query.trim().is_empty();
        let warning = cx.theme().warning;
        let highlight_on = self.changed_index.is_some();
        let changed_count = self
            .changed_index
            .as_ref()
            .map_or(0, ChangedSettingsIndex::total_count);
        let mut list = v_flex()
            .id("settings-nav-list")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scrollbar();
        for (gx, group) in crate::layout::SIDEBAR_GROUPS.iter().enumerate() {
            let items: Vec<SettingsSection> = group
                .sections
                .iter()
                .copied()
                .filter(|s| s.supported_on_host())
                .collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(sidebar_section_label(t(group.label_key), gx == 0, cx));
            for s in items {
                let dot = self
                    .changed_index
                    .as_ref()
                    .filter(|idx| idx.has_section(s))
                    .map(|_| warning);
                list = list.child(nav_button_with_dot(
                    ElementId::Name(format!("settings-nav-{}", s.id()).into()),
                    s.icon(),
                    s.label(),
                    !searching && s == self.section,
                    dot,
                    cx,
                    cx.listener(move |this, _, window, cx| this.open(s, true, window, cx)),
                ));
            }
        }
        let config_path = irori_core::Paths::get().config.display().to_string();
        let folder_label = t("settings.nav.settings_folder");
        let folder_tip: SharedString =
            format!("{} ({config_path})", t("settings.nav.settings_folder_tip")).into();
        let muted_fg = cx.theme().muted_foreground;
        let highlight_label = t("settings.nav.highlight_changed");
        let highlight_tip = if !highlight_on {
            t("settings.nav.highlight_changed_tip")
        } else if changed_count == 0 {
            t("settings.nav.highlight_changed_none")
        } else if changed_count == 1 {
            t("settings.nav.highlight_changed_count_one")
        } else {
            t_args(
                "settings.nav.highlight_changed_count_other",
                &[("count", &changed_count.to_string())],
            )
        };
        let highlight_btn = highlight_changed_button(
            HighlightChangedBtnSpec {
                id: "settings-highlight-changed",
                label: highlight_label,
                tooltip: highlight_tip,
                checked: highlight_on,
                has_changes: changed_count > 0,
                count_badge: (highlight_on && changed_count > 0).then_some(changed_count),
                on_click: Box::new(cx.listener(|this, _, _, cx| this.toggle_highlight_changed(cx))),
            },
            cx,
        );
        let folder_btn = Button::new("settings-open-config-folder")
            .debug_selector(|| "settings-open-config-folder".into())
            .outline()
            .small()
            .h_8()
            .w_12()
            .rounded(CAPSULE_RADIUS)
            .flex_shrink_0()
            .accessibility_label(folder_label)
            .tooltip(folder_tip)
            .child(
                h_flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(Icon::new(IconName::FolderOpen).small())
                    .child(
                        Icon::new(IconName::ExternalLink)
                            .xsmall()
                            .text_color(muted_fg),
                    ),
            )
            .on_click(|_, window, cx| crate::form::open_config_folder(window, cx));
        let hairline = irori_ui::surface::hairline_color(cx);
        let config_footer = h_flex()
            .pt_2()
            .mt_2()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(hairline)
            .child(highlight_btn)
            .child(folder_btn);
        v_flex()
            .relative()
            .track_focus(&self.nav_focus)
            .w(rems(15.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .p_3()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(hairline)
            .child(
                div()
                    .w_full()
                    .mb_2()
                    .px_2()
                    .rounded_full()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_strong(cx))
                    .child(
                        Input::new(&self.search)
                            .id("settings-search")
                            .appearance(false)
                            .aria_label(t("settings.common.search_settings"))
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
            )
            .child(list)
            .child(config_footer)
            .child(irori_ui::focus_zones::track_zone_bounds(
                irori_ui::focus_zones::ZoneSlot::SubNav,
            ))
    }
}
