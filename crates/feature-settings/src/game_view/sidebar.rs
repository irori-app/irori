//! Sidebar grouping, section metadata, and navigation rendering for
//! `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::hooks::FrameGenDot;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::changed_index::GameChangedIndex;
use super::{GameSection, GameSettingsView};
use crate::widgets::{
    HighlightChangedBtnSpec, NavStatus, highlight_changed_button, nav_button,
    nav_button_with_status, sidebar_section_label,
};

/// One labeled group of sections in the per-game settings sidebar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GameSidebarGroup {
    pub label_key: &'static str,
    pub sections: &'static [GameSection],
}

/// Ordered groups for the per-game settings sidebar, mirroring the structure
/// of global Settings. `Changed` is rendered above the first group only when
/// overrides exist (or when explicitly opened).
pub(crate) const GAME_SIDEBAR_GROUPS: &[GameSidebarGroup] = &[
    GameSidebarGroup {
        label_key: "settings.game.sidebar.run",
        sections: &[GameSection::Wine, GameSection::Launch],
    },
    GameSidebarGroup {
        label_key: "settings.game.sidebar.visuals",
        sections: &[
            GameSection::DisplayPerformance,
            GameSection::PerformanceHud,
            GameSection::OptiScaler,
            GameSection::FrameGen,
            GameSection::ShadersHdr,
        ],
    },
    GameSidebarGroup {
        label_key: "settings.game.sidebar.extras",
        sections: &[
            GameSection::Replay,
            GameSection::Mods,
            GameSection::Cheats,
            GameSection::Textures,
            GameSection::CloudSaves,
            GameSection::Artwork,
        ],
    },
    GameSidebarGroup {
        label_key: "settings.game.sidebar.system",
        sections: &[GameSection::HexPatches, GameSection::Log],
    },
];

impl GameSettingsView {
    pub(super) fn init_observers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = models(cx).library.clone();
        self._subscriptions
            .push(cx.observe_in(&library, window, |this, _, window, cx| {
                let valid = this.sections(cx);
                if !valid.contains(&this.section) {
                    let fallback = this.default_section(cx);
                    this.open(fallback, window, cx);
                    return;
                }
                let subtabs = this.active_subtabs(cx);
                if !subtabs.is_empty() {
                    let current = match this.section {
                        GameSection::Wine => this.wine_tab,
                        GameSection::DisplayPerformance => this.display_perf_tab,
                        _ => "",
                    };
                    if !subtabs.iter().any(|t| t.id == current) {
                        this.open(this.section, window, cx);
                        return;
                    }
                }
                cx.notify();
            }));
        let settings_model = models(cx).settings.clone();
        self._subscriptions
            .push(cx.observe(&settings_model, |this, _, cx| {
                this.refresh_changed_index(cx);
                cx.notify();
            }));
        self.refresh_changed_index(cx);
    }

    pub(super) fn toggle_highlight_changed(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let next = !b.settings.app().ui.highlight_changed_settings;
        b.settings
            .update_app(|s| s.ui.highlight_changed_settings = next);
        self.refresh_changed_index(cx);
        cx.notify();
    }

    pub(super) fn refresh_changed_index(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let app = models(cx).settings.read(cx).app.clone();
        self.changed_index = app.ui.highlight_changed_settings.then(|| {
            let defaults = crate::store_sandbox::game_defaults_for(&app, self.id.runner);
            let overrides = b.settings.overrides(&self.id);
            GameChangedIndex::compute(&defaults, &overrides)
        });
    }

    #[cfg(test)]
    pub(crate) fn changed_index_for_test(&self) -> Option<&GameChangedIndex> {
        self.changed_index.as_ref()
    }

    pub(super) fn render_subtabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = self.active_subtabs(cx);
        if tabs.len() < 2 {
            return None;
        }
        let (id, current) = match self.section {
            GameSection::Wine => ("game-wine-tabs", self.wine_tab),
            GameSection::DisplayPerformance => ("game-display-perf-tabs", self.display_perf_tab),
            _ => return None,
        };
        let selected = tabs.iter().position(|t| t.id == current).unwrap_or(0);
        let tab_ids: Vec<&'static str> = tabs.iter().map(|t| t.id).collect();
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
                                            format!("game-subtab-changed-dot-{tab_id}")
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
                                this.set_active_subtab(tab_id, window, cx);
                            }
                        })),
                )
                .into_any_element(),
        )
    }

    fn section_status(&self, section: GameSection, cx: &Context<Self>) -> Option<NavStatus> {
        match section {
            GameSection::OptiScaler => {
                let opti = self.form.read(cx).optiscaler_panel()?;
                if let Some(engine) = (opti.has_frame_gen_conflict)(cx) {
                    Some(NavStatus::WarningIcon(t_args(
                        "settings.optiscaler.fg_conflict",
                        &[("engine", engine.as_ref())],
                    )))
                } else if (opti.is_installed_and_enabled)(cx) {
                    Some(NavStatus::ActiveIcon(t(
                        "settings.optiscaler.status.active",
                    )))
                } else {
                    None
                }
            }
            GameSection::FrameGen => {
                let fg = self.frame_gen.as_ref()?;
                match (fg.sidebar_dot)(cx)? {
                    FrameGenDot::Active => Some(NavStatus::ActiveIcon(t(
                        "settings.optiscaler.status.active",
                    ))),
                    FrameGenDot::Warning => {
                        Some(NavStatus::WarningIcon((fg.sidebar_warning_tooltip)(cx)))
                    }
                }
            }
            _ => None,
        }
    }

    pub(super) fn render_sidebar(
        &self,
        searching: bool,
        overridden: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let applicable = self.sections(cx);
        let show_changed = (overridden > 0 || self.section == GameSection::Changed)
            && applicable.contains(&GameSection::Changed);

        let mut list = v_flex()
            .id("game-settings-nav-list")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scrollbar();

        if show_changed {
            let label = if overridden > 0 {
                t_args(
                    "settings.game.section.changed_count",
                    &[("count", &overridden.to_string())],
                )
            } else {
                t("settings.game.section.changed")
            };
            list = list.child(nav_button(
                ElementId::Name(SharedString::new_static("game-settings-nav-changed")),
                GameSection::Changed.icon(),
                label,
                !searching && self.section == GameSection::Changed,
                cx,
                cx.listener(|this, _, window, cx| this.open(GameSection::Changed, window, cx)),
            ));
        }

        let mut rendered_group = show_changed;
        for group in GAME_SIDEBAR_GROUPS {
            let items: Vec<GameSection> = group
                .sections
                .iter()
                .copied()
                .filter(|s| applicable.contains(s))
                .collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(sidebar_section_label(
                t(group.label_key),
                !rendered_group,
                cx,
            ));
            rendered_group = true;
            let mut graphics_heading = false;
            for s in items {
                if matches!(
                    s,
                    GameSection::OptiScaler | GameSection::FrameGen | GameSection::ShadersHdr
                ) {
                    if !graphics_heading {
                        graphics_heading = true;
                        list = list.child(nav_button(
                            ElementId::Name("game-graphics-group".into()),
                            if self.graphics_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            },
                            t("settings.visual.enhancements"),
                            !self.graphics_open
                                && matches!(
                                    self.section,
                                    GameSection::OptiScaler
                                        | GameSection::FrameGen
                                        | GameSection::ShadersHdr
                                ),
                            cx,
                            cx.listener(|this, _, _, cx| {
                                this.graphics_open = !this.graphics_open;
                                cx.notify()
                            }),
                        ));
                    }
                    if !self.graphics_open {
                        continue;
                    }
                }
                let status = self.section_status(s, cx);
                let changed_dot = self
                    .changed_index
                    .as_ref()
                    .is_some_and(|idx| idx.has_section(s));
                list = list.child(nav_button_with_status(
                    ElementId::Name(format!("game-settings-nav-{}", s.id()).into()),
                    s.icon(),
                    self.section_label(s, cx),
                    !searching && s == self.section,
                    (status, changed_dot),
                    cx,
                    cx.listener(move |this, _, window, cx| this.open(s, window, cx)),
                ));
            }
        }

        let hairline = irori_ui::surface::hairline_color(cx);
        let highlight_on = self.changed_index.is_some();
        let highlight_tip = if !highlight_on {
            t("settings.game.highlight_changed_tip")
        } else if overridden == 0 {
            t("settings.game.highlight_changed_none")
        } else if overridden == 1 {
            t("settings.game.highlight_changed_count_one")
        } else {
            t_args(
                "settings.game.highlight_changed_count_other",
                &[("count", &overridden.to_string())],
            )
        };
        let highlight_footer = h_flex()
            .pt_2()
            .mt_1()
            .items_center()
            .border_t_1()
            .border_color(hairline)
            .child(highlight_changed_button(
                HighlightChangedBtnSpec {
                    id: "game-settings-highlight-changed",
                    label: t("settings.nav.highlight_changed"),
                    tooltip: highlight_tip,
                    checked: highlight_on,
                    has_changes: overridden > 0,
                    count_badge: None,
                    on_click: Box::new(
                        cx.listener(|this, _, _, cx| this.toggle_highlight_changed(cx)),
                    ),
                },
                cx,
            ));
        v_flex()
            .track_focus(&self.nav_focus)
            .w(rems(15.))
            .h_full()
            .flex_shrink_0()
            .min_h_0()
            .gap_1()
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
                            .id("game-settings-search")
                            .appearance(false)
                            .aria_label(t("settings.common.search_settings"))
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
            )
            .child(list)
            .child(highlight_footer)
    }
}
