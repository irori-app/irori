//! Sidebar grouping, section metadata, and navigation rendering for
//! `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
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

#[derive(Default)]
pub(super) struct SidebarScroll {
    handle: gpui_kit::ScrollHandle,
    revealed: Option<(GameSection, usize, Pixels)>,
}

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
            GameSection::Upscaling,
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

fn graphics_child(section: GameSection) -> bool {
    matches!(
        section,
        GameSection::OptiScaler
            | GameSection::Upscaling
            | GameSection::FrameGen
            | GameSection::ShadersHdr
    )
}

impl GameSettingsView {
    pub(super) fn init_observers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subscriptions
            .push(cx.observe_window_bounds(window, |this, _, cx| {
                this.nav_scroll.revealed = None;
                cx.notify();
            }));
        self._subscriptions
            .push(cx.observe(&self.winetricks, |_, _, cx| cx.notify()));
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
                        GameSection::Upscaling => "upscalers",
                        GameSection::OptiScaler => "optiscaler",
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
            let defaults = crate::store_sandbox::game_defaults_for(&app, self.id.runner.clone());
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
            GameSection::Upscaling => ("game-upscaling-tabs", "upscalers"),
            GameSection::OptiScaler => ("game-upscaling-tabs", "optiscaler"),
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

    pub(super) fn wide_header(&self, w: &Window) -> bool {
        matches!(
            self.section,
            GameSection::Wine
                | GameSection::Changed
                | GameSection::Launch
                | GameSection::DisplayPerformance
                | GameSection::FrameGen
                | GameSection::Upscaling
                | GameSection::OptiScaler
                | GameSection::ShadersHdr
                | GameSection::PerformanceHud
        ) && irori_ui::style::visible_size(w).width >= w.rem_size() * 72.
    }
    pub(super) fn search_box(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        div().w_full().child(
            div()
                .w_full()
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
    }
    fn wine_navigation(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut list = v_flex().w_full().gap_0p5().child(sidebar_section_label(
            self.section_label(GameSection::Wine, cx),
            false,
            cx,
        ));
        for tab in self.wine_tabs(cx) {
            list = list.child(nav_button(
                ElementId::Name(format!("wine-nav-{}", tab.id).into()),
                tab.icon,
                t(tab.label_key),
                self.wine_tab == tab.id,
                cx,
                cx.listener(move |this, _, w, cx| this.set_active_subtab(tab.id, w, cx)),
            ));
        }
        list
    }

    pub(crate) fn origin_label(&self) -> gpui_kit::SharedString {
        if self.id.runner == irori_core::Runner::Sideload {
            t("settings.game.manual_origin")
        } else {
            irori_ui::i18n::runner_name(&self.id.runner)
        }
    }
    pub(super) fn render_sidebar(
        &mut self,
        searching: bool,
        overridden: usize,
        wide_header: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let applicable = self.sections(cx);
        let show_changed = (overridden > 0 || self.section == GameSection::Changed)
            && applicable.contains(&GameSection::Changed);

        let mut rows = Vec::new();
        let mut target = None;
        if show_changed {
            if self.section == GameSection::Changed {
                target = Some(rows.len());
            }
            rows.push(
                self.changed_button(searching, overridden, cx)
                    .into_any_element(),
            );
        }
        let combined = self.combined_upscaling(cx);
        let mut rendered_group = show_changed;
        for group in GAME_SIDEBAR_GROUPS {
            let items: Vec<GameSection> = group
                .sections
                .iter()
                .copied()
                .filter(|s| applicable.contains(s) && !(combined && *s == GameSection::OptiScaler))
                .collect();
            if items.is_empty() {
                continue;
            }
            rows.push(
                sidebar_section_label(t(group.label_key), !rendered_group, cx).into_any_element(),
            );
            rendered_group = true;
            let mut graphics_heading = false;
            for s in items {
                if graphics_child(s) {
                    if !graphics_heading {
                        graphics_heading = true;
                        let collapsed = !self.graphics_open && graphics_child(self.section);
                        if collapsed {
                            target = Some(rows.len());
                        }
                        rows.push(
                            nav_button(
                                ElementId::Name("game-graphics-group".into()),
                                if self.graphics_open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                t("settings.visual.enhancements"),
                                collapsed,
                                cx,
                                cx.listener(|this, _, _, cx| {
                                    this.graphics_open = !this.graphics_open;
                                    cx.notify()
                                }),
                            )
                            .into_any_element(),
                        );
                    }
                    if !self.graphics_open {
                        continue;
                    }
                }
                let parent = combined && s == GameSection::Upscaling;
                let selected =
                    s == self.section || (parent && self.section == GameSection::OptiScaler);
                if selected {
                    target = Some(rows.len());
                }
                if s == GameSection::Wine && selected && !searching {
                    rows.push(self.wine_navigation(cx).into_any_element());
                    continue;
                }
                let status =
                    self.section_status(if parent { GameSection::OptiScaler } else { s }, cx);
                let changed_dot = self.changed_index.as_ref().is_some_and(|idx| {
                    idx.has_section(s) || (parent && idx.has_section(GameSection::OptiScaler))
                });
                rows.push(
                    nav_button_with_status(
                        ElementId::Name(format!("game-settings-nav-{}", s.id()).into()),
                        s.icon(),
                        self.section_label(s, cx),
                        !searching && selected,
                        (status, changed_dot),
                        cx,
                        cx.listener(move |this, _, window, cx| this.open(s, window, cx)),
                    )
                    .debug_selector(move || format!("game-settings-row-{}", s.id()))
                    .into_any_element(),
                );
            }
        }

        let list = self.nav_viewport(rows, target.filter(|_| !searching), window, cx);
        let hairline = irori_ui::surface::hairline_color(cx);
        let highlight_tip = self.highlight_tip(overridden);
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
                    checked: self.changed_index.is_some(),
                    has_changes: overridden > 0,
                    count_badge: None,
                    on_click: Box::new(
                        cx.listener(|this, _, _, cx| this.toggle_highlight_changed(cx)),
                    ),
                },
                cx,
            ));
        v_flex()
            .relative()
            .debug_selector(|| "game-settings-sidebar".into())
            .track_focus(&self.nav_focus)
            .w(rems(17.5))
            .max_w(gpui_kit::relative(0.36))
            .h_full()
            .flex_shrink_0()
            .min_h_0()
            .gap_1()
            .p_3()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(hairline)
            .when(!wide_header, |col| col.child(self.search_box(cx)))
            .when(wide_header, |col| {
                let art = backend(cx)
                    .game(&self.id)
                    .and_then(|g| g.hero_art().map(str::to_owned));
                col.child(
                    v_flex()
                        .w_full()
                        .h(rems(7.))
                        .flex_shrink_0()
                        .mb_3()
                        .relative()
                        .rounded_xl()
                        .overflow_hidden()
                        .border_1()
                        .border_color(hairline)
                        .justify_end()
                        .bg(cx.theme().background)
                        .when(!irori_ui::theme::reduce_transparency(cx), |v| {
                            v.child(
                                super::ArtBackdrop::new(art)
                                    .strength(0.95)
                                    .dim(0.22)
                                    .image_cache(&self.image_cache),
                            )
                        })
                        .child(
                            v_flex()
                                .relative()
                                .gap_1()
                                .p_3()
                                .bg(cx.theme().background.opacity(0.72))
                                .child(div().truncate().font_semibold().child(self.title(cx)))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .text_xs()
                                        .child(
                                            irori_ui::components::runner_icon(
                                                &self.id.runner,
                                                IconName::Gamepad2,
                                            )
                                            .small(),
                                        )
                                        .child(self.origin_label()),
                                ),
                        ),
                )
            })
            .child(list)
            .child(highlight_footer)
            .child(irori_ui::focus_zones::track_zone_bounds(
                irori_ui::focus_zones::ZoneSlot::SubNav,
            ))
    }
}

impl GameSettingsView {
    fn nav_viewport(
        &mut self,
        rows: Vec<AnyElement>,
        target: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Reveal after GPUI has measured the new viewport, then leave the
        // scroll position alone until the section, row or layout changes.
        let next = target.map(|i| (self.section, i, window.rem_size()));
        if self.nav_scroll.revealed != next {
            self.nav_scroll.revealed = next;
            if let Some(index) = target {
                cx.defer_in(window, move |this, _, cx| {
                    if this.nav_scroll.revealed == next {
                        this.nav_scroll.handle.scroll_to_item(index);
                        cx.notify();
                    }
                });
            }
        }
        let list = v_flex()
            .id("game-settings-nav-list")
            .debug_selector(|| "game-settings-nav-list".into())
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll.handle)
            .children(rows);
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.nav_scroll.handle)
    }

    fn highlight_tip(&self, overridden: usize) -> gpui_kit::SharedString {
        let highlight_on = self.changed_index.is_some();
        if !highlight_on {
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
        }
    }

    fn changed_button(
        &self,
        searching: bool,
        overridden: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let label = if overridden > 0 {
            t_args(
                "settings.game.section.changed_count",
                &[("count", &overridden.to_string())],
            )
        } else {
            t("settings.game.section.changed")
        };
        nav_button(
            ElementId::Name(SharedString::new_static("game-settings-nav-changed")),
            GameSection::Changed.icon(),
            label,
            !searching && self.section == GameSection::Changed,
            cx,
            cx.listener(|this, _, window, cx| this.open(GameSection::Changed, window, cx)),
        )
    }
}
