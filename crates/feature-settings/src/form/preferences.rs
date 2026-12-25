//! Page composition only. All controls still use the settings registry.
use super::{SettingsForm, control_helpers::viewport_rem};
use crate::launch_programs::CapsuleBtnExt as _;
use crate::{
    appearance::AppearancePreview,
    registry::{FieldSection, FieldSpec, PanelLayoutMode},
    widgets::group_panel,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::settings::{CoverShape, LibraryBackground, LibraryLayout};
use irori_ui::{
    components::{BackdropInk, GameCover, library_backdrop, library_backdrop_url},
    i18n::t,
    models,
    style::KeyboardFocusable as _,
    surface::icon_halo,
    theme::UiColors,
};

fn area(f: &FieldSpec) -> &'static str {
    match f.path {
        "iroriUi.translucency" => "settings.group.background",
        "iroriUi.libraryQuickControls"
        | "iroriUi.coverHover"
        | "iroriUi.libraryFocusColumns"
        | "iroriUi.libraryAutoLayout"
        | "panel.library-look-shortcut" => "settings.group.interface",
        "iroriBigPicture.sounds" | "iroriBigPicture.soundVolume" => {
            "settings.field.nav_sounds.label"
        }
        "iroriBigPicture.idleMinutes" | "iroriBigPicture.idleScreen" => {
            "settings.field.idle_screen.label"
        }
        "iroriUi.bigPictureScale" | "iroriUi.bigPictureFullscreen" => "settings.group.display",
        "panel.big-screen-navigation" | "panel.overlay" | "iroriOverlay.toggleTrigger" => {
            "settings.big_screen.controls"
        }
        "iroriUi.bigPictureHoldButton"
        | "startInConsoleMode"
        | "iroriUi.bigPictureOnController"
        | "iroriUi.bigPictureInGameMode" => "settings.group.tray_and_window",
        "iroriNews"
        | "iroriDeals"
        | "iroriRecomps"
        | "iroriRecompsCatalogUrl"
        | "iroriLaunchersRescan"
        | "disablePlaytimeSync"
        | "iroriUi.trailerAutoplay" => "settings.group.storefront",
        _ => f.group,
    }
}
const LOOK: [&str; 3] = [
    "settings.group.theme",
    "settings.group.background",
    "settings.group.interface",
];
fn folded(key: &str) -> bool {
    matches!(
        key,
        "settings.group.paths_system"
            | "settings.group.danger_zone"
            | "settings.group.new_installs"
            | "settings.group.storefront"
            | "settings.field.nav_sounds.label"
            | "settings.field.idle_screen.label"
    )
}
impl SettingsForm {
    pub(super) fn reveal_preference(&mut self, f: &FieldSpec) {
        let key = area(f);
        if key == "settings.big_screen.controls" {
            self.during_game = f.path != "panel.big-screen-navigation";
        }
        if f.section == FieldSection::Appearance {
            self.look_tab = key;
        }
        if folded(key) {
            self.pref_open.insert(key);
        }
    }
    fn pref_banner(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        let app = &models(cx).settings.read(cx).app;
        let tv = self.subtab == Some("big-picture");
        let mut prefs = app.ui.clone();
        if self.subtab == Some("app") {
            let launch = if app.start_in_tray && !app.no_tray_icon && app.exit_to_tray {
                t("settings.field.start_in_tray.label")
            } else if app.start_in_console_mode {
                t("settings.group.big_picture")
            } else if prefs.start_maximized {
                t("settings.field.ui_start_maximized.label")
            } else {
                t("settings.group.library")
            };
            static SUNSET: std::sync::LazyLock<std::sync::Arc<gpui_kit::Image>> =
                std::sync::LazyLock::new(|| {
                    std::sync::Arc::new(gpui_kit::Image::from_bytes(
                        gpui_kit::ImageFormat::Svg,
                        include_bytes!("../../../../assets/brand/settings-sunset.svg").to_vec(),
                    ))
                });
            return div()
                .h(rems(8.5))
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
                        .absolute()
                        .left_4()
                        .top_4()
                        .max_w(rems(18.))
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
                        .child(div().text_xl().font_semibold().child(launch)),
                );
        }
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
            format!("{} · {:.0}%", t("settings.group.big_picture"), zoom * 100.)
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
            let shape = if tv || prefs.library_layout == LibraryLayout::List {
                CoverShape::Banner
            } else {
                prefs.cover_shape
            };
            let w = if tv {
                5.4 + 0.8 * zoom.min(2.)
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
            .min_w_0()
            .flex_1()
            .gap_1()
            .child(div().text_sm().text_color(ink.muted).child(label))
            .child(
                div()
                    .text_size(rems(1.15 * zoom.min(1.6)))
                    .font_semibold()
                    .truncate()
                    .text_color(ink.text)
                    .child(title),
            );
        let inner = if tv {
            v_flex().gap_3()
        } else {
            h_flex().flex_wrap().gap_3()
        };
        div()
            .relative()
            .w_full()
            .rounded(radius)
            .overflow_hidden()
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .child(library_backdrop(&prefs, url).radius(radius))
            .child(inner.relative().p_4().w_full().child(heading).child(covers))
    }
    fn preferences_header(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let mut out = v_flex().w_full().min_w_0().gap_3();
        let appearance = fields[0].section == FieldSection::Appearance;
        if appearance {
            let mut tabs = h_flex().gap_1().flex_wrap();
            for (i, key) in LOOK.into_iter().enumerate() {
                let active = self.look_tab == key;
                tabs = tabs.child(
                    h_flex()
                        .id(("look-tab", i))
                        .debug_selector(move || format!("look-tab-{i}"))
                        .rounded_full()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .text_sm()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .text_color(c.muted)
                        .when(active, |d| {
                            d.bg(c.primary.opacity(0.13))
                                .text_color(c.fg)
                                .font_semibold()
                        })
                        .hover(|d| d.bg(c.primary.opacity(0.09)))
                        .child(
                            Icon::new([IconName::Palette, IconName::Image, IconName::Settings][i])
                                .text_color(if active { c.primary } else { c.muted }),
                        )
                        .child(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.look_tab = key;
                            cx.notify();
                        })),
                );
            }
            out = out.child(tabs);
        } else {
            out = out.child(self.pref_banner(window, cx));
        }
        if self.subtab == Some("library") {
            let current = models(cx).settings.read(cx).app.ui.library_layout;
            let mut rail = h_flex().gap_1().flex_wrap();
            for (i, (layout, label)) in [
                (
                    LibraryLayout::Grid,
                    t("settings.option.library_layout.grid"),
                ),
                (
                    LibraryLayout::List,
                    t("settings.option.library_layout.list"),
                ),
                (
                    LibraryLayout::Focus,
                    t("settings.option.library_layout.focus"),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                rail = rail.child(
                    div()
                        .id(("pref-mode", i))
                        .rounded_full()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .cursor_pointer()
                        .keyboard_focusable(cx)
                        .when(current == layout, |d| {
                            d.bg(c.primary.opacity(0.15)).font_semibold()
                        })
                        .hover(|d| d.bg(c.secondary))
                        .child(label)
                        .on_click(cx.listener(move |_, _, w, cx| {
                            crate::appearance::set_ui(w, cx, |p| p.library_layout = layout);
                            cx.notify();
                        })),
                );
            }
            out = out.child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .justify_between()
                    .child(rail)
                    .child(
                        div()
                            .id("library-look-entry")
                            .text_sm()
                            .cursor_pointer()
                            .keyboard_focusable(cx)
                            .px_3()
                            .py_2()
                            .rounded_full()
                            .bg(c.secondary)
                            .child(t("settings.appearance.open_look"))
                            .on_click(|_, w, cx| irori_ui::hooks::open_library_look(w, cx)),
                    ),
            );
        }
        out
    }
    pub(super) fn preferences(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let mut out = self.preferences_header(fields, window, cx);
        let appearance = fields[0].section == FieldSection::Appearance;
        let mut keys = Vec::new();
        for f in fields {
            let k = area(f);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        keys.sort_by_key(|k| match *k {
            "settings.big_screen.controls" => 2,
            "settings.group.display" => 0,
            "settings.field.nav_sounds.label" | "settings.field.idle_screen.label" => 3,
            "settings.group.library" => 0,
            "settings.group.danger_zone" => 3,
            "settings.group.paths_system" | "settings.group.storefront" => 2,
            _ => 1,
        });
        for key in keys {
            if appearance && key != self.look_tab {
                continue;
            }
            let collapsed = folded(key) && !self.pref_open.contains(key);
            let mut card = group_panel(cx);
            if !appearance {
                let (icon, tone) = match key {
                    "settings.group.library" => (IconName::LibraryBig, c.primary),
                    "settings.big_screen.controls" => (IconName::Gamepad2, c.primary),
                    "settings.group.display" => (IconName::Monitor, c.info),
                    "settings.group.quick_launch" => (IconName::Search, c.success),
                    "settings.group.danger_zone" => (IconName::RotateCcw, c.danger),
                    "settings.group.tray_and_window" => (IconName::AppWindow, c.info),
                    _ => (IconName::Folder, c.primary),
                };
                let head = h_flex()
                    .w_full()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .child(icon_halo(icon, tone, rems(1.8), cx))
                    .child(div().flex_1().min_w_0().font_semibold().child(t(
                        if self.subtab == Some("big-picture")
                            && key == "settings.group.tray_and_window"
                        {
                            "settings.big_screen.access"
                        } else {
                            key
                        },
                    )))
                    .when(key == "settings.big_screen.controls", |h| {
                        h.child(
                            irori_ui::components::CapsuleBtn::ghost(
                                "go-controller",
                                t("settings.big_screen.more_controls"),
                            )
                            .xs()
                            .with_icon(IconName::ChevronRight)
                            .on_click_fn(|_, _, cx| {
                                irori_ui::navigate(
                                    irori_ui::Route::Settings("controller/overview".into()),
                                    cx,
                                )
                            }),
                        )
                    });
                if folded(key) {
                    card = card.child(
                        head.id(key)
                            .cursor_pointer()
                            .keyboard_focusable(cx)
                            .hover(|d| d.bg(c.secondary))
                            .child(
                                Icon::new(if collapsed {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .text_color(c.muted),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.pref_open.remove(key) {
                                    this.pref_open.insert(key);
                                }
                                cx.notify();
                            })),
                    );
                } else {
                    card = card.child(head);
                }
            }
            if key == "settings.big_screen.controls" {
                let mut tabs = h_flex().gap_1().flex_wrap().px_3().pb_2();
                for (during, label, id) in [
                    (false, "settings.big_screen.navigation", "big-screen-nav"),
                    (true, "settings.big_screen.during", "big-screen-game"),
                ] {
                    tabs = tabs.child(
                        h_flex()
                            .id(id)
                            .debug_selector(move || id.into())
                            .keyboard_focusable(cx)
                            .cursor_pointer()
                            .rounded_full()
                            .px_3()
                            .py_2()
                            .text_sm()
                            .text_color(c.muted)
                            .hover(|d| d.bg(c.secondary))
                            .when(self.during_game == during, |d| {
                                d.bg(c.primary.opacity(0.13))
                                    .text_color(c.primary)
                                    .font_semibold()
                            })
                            .child(t(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.during_game = during;
                                cx.notify();
                            })),
                    );
                }
                let path = if self.during_game {
                    "panel.overlay"
                } else {
                    "panel.big-screen-navigation"
                };
                card = card.child(tabs).child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px_3()
                        .pb_3()
                        .id(gpui_kit::ElementId::Name(format!("row-{path}").into()))
                        .debug_selector(move || format!("row-{path}"))
                        .children(self.panels.get(path).cloned()),
                );
            } else if !collapsed {
                for (i, f) in fields
                    .iter()
                    .copied()
                    .filter(|f| area(f) == key)
                    .enumerate()
                {
                    let content = if matches!(
                        f.kind.panel_layout(),
                        Some(PanelLayoutMode::FullBleed | PanelLayoutMode::Standalone)
                    ) {
                        div()
                            .id(gpui_kit::ElementId::Name(format!("row-{}", f.path).into()))
                            .debug_selector(move || format!("row-{}", f.path))
                            .w_full()
                            .children(self.panels.get(f.path).cloned())
                            .into_any_element()
                    } else {
                        self.render_next_row(
                            &[f],
                            &mut 0,
                            (false, viewport_rem(window) < 60., false),
                            window,
                            cx,
                        )
                    };
                    card = card.child(
                        div()
                            .w_full()
                            .when(i > 0 || !appearance, |d| {
                                d.border_t_1().border_color(c.hairline)
                            })
                            .child(content),
                    );
                }
            }
            out = out.child(card);
        }
        out
    }
}
