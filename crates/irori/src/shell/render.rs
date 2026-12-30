//! Rendering for [`AppShell`]: title bar, sidebar rail, keyboard/mouse route
//! bindings, and routed content pane.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, AnyView, App, Context, Decorations, Hsla, InteractiveElement,
    IntoElement, MouseButton, NavigationDirection, ParentElement as _, PathBuilder, Rems, Render,
    SharedString, SpringAnimation, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, point, px, rems,
};
use irori_ui::focus_zones::{self, ZoneSlot};
use irori_ui::glass;
use irori_ui::i18n::t;
use irori_ui::models::models;
use irori_ui::nav::{self, Route, navigator};

use super::{AppShell, PAGE_RISE_PX, page_transition_key};
use crate::actions::*;
use crate::sidebar;

/// Fills the concave top-left spandrel outside the rounded main content pane
/// with the chrome surface color so translucent window backdrops (such as
/// Windows 11 Mica) never leak through the corner triangle between the title
/// bar, sidebar, and rounded page curve.
fn content_corner_spandrel(radius: Rems, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let r = bounds.size.width.min(bounds.size.height);
            if r <= px(0.) {
                return;
            }
            let r_ext = r + px(0.5);
            let k = r * 0.552_284_8;
            let mut pb = PathBuilder::fill();
            pb.move_to(point(ox, oy));
            pb.line_to(point(ox + r_ext, oy));
            pb.cubic_bezier_to(
                point(ox, oy + r_ext),
                point(ox + r_ext - k, oy),
                point(ox, oy + r_ext - k),
            );
            pb.close();
            if let Ok(path) = pb.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size(radius)
    .into_any_element()
}

/// Bind hardware mouse back/forward buttons to window navigation history.
pub(super) fn bind_mouse_navigation<E: InteractiveElement>(el: E, enabled: bool) -> E {
    if !enabled {
        return el;
    }
    el.on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Back),
        |_, _, cx| {
            nav::go_back(cx);
            cx.stop_propagation();
        },
    )
    .on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Forward),
        |_, _, cx| {
            nav::go_forward(cx);
            cx.stop_propagation();
        },
    )
}

/// Run `f` only when the shell is not on the first-run Onboarding route.
fn when_not_onboarding(cx: &mut App, f: impl FnOnce(&mut App)) {
    if *navigator(cx).read(cx).current() != Route::Onboarding {
        f(cx);
    }
}

fn on_nav_action<A: gpui_kit::Action>(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    route: Route,
    cx: &Context<AppShell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    el.on_action(cx.listener(move |_, _: &A, _, cx| {
        when_not_onboarding(cx, |cx| {
            sidebar::clear_active_addon_page(cx);
            nav::navigate(route.clone(), cx);
        });
    }))
}

mod dashboard;
impl AppShell {
    fn render_title_bar(
        &self,
        show_sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chrome_bg = glass::chrome(cx.theme().title_bar, cx);
        let collapsed = self.sidebar_collapsed_now(window, cx);
        let is_client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });
        let desktop = crate::title_bar::desktop_layout(cx, is_client_decorated);
        let left_buttons = desktop
            .as_ref()
            .map(|layout| crate::title_bar::shown(&layout.left, window.window_controls()).len())
            .unwrap_or(0);
        let rem_px = f32::from(window.rem_size());
        let left_inset_px = crate::title_bar::title_bar_left_inset_px(
            cfg!(target_os = "macos"),
            window.is_fullscreen(),
            desktop.is_none(),
            left_buttons,
            rem_px,
        );
        let rail = crate::title_bar::RailConfig {
            show: show_sidebar,
            collapsed,
            left_inset_px,
        };
        let on_toggle_sidebar = cx.listener(|this, _, window, cx| {
            this.toggle_sidebar(window, cx);
        });
        let open_palette = cx.listener(|this, _, window, cx| {
            this.palette.open(window, cx);
        });
        let onboarding = *navigator(cx).read(cx).current() == Route::Onboarding;
        let content = crate::title_bar::content(
            window,
            cx,
            rail,
            on_toggle_sidebar,
            open_palette,
            Some(self.media_pill.clone().into_any_element()),
            self.downloads_pill.clone().into_any_element(),
        );
        if let Some(layout) = desktop {
            return crate::title_bar::DesktopTitleBar::new(layout, content)
                .flat(chrome_bg)
                .divider(!onboarding)
                .into_any_element();
        }
        let show_right_divider = !onboarding
            && crate::title_bar::has_kit_right_controls(
                cfg!(target_os = "macos"),
                cfg!(target_os = "linux"),
                is_client_decorated,
            );
        let mut title_bar = TitleBar::new()
            .h(rems(crate::title_bar::BAR_HEIGHT_REM))
            .min_h(gpui_kit::component::TITLE_BAR_HEIGHT)
            .bg(chrome_bg);
        if !cfg!(target_os = "macos") || window.is_fullscreen() {
            title_bar = title_bar.pl_0();
        }
        title_bar
            .child(content)
            .when(show_right_divider, |bar| {
                bar.child(crate::title_bar::vertical_divider(cx))
            })
            .into_any_element()
    }

    fn render_sidebar(
        &self,
        horizontal: bool,
        addon_pages: &[irori_ui::hooks::AddonSidebarEntry],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_addon = sidebar::active_addon_page(cx);
        let section = navigator(cx).read(cx).current().section();
        let no_addon = active_addon.is_none();
        let pinned_library_active =
            no_addon && section == "library" && irori_library::any_sidebar_pin_active(cx);
        let (downloads, updates) = Self::counts(cx);
        let collapsed = self.sidebar_collapsed_now(window, cx);
        let (motion, nav_gap, show_recent) = navigation_layout(window, cx);
        self.update_nav_density(collapsed, cx);
        let target_width_px = f32::from(window.rem_size())
            * if collapsed {
                sidebar::COLLAPSED_REM
            } else {
                sidebar::expanded_width(window, cx)
            };
        let accounts_expired = models(cx).accounts.read(cx).any_expired();
        let extras = Self::extra_widgets(horizontal, collapsed, window, cx);
        let theme = cx.theme();
        let item = |id, label, icon, active, route, suffix, cx: &App| {
            let row = sidebar::nav_item(
                sidebar::NavItem {
                    id,
                    label,
                    icon,
                    route,
                    active,
                    suffix,
                },
                collapsed,
                cx,
            );
            if motion {
                irori_ui::motion::RowFeedback {
                    id: format!("nav-highlight-{id}").into(),
                    selected: active,
                    content: row,
                    paint: nav_effect,
                }
                .into_any_element()
            } else {
                row
            }
        };
        // Active download percent, else queue count, else pending updates count.
        let download_count =
            (downloads > 0 || updates > 0).then(|| self.downloads_badge.clone().into_any_element());
        let stores_dot = accounts_expired.then(|| {
            div()
                .flex_none()
                .size_2()
                .rounded_full()
                .bg(theme.warning)
                .into_any_element()
        });

        let top_items = [
            (
                "nav-library",
                t("shell.nav.library"),
                IconName::LibraryBig,
                no_addon && section == "library" && !pinned_library_active,
                Route::Library,
                None,
            ),
            (
                "nav-downloads",
                t("shell.nav.downloads"),
                IconName::Download,
                no_addon && section == "downloads",
                Route::Downloads,
                download_count,
            ),
            (
                "nav-stores",
                t("shell.nav.stores"),
                IconName::Store,
                no_addon && section == "stores",
                Route::Stores,
                stores_dot,
            ),
            #[cfg(feature = "feature-stats")]
            (
                "nav-stats",
                t("shell.nav.stats"),
                IconName::ChartColumn,
                no_addon && section == "stats",
                Route::Stats,
                None,
            ),
        ];
        let addon_rows: Vec<AnyElement> = addon_pages
            .iter()
            .map(|entry| {
                let active = active_addon.as_deref() == Some(entry.ext_id.as_str());
                sidebar::addon_nav_item(entry, active, collapsed, cx)
            })
            .collect();

        if horizontal {
            let rows = top_items
                .into_iter()
                .map(|(id, label, icon, active, route, suffix)| {
                    item(id, label, icon, active, route, suffix, cx)
                })
                .chain(addon_rows);
            let settings = item(
                "nav-settings",
                t("shell.nav.settings"),
                IconName::Settings,
                no_addon && section == "settings",
                Route::Settings("general".into()),
                None,
                cx,
            );
            return self.horizontal_nav(collapsed, rows, settings, cx);
        }
        v_flex()
            .id("main-sidebar")
            .debug_selector(|| "main-sidebar".into())
            .group("main-sidebar")
            .track_focus(&self.sidebar_focus)
            .relative()
            .h_full()
            .overflow_hidden()
            .flex_shrink_0()
            .px_2p5()
            .py_3()
            .gap(rems(nav_gap))
            .bg(glass::chrome(theme.sidebar, cx))
            .can_drop(sidebar::can_drop_to_pin)
            .on_drop(sidebar::on_drop_tab_to_pin)
            .on_drop(sidebar::on_drop_game_to_pin)
            .children(
                top_items
                    .into_iter()
                    .map(|(id, label, icon, active, route, suffix)| {
                        item(id, label, icon, active, route, suffix, cx)
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("sidebar-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .when(!addon_rows.is_empty(), |d| {
                                d.when(collapsed, |d| d.child(sidebar::collapsed_divider(cx)))
                                    .child(v_flex().w_full().gap_1().children(addon_rows))
                            })
                            .children(extras)
                            .child(self.saved_views.clone())
                            .child(
                                v_flex()
                                    .relative()
                                    .flex_1()
                                    .min_h(rems(3.5))
                                    .when(show_recent, |d| d.child(self.recent.clone()))
                                    .child(sidebar::drop_game_overlay(collapsed, cx)),
                            ),
                    )
                    .child(sidebar::drop_tab_overlay(collapsed, cx)),
            )
            .child(self.getting_started_badge.clone())
            .child(item(
                "nav-settings",
                t("shell.nav.settings"),
                IconName::Settings,
                no_addon && section == "settings",
                Route::Settings("general".into()),
                None,
                cx,
            ))
            .child(sidebar::footer(collapsed, cx))
            .child(irori_ui::tour::mark(irori_ui::tour::anchors::SIDEBAR))
            .child(focus_zones::track_zone_bounds(ZoneSlot::Sidebar))
            .with_spring(
                "sidebar-width-spring",
                SpringAnimation::new(sidebar::WIDTH_SPRING)
                    .to(target_width_px)
                    .with_epsilon(0.25),
                |el, w| el.w(px(w)),
            )
            .into_any_element()
    }

    fn update_nav_density(&self, collapsed: bool, cx: &mut Context<Self>) {
        let has_pinned_views = !self.saved_views.read(cx).is_empty();
        self.saved_views
            .update(cx, |v, _| v.set_collapsed(collapsed));
        self.recent
            .update(cx, |r, _| r.set_layout(collapsed, has_pinned_views));
        self.getting_started_badge
            .update(cx, |b, _| b.set_collapsed(collapsed));
    }
    fn horizontal_nav(
        &self,
        collapsed: bool,
        items: impl Iterator<Item = AnyElement>,
        settings: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let search = (!collapsed)
            .then(|| Self::search_at(irori_core::settings::widgets::Trigger::Sidebar, cx))
            .flatten();
        let shell = h_flex()
            .id("main-sidebar")
            .debug_selector(|| "main-sidebar".into())
            .track_focus(&self.sidebar_focus)
            .w_full()
            .h(rems(3.25))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .items_center()
            .bg(glass::chrome(cx.theme().sidebar, cx));
        let cell = |child: AnyElement| {
            div()
                .flex_shrink_0()
                .w(rems(if collapsed { 3. } else { 10. }))
                .child(child)
        };
        shell
            .child(
                h_flex()
                    .id("horizontal-links")
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .items_center()
                    .overflow_x_scroll()
                    .children(items.map(cell)),
            )
            .children(search.map(|pill| div().w(rems(13.)).child(pill)))
            .child(
                div()
                    .flex_shrink_0()
                    .w(rems(if collapsed { 3. } else { 12. }))
                    .child(settings),
            )
            .child(
                div()
                    .w(rems(3.))
                    .flex_shrink_0()
                    .relative()
                    .child(sidebar::big_picture_button(true, cx))
                    .child(irori_ui::tour::mark(irori_ui::tour::anchors::BIG_PICTURE)),
            )
            .child(irori_ui::tour::mark(irori_ui::tour::anchors::SIDEBAR))
            .child(focus_zones::track_zone_bounds(ZoneSlot::Sidebar))
            .into_any_element()
    }
    fn addon_navigation(show_sidebar: bool, cx: &App) -> Vec<irori_ui::hooks::AddonSidebarEntry> {
        if show_sidebar || sidebar::active_addon_page(cx).is_some() {
            irori_ui::hooks::addons::sidebar_pages(cx)
                .into_iter()
                .take(sidebar::MAX_ADDON_SIDEBAR_PAGES)
                .collect()
        } else {
            Vec::new()
        }
    }
    fn resolve_content(
        &mut self,
        route: &Route,
        addon_pages: &[irori_ui::hooks::AddonSidebarEntry],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (SharedString, AnyView) {
        if let Some(ext_id) = sidebar::active_addon_page(cx) {
            if let Some(entry) = addon_pages.iter().find(|e| e.ext_id == ext_id) {
                let view = self.pages.addon_view(entry, window, cx);
                return (format!("page:addon:{ext_id}").into(), view);
            }
            #[cfg(feature = "feature-extensions")]
            if irori_extensions_ui::slot_host::is_sidebar_page_loading(cx) {
                use gpui_kit::AppContext as _;
                irori_extensions_ui::slot_host::ensure_sidebar_pages(cx);
                let view = self
                    .pages
                    .current_addon_view(&ext_id)
                    .unwrap_or_else(|| cx.new(|_| gpui_kit::Empty).into());
                return (format!("page:addon:{ext_id}").into(), view);
            }
            sidebar::clear_active_addon_page(cx);
            self.pages.clear_addon_view();
        }
        (
            page_transition_key(route),
            self.pages.view(route, window, cx),
        )
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_library(window, cx);
        let route = navigator(cx).read(cx).current().clone();
        let onboarding = matches!(route, Route::Onboarding);
        let fullscreen_mode = matches!(route, Route::BigPicture);
        let show_sidebar = !matches!(
            route,
            Route::BigPicture | Route::Onboarding | Route::YearInReview(_)
        );
        // Clear stale sub-nav/sidebar zones before the active page renders.
        focus_zones::clear_sub_nav(window, cx);
        if show_sidebar {
            focus_zones::register_zone(ZoneSlot::Sidebar, &self.sidebar_focus, window, cx);
        } else {
            focus_zones::clear_zone(ZoneSlot::Sidebar, window, cx);
        }
        focus_zones::register_zone(ZoneSlot::Content, &self.content_focus, window, cx);
        use irori_ui::pack_theme::scenes::Dock;
        let dock = if show_sidebar {
            sidebar::dock(window, cx)
        } else {
            Dock::Start
        };
        let horizontal = !self.rail_override && matches!(dock, Dock::Top | Dock::Bottom);
        let right_rail = dock == Dock::End;
        let content_tl = (show_sidebar && !right_rail && !horizontal).then_some(rems(0.95));
        irori_ui::surface::set_content_top_left_radius(content_tl, cx);
        self.sync_trial_bar(window, cx);
        let trial_bar = (!fullscreen_mode && !onboarding)
            .then(|| self.trial_bar.clone())
            .flatten();
        let addon_pages = Self::addon_navigation(show_sidebar, cx);
        let (transition_key, content) = self.resolve_content(&route, &addon_pages, window, cx);
        let content = page_entry(&route, transition_key, content, window, cx);
        let (content, bottom) = Self::desktop_panel(content, &route, show_sidebar, window, cx);
        let modal_dim = irori_ui::theme::modal_dim(window, cx);
        // Big Picture has its own scrolling and no pointer to speak of.
        let middle_scroll =
            !fullscreen_mode && models(cx).settings.read(cx).app.ui.middle_click_scroll;

        v_flex()
            .image_cache(self.images.clone())
            .id("irori-shell")
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            // Translucent, the shell leaves the window clear and each region
            // paints its own surface over the backdrop.
            .when(!glass::current(cx).is_translucent(), |this| {
                this.bg(cx.theme().sidebar)
            })
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|_, _: &GoBack, _, cx| {
                when_not_onboarding(cx, |cx| {
                    if sidebar::active_addon_page(cx).is_some() {
                        sidebar::clear_active_addon_page(cx);
                    } else {
                        nav::go_back(cx);
                    }
                });
            }))
            .on_action(cx.listener(|_, _: &GoForward, _, cx| {
                when_not_onboarding(cx, nav::go_forward);
            }))
            .map(|this| bind_mouse_navigation(this, !fullscreen_mode && !onboarding))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    this.palette.open(window, cx);
                }
            }))
            .map(|mut el| {
                el = on_nav_action::<GoLibrary>(el, Route::Library, cx);
                el = on_nav_action::<GoDownloads>(el, Route::Downloads, cx);
                el = on_nav_action::<GoStores>(el, Route::Stores, cx);
                #[cfg(feature = "feature-stats")]
                {
                    el = on_nav_action::<GoStats>(el, Route::Stats, cx);
                }
                #[cfg(feature = "feature-wine")]
                {
                    el = on_nav_action::<GoWine>(el, Route::WineManager, cx);
                }
                #[cfg(feature = "feature-emulators")]
                {
                    el = on_nav_action::<GoEmulators>(el, Route::Emulators, cx);
                }
                el = on_nav_action::<GoSettings>(el, Route::Settings("general".into()), cx);
                on_nav_action::<EnterBigPicture>(el, Route::BigPicture, cx)
            })
            .on_action(cx.listener(|_, _: &GoAccounts, _, cx| {
                when_not_onboarding(cx, |cx| {
                    sidebar::clear_active_addon_page(cx);
                    irori_manage::request_stores_tab("stores", cx);
                    nav::navigate(Route::Stores, cx);
                });
            }))
            .on_action(cx.listener(|_, _: &RefreshLibrary, _, cx| {
                irori_ui::models::refresh_library(false, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| {
                if !irori_core::platform::in_standalone_session() {
                    window.toggle_fullscreen();
                }
            }))
            .on_action(cx.listener(|_, _: &PickRandomGame, window, cx| {
                if *navigator(cx).read(cx).current() != Route::Onboarding {
                    irori_library::open_random_game(window, cx);
                }
            }))
            .when(!fullscreen_mode, |this| {
                this.child(self.render_title_bar(show_sidebar, window, cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(right_rail, |this| this.flex_row_reverse())
                    .when(horizontal, |d| {
                        d.flex_col()
                            .when(dock == Dock::Bottom, |d| d.flex_col_reverse())
                    })
                    .when(show_sidebar, |this| {
                        this.child(self.render_sidebar(horizontal, &addon_pages, window, cx))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when_else(horizontal, |d| d.w_full(), |d| d.h_full())
                            .when_some(content_tl, |d, r| {
                                d.child(content_corner_spandrel(
                                    r,
                                    glass::chrome(cx.theme().sidebar, cx),
                                ))
                            })
                            .child(
                                div()
                                    .relative()
                                    .track_focus(&self.content_focus)
                                    .size_full()
                                    .when_some(content_tl, |d, r| d.rounded_tl(r).overflow_hidden())
                                    .bg(gpui_kit::linear_gradient(
                                        180.,
                                        gpui_kit::linear_color_stop(
                                            glass::page(cx.theme().secondary, cx),
                                            0.,
                                        ),
                                        gpui_kit::linear_color_stop(
                                            glass::page(cx.theme().background, cx),
                                            0.45,
                                        ),
                                    ))
                                    .child(focus_zones::track_zone_bounds(ZoneSlot::Content))
                                    .child(content)
                                    .children(irori_ui::controller_hint::render_desktop_bar(
                                        &route, cx,
                                    )),
                            )
                            .when_some(trial_bar, |d, bar| {
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom_4()
                                        .left_0()
                                        .right_0()
                                        .px_4()
                                        .flex()
                                        .justify_center()
                                        .child(div().min_w_0().max_w(rems(46.0)).child(bar)),
                                )
                            }),
                    ),
            )
            .children(bottom)
            .when_some(modal_dim, |this, dim| {
                this.child(div().absolute().inset_0().bg(dim))
            })
            .child(self.hold_hint.clone())
            .child(self.middle_scroll.element(middle_scroll))
            .child(
                self.pointer_activity
                    .element(irori_ui::controller_hint::clear),
            )
            .when(irori_ui::tour::running(cx), |this| {
                this.child(irori_ui::tour::tour(cx))
            })
    }
}

fn navigation_layout(window: &Window, cx: &App) -> (bool, f32, bool) {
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
    (motion, nav_gap, show_recent)
}

fn nav_effect(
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

fn page_entry(
    route: &Route,
    transition_key: SharedString,
    content: AnyView,
    window: &Window,
    cx: &App,
) -> AnyElement {
    // Big Screen already owns the tab, game and scene transitions.
    if matches!(route, Route::BigPicture) {
        return div().size_full().child(content).into_any_element();
    }
    // Each new page settles in from just below; its id changes with the route.
    use irori_ui::{
        pack_theme::{
            scene,
            scenes::{Kind, motion::Event},
        },
        theme_registry::Destination as _,
    };
    let surface = route.theme_surface();
    let scene_rule = surface.template().and_then(|template| {
        let (s, p) = scene::desktop(surface.id, cx)?;
        if !p.motion || s.motion.is_none() {
            return None;
        }
        // These hosts own a clock per block. A second page transform would
        // double the offset and fade for the same entry.
        if matches!(template, irori_ui::theme_registry::Template::Dashboard)
            || (surface.id == "desktop.game" && p.layout && s.root.is_some())
        {
            return Some(None);
        }
        let primary = template
            .essential()
            .first()
            .copied()
            .unwrap_or(Kind::Groups);
        let rule = scene::effect(surface.id, primary, Event::Page, window, cx);
        Some(rule)
    });
    let page = div().size_full().child(content);
    if irori_ui::style::reduce_motion(cx) || cx.reduce_motion() {
        page.into_any_element()
    } else if let Some(effect) = scene_rule {
        if let Some(play) = effect {
            let ms = play.total_ms();
            page.with_animation(
                transition_key,
                gpui_kit::Animation::new(std::time::Duration::from_millis(u64::from(ms))),
                move |d, t| {
                    let f = play.sample((t * f32::from(ms)).round() as u64);
                    d.relative()
                        .top(rems(f.y_rem))
                        .left(rems(f.x_rem))
                        .opacity(f.opacity)
                },
            )
            .into_any_element()
        } else {
            page.into_any_element()
        }
    } else {
        irori_ui::motion::rise_in(transition_key, page, PAGE_RISE_PX)
    }
}
impl AppShell {
    fn sync_library(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.library_filters.is_none()
            && let Some(filters) = irori_library::active_filters(cx)
        {
            self.library_filters = Some(cx.observe(&filters, |_, _, cx| cx.notify()));
        }
        if !Self::auto_collapse_sidebar(window, cx) {
            self.narrow_expanded = false;
        }
    }
}
