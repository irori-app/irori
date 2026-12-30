use super::*;
pub(super) fn rail_sample(
    rail: scenes::Rail,
    metrics: scenes::Spacing,
    p: &Placed<'_>,
    scale: f32,
    accent: gpui_kit::Hsla,
) -> impl IntoElement {
    let mut labels = match p.kind {
        Kind::Groups => [
            "settings.sidebar.preferences",
            "settings.sidebar.setup",
            "settings.sidebar.data",
            "settings.sidebar.system",
        ],
        Kind::Links if rail == scenes::Rail::NAVIGATION => [
            "shell.nav.library",
            "shell.nav.downloads",
            "shell.nav.stores",
            "",
        ],
        Kind::Links => [
            "bigpicture.tab.home",
            "bigpicture.tab.library",
            "bigpicture.drawer.mods",
            "",
        ],
        Kind::Shortcuts if rail == scenes::Rail::MENU => [
            "bigpicture.quick.customize",
            "bigpicture.quick.keyboard",
            "bigpicture.quick.save_clip",
            "",
        ],
        _ => [
            "bigpicture.shelf.continue_playing",
            "bigpicture.mods.tab.collections",
            "bigpicture.activity.tab.achievements",
            "",
        ],
    };
    rail.order_groups(&mut labels, p.style.align);
    let count = scenes::Spacing::sample_rows(p.kind);
    let wide = matches!(p.style.dock, Some(scenes::Dock::Top | scenes::Dock::Bottom));
    let height = if wide {
        2.5
    } else {
        (p.rect.height - metrics.sample_height(p.kind, 0.) - metrics.padding * 2.) / count as f32
    };
    v_flex()
        .when(wide, |v| v.flex_row())
        .w_full()
        .min_w_0()
        .gap(rems(metrics.gap * scale))
        .children(labels.into_iter().take(count).enumerate().map(|(i, key)| {
            div()
                .debug_selector(move || format!("studio-rail-{key}"))
                .when_else(wide, |d| d.w(rems(10. * scale)), |d| d.w_full())
                .min_w_0()
                .flex_shrink_0()
                .h(rems(height * scale))
                .px(rems(0.5 * scale))
                .line_height(rems(height * scale))
                .rounded_md()
                .truncate()
                .child(t(key))
                .when(i == 0, |row| row.bg(accent.opacity(0.14)).font_semibold())
        }))
}

pub(super) fn drawer_sample(radius: f32, scale: f32, accent: gpui_kit::Hsla) -> impl IntoElement {
    v_flex().w_full().gap(rems(0.5 * scale)).children(
        [
            t("bigpicture.tab.home"),
            t("bigpicture.tab.library"),
            t("bigpicture.quick.customize"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            div()
                .debug_selector(move || format!("studio-drawer-{index}"))
                .h(rems(2.875 * scale))
                .line_height(rems(2.875 * scale))
                .w_full()
                .px(rems(0.75 * scale))
                .rounded(rems(radius * scale))
                .border_1()
                .border_color(accent.opacity(if index == 0 { 1. } else { 0.35 }))
                .truncate()
                .child(text)
        }),
    )
}
