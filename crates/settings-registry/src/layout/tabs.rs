//! Declarative sidebar groups and horizontal sub-tab catalogs for Settings
//! and Game Settings.

use gpui_kit::assets::IconName;

use crate::FieldSection;
use crate::sections::SettingsSection;

use super::subtab_of;

/// One labeled group of sections in the settings sidebar.
#[derive(Debug, Clone, Copy)]
pub struct SidebarGroup {
    pub label_key: &'static str,
    pub sections: &'static [SettingsSection],
}

/// Sidebar sections grouped for quick scanning without changing route IDs.
pub const SIDEBAR_GROUPS: &[SidebarGroup] = &[
    SidebarGroup {
        label_key: "settings.sidebar.preferences",
        sections: &[
            SettingsSection::General,
            SettingsSection::Appearance,
            SettingsSection::Controller,
            SettingsSection::GameDefaults,
            SettingsSection::PerformanceHud,
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.setup",
        sections: &[
            SettingsSection::WineManager,
            SettingsSection::Emulators,
            SettingsSection::Addons,
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.data",
        sections: &[
            SettingsSection::Media,
            SettingsSection::Storage,
            SettingsSection::Backup,
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.system",
        sections: &[SettingsSection::Logs, SettingsSection::About],
    },
];

/// One horizontal sub-tab inside a settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubTab {
    pub id: &'static str,
    pub label_key: &'static str,
    pub icon: IconName,
}

pub const fn tab(id: &'static str, label_key: &'static str, icon: IconName) -> SubTab {
    SubTab {
        id,
        label_key,
        icon,
    }
}

/// Sub-tabs of Settings -> General.
pub const GENERAL_TABS: &[SubTab] = &[
    tab("app", "settings.page.general", IconName::AppWindow),
    tab(
        "library",
        "settings.subtab.general.library",
        IconName::LibraryBig,
    ),
    tab(
        "big-picture",
        "settings.group.big_picture",
        IconName::Monitor,
    ),
    tab(
        "downloads",
        "settings.subtab.general.downloads",
        IconName::Download,
    ),
    tab(
        "integrations",
        "settings.subtab.general.integrations",
        IconName::Puzzle,
    ),
];

/// Sub-tabs of Settings -> Controller.
pub const CONTROLLER_TABS: &[SubTab] = &[
    tab(
        "overview",
        "settings.subtab.controller.overview",
        IconName::Gamepad2,
    ),
    tab(
        "in-game-remaps",
        "settings.subtab.controller.in_game_remaps",
        IconName::SlidersHorizontal,
    ),
    tab("test", "settings.subtab.controller.test", IconName::Gauge),
];

/// Sub-tabs of Settings -> Game defaults (mirrors revamped Game Settings).
pub const DEFAULTS_TABS: &[SubTab] = &[
    tab("wine", "settings.subtab.defaults.wine", IconName::Wine),
    tab(
        "launch",
        "settings.subtab.defaults.launch",
        IconName::Rocket,
    ),
    tab(
        "performance",
        "settings.subtab.defaults.performance",
        IconName::Gauge,
    ),
    tab(
        "gamescope",
        "settings.game.section.gamescope",
        IconName::Monitor,
    ),
    tab("replay", "settings.game.section.clips", IconName::Video),
];

/// Horizontal sub-tabs inside Game Settings -> Compatibility.
pub const GAME_WINE_TABS: &[SubTab] = &[
    tab(
        "compatibility",
        "settings.compat.environment",
        IconName::Layers,
    ),
    tab("tools", "settings.compat.components", IconName::Package),
    tab(
        "prefix-backups",
        "settings.compat.backups",
        IconName::RotateCcw,
    ),
];

/// Horizontal sub-tabs inside Game Settings -> Display & Performance.
pub const GAME_DISPLAY_PERF_TABS: &[SubTab] = &[
    tab(
        "display-gpu",
        "settings.game.section.display_gpu",
        IconName::Gauge,
    ),
    tab(
        "gamescope",
        "settings.game.section.gamescope",
        IconName::Monitor,
    ),
];

/// Sub-tabs of Settings -> Saves & backup.
pub const BACKUP_TABS: &[SubTab] = &[
    tab("saves", "settings.subtab.backup.saves", IconName::Save),
    tab(
        "library",
        "settings.subtab.backup.library",
        IconName::ArchiveRestore,
    ),
    tab("sync", "settings.subtab.backup.sync", IconName::RefreshCw),
];

/// Map a Game defaults sub-tab ID to its [`FieldSection`] list.
pub fn defaults_sections_for_tab(tab: &str) -> &'static [FieldSection] {
    match tab {
        "wine" => &[FieldSection::Wine],
        "performance" => &[FieldSection::Gpu, FieldSection::Performance],
        "gamescope" | "replay" => &[FieldSection::Performance],
        "launch" => &[FieldSection::Launch],
        _ => &[FieldSection::Wine],
    }
}

/// Sub-tabs of `Settings -> Game defaults` that have at least one supported
/// shared field on the current host.
pub fn supported_defaults_tabs() -> Vec<SubTab> {
    DEFAULTS_TABS
        .iter()
        .copied()
        .filter(|tab| {
            // On Windows, RTSS frame limiting lives inside `FPS overlay` and
            // Windows GPU preference lives inside `Launch`.
            if cfg!(windows) && tab.id == "performance" {
                return false;
            }
            let sections = defaults_sections_for_tab(tab.id);
            crate::FIELDS.iter().any(|f| {
                sections.contains(&f.section)
                    && f.scope == crate::Scope::Shared
                    && f.supported_on_host()
                    && subtab_of(f) == Some(tab.id)
            })
        })
        .collect()
}

/// Keep the preference root and system recovery fixed. Optional setup and
/// data groups may swap order; no individual setting is supplied by the pack.
pub fn navigation(
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> impl Iterator<Item = (usize, &'static SidebarGroup, Vec<SettingsSection>)> + use<> {
    use irori_ui::pack_theme::{
        scene,
        scenes::{Kind, Rail},
    };
    let align = scene::desktop("desktop.settings", cx)
        .and_then(|(s, p)| s.native_style(p, Kind::Groups, scene::facts(window)))
        .and_then(|s| s.align);
    let mut groups: Vec<_> = SIDEBAR_GROUPS.iter().collect();
    Rail::SETTINGS.order_groups(&mut groups, align);
    groups.into_iter().enumerate().filter_map(|(i, g)| {
        let items: Vec<_> = g
            .sections
            .iter()
            .copied()
            .filter(|s| s.supported_on_host())
            .collect();
        (!items.is_empty()).then_some((i, g, items))
    })
}

pub fn navigation_width(window: &gpui_kit::Window, cx: &gpui_kit::App) -> f32 {
    use irori_ui::pack_theme::{scene, scenes::Kind};
    let rail = irori_ui::pack_theme::scenes::Rail::SETTINGS;
    scene::desktop("desktop.settings", cx)
        .and_then(|(s, p)| {
            let facts = scene::facts(window);
            let style = s.native_style(p, Kind::Groups, facts)?;
            Some(rail.width(style, facts.usable_rem))
        })
        .unwrap_or(rail.default)
}

/// Keep one direct child per section for the scroll-to-selection contract.
pub fn navigation_list(
    mut rows: Vec<gpui_kit::AnyElement>,
    target: Option<usize>,
    scroll: &gpui_kit::ScrollHandle,
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> gpui_kit::AnyElement {
    use gpui_kit::component::{ActiveTheme as _, v_flex};
    use gpui_kit::{
        InteractiveElement as _, IntoElement as _, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _, div, rems,
    };
    use irori_ui::pack_theme::{
        scene,
        scenes::{Kind, motion::Event},
    };
    let rail = irori_ui::pack_theme::scenes::Rail::SETTINGS;
    let request = scene::desktop("desktop.settings", cx);
    let gap = request
        .and_then(|(s, p)| {
            let facts = scene::facts(window);
            let owner = s.native_style(p, Kind::Groups, facts)?;
            Some(rail.spacing(s.native_gap(p, facts), owner.inset).gap)
        })
        .unwrap_or(rail.gap.default);
    if target.is_some() && request.is_some_and(|(s, p)| p.motion && s.motion.is_some()) {
        for (index, item) in rows.iter_mut().enumerate() {
            let row = std::mem::replace(item, div().into_any_element());
            *item = irori_ui::motion::RowFeedback {
                id: format!("settings-row-feedback-{index}").into(),
                selected: target == Some(index),
                content: row,
                paint: |row, cue, window, cx| {
                    use irori_ui::motion::RowCue;
                    let (event, key) = match cue {
                        // The shell already plays Settings page entry.
                        RowCue::Enter => return (row, false),
                        RowCue::Move => (Event::Move, "settings-move"),
                        RowCue::Select => (Event::Select, "settings-select"),
                    };
                    let effect = scene::effect("desktop.settings", Kind::Groups, event, window, cx);
                    (
                        scene::animate(row, key, effect, cx.theme().primary, true),
                        effect.is_some(),
                    )
                },
            }
            .into_any_element();
        }
    }
    v_flex()
        .id("settings-nav-list")
        .flex_1()
        .min_h_0()
        .gap(rems(gap))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(rows)
        .into_any_element()
}
