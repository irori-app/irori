//! Optional floating navigation. The native links and focus zone are retained.
use super::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use irori_settings_schema::settings::widgets::{Entrance, Rail};
use irori_ui::pack_theme::scene;

pub(super) fn rail(bar: AnyElement, horizontal: bool, w: &Window, cx: &App) -> AnyElement {
    if !horizontal
        || !scene::dashboard(cx).is_some_and(|panel| {
            panel
                .desk
                .stage
                .as_deref()
                .is_some_and(|s| s.rail == Rail::Floating)
        })
    {
        return bar;
    }
    let wide = irori_ui::style::visible_size(w).width / w.rem_size() >= 48.;
    let trigger = Button::new("stage-jump")
        .ghost()
        .rounded_full()
        .icon(IconName::Ellipsis)
        .tooltip(t("shell.menu.view"))
        .dropdown_menu(|mut menu, _, _| {
            for (title, route) in [
                (t("shell.nav.library"), Route::Library),
                (t("shell.nav.downloads"), Route::Downloads),
                (t("shell.nav.stores"), Route::Stores),
                (t("shell.nav.stats"), Route::Stats),
            ] {
                menu = menu.item(PopupMenuItem::new(title).on_click(move |_, _, cx| {
                    sidebar::clear_active_addon_page(cx);
                    nav::navigate(route.clone(), cx)
                }));
            }
            menu
        });
    h_flex()
        .w_full()
        .flex_shrink_0()
        .justify_center()
        .p_1()
        .child(
            h_flex()
                .w_full()
                .max_w(rems(72.))
                .rounded_xl()
                .items_center()
                .overflow_hidden()
                .bg(glass::chrome(cx.theme().sidebar, cx))
                .border_1()
                .border_color(cx.theme().border)
                .shadow(irori_ui::surface::elevation_shadow(cx))
                .when(wide, |d| d.child(trigger))
                .child(div().min_w_0().flex_1().child(bar)),
        )
        .into_any_element()
}

pub(super) fn entrance(route: &Route, w: &Window, cx: &App) -> Option<Entrance> {
    use irori_ui::theme_registry::Destination as _;
    route.theme_surface().template()?;
    let panel = scene::dashboard(cx)?;
    let s = panel.desk.stage.as_ref()?;
    if matches!(route, Route::Library) && !s.panes.is_empty() {
        return None;
    }
    (s.entrance != Entrance::Native && scene::stage_motion(w, cx)).then_some(s.entrance)
}

pub(super) fn transition(
    page: gpui_kit::Div,
    key: SharedString,
    style: Entrance,
    cx: &App,
) -> AnyElement {
    let shade = cx.theme().background;
    let opaque = irori_ui::theme::reduce_transparency(cx);
    page.relative()
        .with_animation(
            key,
            gpui_kit::Animation::new(std::time::Duration::from_millis(360)),
            move |d, t| {
                let delta = (1. - t).powi(3);
                let d = if opaque {
                    d
                } else {
                    d.opacity(1. - 0.6 * delta)
                };
                match style {
                    Entrance::Panorama => d.left(rems(2.4 * delta)),
                    Entrance::Curtain if delta > 0.001 => d.children([true, false].map(|top| {
                        div()
                            .absolute()
                            .left_0()
                            .w_full()
                            .h(gpui_kit::relative(0.5 * delta))
                            .bg(shade)
                            .when_else(top, |d| d.top_0(), |d| d.bottom_0())
                    })),
                    _ => d.top(rems(0.8 * delta)),
                }
            },
        )
        .into_any_element()
}
