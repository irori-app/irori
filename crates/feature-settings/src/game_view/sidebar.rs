//! Sidebar grouping, section metadata, and navigation rendering for
//! `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, v_flex};
use gpui_kit::{
    Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::{GameSection, GameSettingsView};
use crate::frame_gen::FrameGenDot;
use crate::widgets::{nav_button, nav_button_with_dot, sidebar_section_label};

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
            GameSection::HexPatches,
            GameSection::CloudSaves,
            GameSection::Artwork,
        ],
    },
    GameSidebarGroup {
        label_key: "settings.game.sidebar.system",
        sections: &[GameSection::Log],
    },
];

impl GameSettingsView {
    fn section_status_dot(&self, section: GameSection, cx: &Context<Self>) -> Option<Hsla> {
        let theme = cx.theme();
        match section {
            GameSection::OptiScaler => {
                let opti = self.form.read(cx).optiscaler_panel()?;
                let panel = opti.read(cx);
                if panel.has_frame_gen_conflict(cx).is_some() {
                    Some(theme.warning)
                } else if panel.is_installed_and_enabled() {
                    Some(theme.success)
                } else {
                    None
                }
            }
            GameSection::FrameGen => {
                let fg = self.frame_gen.as_ref()?;
                match fg.read(cx).sidebar_dot(cx)? {
                    FrameGenDot::Active => Some(theme.success),
                    FrameGenDot::Warning => Some(theme.warning),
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
            for s in items {
                let dot = self.section_status_dot(s, cx);
                list = list.child(nav_button_with_dot(
                    ElementId::Name(format!("game-settings-nav-{}", s.id()).into()),
                    s.icon(),
                    self.section_label(s, cx),
                    !searching && s == self.section,
                    dot,
                    cx,
                    cx.listener(move |this, _, window, cx| this.open(s, window, cx)),
                ));
            }
        }

        let steam_card = self.render_sidebar_steam_card(cx);
        let hairline = irori_ui::surface::hairline_color(cx);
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
            .children(steam_card)
    }
}
