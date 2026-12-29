//! Read-only miniatures for native desktop panels.
use super::*;

pub(super) fn title(surface: Surface, kind: Kind) -> Option<SharedString> {
    Some(t(match (surface.id, kind) {
        ("desktop.emulators", Kind::Information) => "shell.nav.emulators",
        ("desktop.emulators", Kind::Rows) => "manage.emulators.tab.platforms",
        ("desktop.wine-prefix", Kind::Information) => "manage.wine.prefixes.detail.games_title",
        ("desktop.wine-prefix", Kind::Rows) => "manage.wine.prefixes.detail.tools_title",
        ("desktop.stats", Kind::Information) => "shell.nav.stats",
        ("desktop.stats", Kind::Rows) => "library.stats.overview.rhythm",
        ("desktop.downloads", Kind::Rows) => "manage.downloads.summary.downloading",
        ("desktop.downloads", Kind::Information) => "manage.downloads.web.transfer_rate",
        _ => return None,
    }))
}

pub(super) fn sample(
    surface: Option<Surface>,
    kind: Kind,
    title: SharedString,
    colors: (gpui_kit::Rgba, gpui_kit::Rgba, gpui_kit::Hsla),
    units: overview::Scale,
    available_rem: f32,
) -> AnyElement {
    use gpui_kit::component::StyledExt as _;
    use irori_ui::components::panels;
    // Allow native text to grow in a fitted thumbnail. Keep widths, gaps and
    // breakpoints in target units, and leave room for both emulator tabs.
    let scale = units.rem.max((available_rem / 21.).min(0.92));
    let strokes = units.pixel * scale / units.rem.max(0.01);
    let (panel, text, accent) = colors;
    let rows = kind == Kind::Rows;
    let card = v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .p_3()
        .text_sm()
        .line_height(rems(1.25));
    let label = div().truncate().font_semibold().child(title.clone());
    let meter = |v| panels::progress_bar(v, 0.4, 0., accent, accent.opacity(0.14));
    let line = |k: &'static str, n: &'static str| {
        h_flex()
            .gap_2()
            .w_full()
            .justify_between()
            .child(div().min_w_0().truncate().child(t(k)))
            .child(div().flex_shrink_0().child(n))
    };
    let body = match surface.map(|s| s.id) {
        Some("desktop.wine-prefix") => {
            let panel = card.child(panels::section_title(title.clone()));
            if rows {
                panel
                    .child(line("manage.wine.prefixes.detail.run_exe", "›"))
                    .child(line("manage.wine.tab.prefixes", "›"))
            } else {
                panel
                    .child(line("manage.wine.prefixes.detail.settings_title", "›"))
                    .child(meter(0.65))
            }
        }
        Some("desktop.emulators") if rows => card.child(
            panels::emulator_tabs(
                t("manage.emulators.tab.platforms"),
                t("manage.emulators.tab.catalog"),
                0,
                Some("2".into()),
            )
            .preview(strokes, panel.into(), text.into()),
        ),
        Some("desktop.emulators") => card
            .child(label)
            .child(line("manage.emulators.filter.installed", "8 / 12"))
            .child(meter(0.67)),
        Some("desktop.stats") if !rows => card
            .child(label)
            .child(line("library.stats.kpi.active_days", "18"))
            .child(line("library.stats.kpi.sessions", "42"))
            .child(line("library.stats.kpi.streak", "6")),
        Some("desktop.stats") => card
            .child(label)
            .child(meter(0.85))
            .child(meter(0.38))
            .child(meter(0.68))
            .child(div().truncate().child(t("library.stats.overview.pulse"))),
        _ if rows => card
            .child(label)
            .child(line("manage.downloads.web.transfer_rate", "24 MB/s"))
            .child(meter(0.68)),
        _ => card
            .child(label)
            .child(div().w_full().h(rems(6.)).child(panels::rate_chart(
                &[
                    2, 4, 3, 5, 4, 6, 3, 1, 2, 4, 6, 5, 4, 3, 4, 2, 3, 5, 4, 5, 6, 4, 6, 5, 4, 3,
                    3, 5, 3, 4, 6, 5,
                ],
                7,
                accent,
                0.,
            ))),
    };
    overview::Scaled {
        child: body.into_any_element(),
        scale,
    }
    .into_any_element()
}
