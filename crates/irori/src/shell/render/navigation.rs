//! Navigation sizing and transitions for the desktop shell.
use super::*;
#[derive(Default, Clone, Copy)]
pub(super) struct Layout {
    pub motion: bool,
    pub nav_gap: f32,
    pub show_recent: bool,
    pub title: TitleLinks,
    active: Option<&'static str>,
}
pub(super) fn navigation_layout(window: &Window, cx: &mut App) -> Layout {
    use irori_ui::pack_theme::{scene, scenes::Kind};
    let requested = scene::desktop("desktop.navigation", cx);
    let motion = requested.is_some_and(|(s, p)| p.motion && s.motion.is_some());
    let links = requested.and_then(|(s, p)| s.native_style(p, Kind::Links, scene::facts(window)));
    let nav_gap = irori_ui::pack_theme::scenes::Rail::NAVIGATION
        .spacing(
            requested.and_then(|(s, p)| s.native_gap(p, scene::facts(window))),
            links.and_then(|s| s.inset),
        )
        .gap;
    let show_recent = requested.is_none_or(|(s, p)| {
        !p.layout
            || s.root.is_none()
            || s.native_style(p, Kind::Shortcuts, scene::facts(window))
                .is_some()
    });
    let section = navigator(cx).read(cx).current().section();
    let active = (sidebar::active_addon_page(cx).is_none()
        && (section != "library" || !irori_library::any_sidebar_pin_active(cx)))
    .then_some(section);
    Layout {
        motion,
        nav_gap,
        show_recent,
        title: links.and_then(|s| s.title_links).unwrap_or_default(),
        active,
    }
}

pub(super) fn nav_effect(
    row: AnyElement,
    cue: irori_ui::motion::RowCue,
    window: &Window,
    cx: &App,
) -> (AnyElement, bool) {
    use irori_ui::{
        motion::RowCue,
        pack_theme::{
            scene,
            scenes::{Kind, motion::Event},
        },
    };
    let (event, key) = match cue {
        RowCue::Enter => (Event::Page, "nav-page"),
        RowCue::Move => (Event::Move, "nav-move"),
        RowCue::Select => (Event::Select, "nav-select"),
    };
    let effect = scene::effect("desktop.navigation", Kind::Links, event, window, cx);
    (
        scene::animate(row, key, effect, cx.theme().primary, true),
        effect.is_some(),
    )
}

use irori_ui::pack_theme::scenes::{NavLink, TitleLinks};

impl AppShell {
    pub(super) fn destination(&self, link: NavLink, layout: Layout, cx: &App) -> sidebar::NavItem {
        let (id, label, icon, route) = match link {
            NavLink::Library => (
                "nav-library",
                "shell.nav.library",
                IconName::LibraryBig,
                Route::Library,
            ),
            NavLink::Downloads => (
                "nav-downloads",
                "shell.nav.downloads",
                IconName::Download,
                Route::Downloads,
            ),
            NavLink::Stores => (
                "nav-stores",
                "shell.nav.stores",
                IconName::Store,
                Route::Stores,
            ),
            NavLink::Stats => (
                "nav-stats",
                "shell.nav.stats",
                IconName::ChartColumn,
                Route::Stats,
            ),
            NavLink::Settings => (
                "nav-settings",
                "shell.nav.settings",
                IconName::Settings,
                Route::Settings("general".into()),
            ),
        };
        let active = layout.active == Some(route.section());
        let suffix = match link {
            NavLink::Downloads if Self::counts(cx) != (0, 0) => {
                Some(self.downloads_badge.clone().into_any_element())
            }
            NavLink::Stores if models(cx).accounts.read(cx).any_expired() => Some(
                div()
                    .flex_none()
                    .size_2()
                    .rounded_full()
                    .bg(cx.theme().warning)
                    .into_any_element(),
            ),
            _ => None,
        };
        sidebar::NavItem {
            id,
            label: t(label),
            icon,
            route,
            active,
            suffix,
        }
    }
}
pub(super) fn available(link: NavLink) -> bool {
    cfg!(feature = "feature-stats") || link != NavLink::Stats
}
