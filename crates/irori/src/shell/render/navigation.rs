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
impl Layout {
    pub(super) fn custom_search(self) -> bool {
        self.title.contains(NavLink::Search)
    }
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
    pub(super) fn title_extras(
        &self,
        layout: Layout,
        cx: &Context<Self>,
    ) -> crate::title_bar::Extras {
        use irori_ui::pack_theme::scenes::TitleZone;
        let mut extras = crate::title_bar::Extras {
            media: Some(self.media_pill.clone().into_any_element()),
            ..Default::default()
        };
        for zone in TitleZone::ALL {
            let buttons = match zone {
                TitleZone::Left => &mut extras.left,
                TitleZone::Center => &mut extras.center,
                TitleZone::Right => &mut extras.right,
            };
            for link in layout.title.in_zone(zone).filter(|&l| available(l)) {
                if link == NavLink::Search {
                    extras.has_search = true;
                    buttons.push(crate::title_bar::search_icon(
                        cx.listener(|this, _, w, cx| this.palette.open(w, cx)),
                        cx,
                    ));
                } else if let Some(dest) = self.destination(link, layout, cx) {
                    buttons.push(crate::title_bar::destination(dest, cx));
                }
            }
        }
        extras
    }
    pub(super) fn destination(
        &self,
        link: NavLink,
        layout: Layout,
        cx: &App,
    ) -> Option<sidebar::NavItem> {
        let (label, icon) = irori_ui_dialogs::authoring::navigation_link(link);
        let (id, route) = match link {
            NavLink::Library => ("nav-library", Route::Library),
            NavLink::Downloads => ("nav-downloads", Route::Downloads),
            NavLink::Stores => ("nav-stores", Route::Stores),
            NavLink::Stats => ("nav-stats", Route::Stats),
            NavLink::Settings => ("nav-settings", Route::Settings("general".into())),
            NavLink::Search => return None,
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
        Some(sidebar::NavItem {
            id,
            label: t(label),
            icon,
            route,
            active,
            suffix,
        })
    }
}
pub(super) fn available(link: NavLink) -> bool {
    cfg!(feature = "feature-stats") || link != NavLink::Stats
}
