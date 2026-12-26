//! Previews use the current startup mode, library and Big Screen preferences.
use super::*;
use gpui_kit::StyledImage as _;
use irori_core::settings::{CoverShape, LibraryBackground, LibraryLayout};
use irori_ui::components::{BackdropInk, library_backdrop, library_backdrop_url};

fn layout_label(layout: &str) -> gpui_kit::SharedString {
    t(match layout {
        "shelves" => "settings.bp.layout.shelves",
        "showcase" => "settings.bp.layout.showcase",
        "dock" => "settings.bp.layout.dock",
        "crossbar" => "settings.bp.layout.crossbar",
        "tiles" => "settings.bp.layout.tiles",
        "wall" => "settings.bp.layout.wall",
        "compact" => "settings.bp.layout.compact",
        _ => "settings.bp.layout.cinema",
    })
}

static SUNSET: std::sync::LazyLock<std::sync::Arc<gpui_kit::Image>> =
    std::sync::LazyLock::new(|| {
        std::sync::Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Svg,
            include_bytes!("../../../../../assets/brand/settings-sunset.svg").to_vec(),
        ))
    });

impl SettingsForm {
    fn startup_banner(cx: &Context<Self>) -> Div {
        let app = &models(cx).settings.read(cx).app;
        let c = UiColors::of(cx);
        let launch = if app.start_in_tray && !app.no_tray_icon && app.exit_to_tray {
            t("settings.field.start_in_tray.label")
        } else if app.start_in_console_mode {
            t("settings.group.big_picture")
        } else if app.ui.start_maximized {
            t("settings.field.ui_start_maximized.label")
        } else {
            t("settings.group.library")
        };
        let language = irori_ui::i18n::language();
        let native = irori_ui::i18n::LANGUAGES
            .iter()
            .find(|l| l.code == language)
            .map_or(language.as_str(), |l| l.native_name);
        let mode = if app.start_with_system {
            t("settings.field.start_with_system.label")
        } else {
            t("settings.pref.manual")
        };
        h_flex()
            .debug_selector(|| "startup-banner".into())
            .min_h(rems(8.5))
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .w_full()
            .gap_4()
            .p_5()
            .rounded(cx.theme().radius_lg)
            .bg(c.primary.opacity(0.09))
            .border_1()
            .border_color(c.primary.opacity(0.18))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .rounded(cx.theme().radius_lg)
                    .child(
                        gpui_kit::img(SUNSET.clone())
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Cover),
                    ),
            )
            .child(
                v_flex()
                    .debug_selector(|| "startup-summary".into())
                    .relative()
                    .w(rems(17.))
                    .max_w_full()
                    .flex_shrink_0()
                    .p_3()
                    .rounded_lg()
                    .bg(c.bg.opacity(0.88))
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(c.muted)
                            .child(t("settings.field.start_in_console_mode.label")),
                    )
                    .child(div().text_xl().font_semibold().child(launch))
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(format!("{native} · {mode}")),
                    ),
            )
    }

    pub(super) fn pref_banner(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if self.subtab == Some("app") {
            return Self::startup_banner(cx);
        }
        let c = UiColors::of(cx);
        let app = &models(cx).settings.read(cx).app;
        let tv = self.subtab == Some("big-picture");
        let mut prefs = app.ui.clone();
        let shape_tv = match app.big_picture.cover_shape.as_deref() {
            Some("square") => CoverShape::Square,
            Some("portrait") => CoverShape::Portrait,
            _ => CoverShape::Banner,
        };
        let expand = app.big_picture.expand_focused_cover;
        let zoom = if tv {
            prefs.big_picture_zoom_for(f32::from(irori_ui::style::visible_size(window).height))
        } else {
            1.
        };
        if tv {
            prefs.library_background = LibraryBackground::GameArt;
            prefs.library_background_strength = 85;
        }
        let games = AppearancePreview::games(cx);
        let width = viewport_rem(window);
        let count = if width < 60. {
            2
        } else if width < 74. {
            3
        } else {
            4
        };
        let selected = self.pref_game.min(games.len().min(count).saturating_sub(1));
        let game = games.get(selected);
        let url = library_backdrop_url(&prefs, game.map(|g| g.as_ref()), cx);
        let ink = BackdropInk::of_panel_backed(url.as_deref(), cx);
        let title = game
            .map(|g| g.title.clone())
            .unwrap_or_else(|| t("settings.preview.subtitle_empty").to_string());
        let label = if tv {
            format!(
                "{} · {} · {:.0}%",
                t("settings.group.big_picture"),
                layout_label(&prefs.big_picture_layout),
                zoom * 100.
            )
        } else {
            t("settings.preview.library").to_string()
        };
        let mut covers = h_flex().flex_wrap().gap_2().min_w_0();
        for (i, g) in games.iter().take(count).enumerate() {
            let radius = match prefs.cover_corners {
                irori_core::settings::CoverCorners::Square => gpui_kit::px(1.),
                irori_core::settings::CoverCorners::Rounded => cx.theme().radius,
                irori_core::settings::CoverCorners::Round => cx.theme().radius_lg,
            };
            let shape = if tv {
                shape_tv
            } else if prefs.library_layout == LibraryLayout::List {
                CoverShape::Banner
            } else {
                prefs.cover_shape
            };
            let w = if shape == CoverShape::Banner && g.wide_cover_art().is_none() {
                4.8
            } else if tv {
                let base = match shape {
                    CoverShape::Portrait => 3.8,
                    CoverShape::Square => 4.6,
                    CoverShape::Banner => 5.8,
                };
                base + if expand && i == selected { 0.75 } else { 0. }
            } else if prefs.library_layout == LibraryLayout::Focus && i == selected {
                5.2
            } else if shape == CoverShape::Portrait {
                4.2
            } else {
                4.8
            };
            covers = covers.child(
                div()
                    .id(("preview-game", i))
                    .debug_selector(move || format!("preview-game-{i}"))
                    .role(gpui_kit::Role::Button)
                    .aria_label(g.title.clone())
                    .rounded(radius)
                    .cursor_pointer()
                    .border_2()
                    .border_color(if i == selected { c.primary } else { c.hairline })
                    .hover(|d| d.border_color(c.primary))
                    .keyboard_focusable(cx)
                    .child(
                        GameCover::new(g.clone())
                            .shape(shape)
                            .width(rems(w))
                            .radius(radius),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pref_game = i;
                        cx.notify();
                    })),
            );
        }
        let radius = cx.theme().radius_lg;
        let heading = v_flex()
            .min_w(rems(12.))
            .flex_1()
            .gap_1()
            .child(div().text_sm().text_color(ink.text).child(label))
            .child(
                div()
                    .text_size(rems(1.15 * zoom.min(1.6)))
                    .font_semibold()
                    .truncate()
                    .text_color(ink.text)
                    .child(title),
            )
            .when_some(
                game.filter(|game| game.runner().has_account()),
                |d, game| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(ink.text)
                            .child(game.runner().store_name().to_string()),
                    )
                },
            );
        let inner = h_flex().flex_wrap().gap_3();
        div()
            .relative()
            .w_full()
            .rounded(radius)
            .overflow_hidden()
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .when(
                url.is_none() && !irori_ui::theme::reduce_transparency(cx),
                |d| {
                    d.child(
                        gpui_kit::img(SUNSET.clone())
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(radius)
                            .object_fit(gpui_kit::ObjectFit::Cover),
                    )
                    .child(div().absolute().inset_0().bg(c.secondary.opacity(0.76)))
                },
            )
            .when(url.is_some(), |d| {
                d.child(library_backdrop(&prefs, url).radius(radius))
            })
            .child(
                inner
                    .relative()
                    .p_4()
                    .w_full()
                    .min_h(rems(8.5))
                    .items_center()
                    .child(heading)
                    .child(covers),
            )
    }
}
