//! Settings sidebar navigation, highlight-changed toggle, and footer controls
//! for [`SettingsView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, rems,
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
    fn hud_nav_item(&self, searching: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = SettingsSection::PerformanceHud;
        let dot = self
            .changed_index
            .as_ref()
            .filter(|idx| idx.has_section(s))
            .map(|_| cx.theme().warning);
        div().pl(rems(0.7)).child(nav_button_with_dot(
            ElementId::Name(format!("settings-nav-{}", s.id()).into()),
            s.icon(),
            s.label(),
            !searching && self.section == s,
            dot,
            cx,
            cx.listener(move |this, _, w, cx| this.open(s, true, w, cx)),
        ))
    }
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

    fn navigation_items(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let searching = !self.query.trim().is_empty();
        let warning = cx.theme().warning;
        let mut rows = Vec::new();
        let mut target = None;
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
            rows.push(sidebar_section_label(t(group.label_key), gx == 0, cx).into_any_element());
            for s in items {
                let dot = self
                    .changed_index
                    .as_ref()
                    .filter(|idx| idx.has_section(s))
                    .map(|_| warning);
                if matches!(
                    s,
                    SettingsSection::PerformanceHud
                        | SettingsSection::Appearance
                        | SettingsSection::Controller
                ) {
                    continue;
                }
                if matches!(s, SettingsSection::General | SettingsSection::GameDefaults) {
                    let defaults = s == SettingsSection::GameDefaults;
                    if defaults {
                        rows.push(
                            nav_button_with_dot(
                                ElementId::Name("settings-nav-defaults-toggle".into()),
                                if self.defaults_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                s.label(),
                                false,
                                dot,
                                cx,
                                cx.listener(|this, _, _, cx| {
                                    this.defaults_expanded = !this.defaults_expanded;
                                    cx.notify();
                                }),
                            )
                            .into_any_element(),
                        );
                        if !self.defaults_expanded {
                            continue;
                        }
                    }
                    let (tabs, current) = if defaults {
                        (crate::layout::supported_defaults_tabs(), self.defaults_tab)
                    } else {
                        (crate::layout::GENERAL_TABS.to_vec(), self.general_tab)
                    };
                    let mut hud_inserted = false;
                    for tab in tabs {
                        if !defaults && tab.id == "big-picture" {
                            for dest in [SettingsSection::Appearance, SettingsSection::Controller] {
                                if dest.supported_on_host() {
                                    let dot = self
                                        .changed_index
                                        .as_ref()
                                        .filter(|i| i.has_section(dest))
                                        .map(|_| warning);
                                    if self.section == dest {
                                        target = Some(rows.len());
                                    }
                                    rows.push(
                                        nav_button_with_dot(
                                            ElementId::Name(
                                                format!("settings-nav-{}", dest.id()).into(),
                                            ),
                                            dest.icon(),
                                            dest.label(),
                                            !searching && self.section == dest,
                                            dot,
                                            cx,
                                            cx.listener(move |this, _, window, cx| {
                                                this.open(dest, true, window, cx)
                                            }),
                                        )
                                        .into_any_element(),
                                    );
                                }
                            }
                        }
                        if defaults && tab.id == "gamescope" {
                            continue;
                        }
                        if defaults && !hud_inserted && tab.id == "replay" {
                            hud_inserted = true;
                            if SettingsSection::PerformanceHud.supported_on_host() {
                                if self.section == SettingsSection::PerformanceHud {
                                    target = Some(rows.len());
                                }
                                rows.push(self.hud_nav_item(searching, cx).into_any_element());
                            }
                        }
                        let active = current == tab.id
                            || (defaults && tab.id == "performance" && current == "gamescope");
                        let mark = self
                            .changed_index
                            .as_ref()
                            .filter(|idx| idx.has_subtab(s, tab.id))
                            .map(|_| warning);
                        let button = nav_button_with_dot(
                            ElementId::Name(format!("settings-nav-{}-{}", s.id(), tab.id).into()),
                            tab.icon,
                            t(tab.label_key),
                            !searching && s == self.section && active,
                            None,
                            cx,
                            cx.listener(move |this, _, window, cx| {
                                if defaults {
                                    this.defaults_tab = tab.id
                                } else {
                                    this.general_tab = tab.id
                                }
                                this.open(s, true, window, cx)
                            }),
                        );
                        if active && self.section == s {
                            target = Some(rows.len());
                        }
                        rows.push(
                            div()
                                .relative()
                                .debug_selector(move || format!("page-{}", tab.id))
                                .pl(rems(if defaults { 0.7 } else { 0.0 }))
                                .child(button)
                                .children(mark.map(|_| {
                                    div()
                                        .absolute()
                                        .right_2()
                                        .top_4()
                                        .size_2()
                                        .rounded_full()
                                        .bg(warning)
                                        .debug_selector(move || {
                                            format!("subtab-changed-dot-{}", tab.id)
                                        })
                                }))
                                .into_any_element(),
                        );
                    }
                    if defaults
                        && !hud_inserted
                        && SettingsSection::PerformanceHud.supported_on_host()
                    {
                        if self.section == SettingsSection::PerformanceHud {
                            target = Some(rows.len());
                        }
                        rows.push(self.hud_nav_item(searching, cx).into_any_element());
                    }
                    continue;
                }
                if self.section == s {
                    target = Some(rows.len());
                }
                rows.push(
                    nav_button_with_dot(
                        ElementId::Name(format!("settings-nav-{}", s.id()).into()),
                        s.icon(),
                        s.label(),
                        !searching && s == self.section,
                        dot,
                        cx,
                        cx.listener(move |this, _, window, cx| this.open(s, true, window, cx)),
                    )
                    .debug_selector(move || format!("settings-row-{}", s.id()))
                    .into_any_element(),
                );
            }
        }
        self.nav_viewport(rows, target, searching, cx)
    }

    fn nav_viewport(
        &mut self,
        rows: Vec<gpui_kit::AnyElement>,
        target: Option<usize>,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let list = v_flex()
            .id("settings-nav-list")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll);
        // Follow navigation and resizes, without fighting manual scrolling.
        if target != self.last_revealed && !searching {
            if let Some(index) = target {
                // GPUI measures the viewport after the prepaint scroll pass.
                // Reuse its new bounds on the next pass, including on first open.
                let view = cx.weak_entity();
                cx.defer(move |cx| {
                    if let Err(error) = view.update(cx, |this, cx| {
                        if this.last_revealed == Some(index) {
                            this.nav_scroll.scroll_to_item(index);
                            cx.notify();
                        }
                    }) {
                        tracing::debug!(%error,"settings closed before navigation");
                    }
                });
            }
            self.last_revealed = target;
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list.children(rows))
            .flex()
            .flex_col()
            .vertical_scrollbar(&self.nav_scroll)
    }

    pub(super) fn render_nav(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let highlight_on = self.changed_index.is_some();
        let changed_count = self
            .changed_index
            .as_ref()
            .map_or(0, ChangedSettingsIndex::total_count);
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
            .debug_selector(|| "settings-sidebar".into())
            .track_focus(&self.nav_focus)
            .w(rems(17.5))
            .max_w(gpui_kit::relative(0.36))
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
            .child(self.navigation_items(cx))
            .child(config_footer)
            .child(irori_ui::focus_zones::track_zone_bounds(
                irori_ui::focus_zones::ZoneSlot::SubNav,
            ))
    }
}
