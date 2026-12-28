//! Show only properties the selected theme actually supplies.
use super::*;
use gpui_kit::component::switch::Switch;
use irori_core::settings::{Density, PackLayoutPrefs};

#[derive(Clone, Copy)]
enum Setting {
    Sidebar,
    Density,
    Radius,
    Lift,
    Wallpaper,
    Hero,
    Tv,
    Font,
    Typography,
    Surfaces,
    Overlay,
    Transitions,
    GamePage,
    Home,
}

impl Setting {
    fn current(self, prefs: &mut PackLayoutPrefs) -> &mut bool {
        match self {
            Self::Sidebar => &mut prefs.sidebar,
            Self::Density => &mut prefs.density,
            Self::Radius => &mut prefs.radius,
            Self::Lift => &mut prefs.lift,
            Self::Wallpaper => &mut prefs.wallpaper,
            Self::Hero => &mut prefs.hero,
            Self::Tv => &mut prefs.tv_background,
            Self::Font => &mut prefs.font,
            Self::Typography => &mut prefs.typography,
            Self::Overlay => &mut prefs.overlay_style,
            Self::Transitions => &mut prefs.transitions,
            Self::Home => &mut prefs.home_regions,
            Self::GamePage => &mut prefs.game_page,
            Self::Surfaces => &mut prefs.surfaces,
        }
    }

    fn row(
        self,
        key: &'static str,
        heading: SharedString,
        value: String,
        mut prefs: PackLayoutPrefs,
    ) -> AnyElement {
        let checked = *self.current(&mut prefs);
        let text = if value.is_empty() {
            heading.to_string()
        } else {
            format!("{heading} · {value}")
        };
        div()
            .debug_selector(move || key.to_owned())
            .child(
                Switch::new(key)
                    .tab_stop(true)
                    .checked(checked)
                    .accessibility_label(text.clone())
                    .label(text)
                    .on_click(move |next: &bool, _, cx| {
                        let backend = irori_ui::backend(cx);
                        if backend.boot_guard.is_suppressed() {
                            return;
                        }
                        backend
                            .settings
                            .update_app(|app| *self.current(&mut app.ui.pack_layout) = *next);
                        cx.refresh_windows();
                    }),
            )
            .into_any_element()
    }
}

pub(super) fn controls(backend: &Backend, cx: &App) -> Option<AnyElement> {
    if backend.boot_guard.is_suppressed() {
        return None;
    }
    layout_fields(&backend.settings.app().ui, cx)
}

pub(crate) fn font_messages(cx: &App) -> Vec<AnyElement> {
    use irori_packs::typeface::Status;
    [false, true]
        .into_iter()
        .filter_map(|tv| {
            let message = match irori_ui::pack_theme::fonts::status(cx, tv)? {
                Status::Restart => t("settings.addons.font.restart"),
                Status::Unavailable => t("settings.addons.font.fallback"),
                _ => return None,
            };
            let surface = slot_label(if tv {
                PackSlotKind::BigPicture
            } else {
                PackSlotKind::Desktop
            });
            Some(
                muted_xs(format!("{surface} · {message}"), cx)
                    .whitespace_normal()
                    .into_any_element(),
            )
        })
        .collect()
}

fn layout_fields(prefs: &irori_core::settings::UiPrefs, cx: &App) -> Option<AnyElement> {
    let follow = prefs.pack_layout;
    let hints = irori_ui::pack_theme::requested_layout(prefs, cx);
    let mut rows = Vec::new();
    if hints.overlay.is_some() || follow.overlay_style {
        rows.push(Setting::Overlay.row(
            "pack-overlay",
            t("bigpicture.options.section.overlay"),
            t("settings.tag.experimental").to_string(),
            follow,
        ));
    }
    if hints.transitions.is_some() || follow.transitions {
        rows.push(Setting::Transitions.row(
            "pack-transitions",
            t("addons.overlay.transitions"),
            t("settings.tag.experimental").to_string(),
            follow,
        ));
    }
    if hints.game_page.is_some() || follow.game_page {
        rows.push(Setting::GamePage.row(
            "pack-game-page",
            t("settings.group.game_page"),
            t("settings.tag.experimental").to_string(),
            follow,
        ));
    }
    if prefs.pack_slots.effective_bigpicture_pack().is_some() || follow.home_regions {
        rows.push(Setting::Home.row(
            "pack-home",
            t("bigpicture.editor.home_shelves"),
            t("settings.tag.experimental").to_string(),
            follow,
        ));
    }
    if let Some(width) = hints.sidebar_rem {
        rows.push(Setting::Sidebar.row(
            "pack-layout-sidebar",
            t("settings.pair.sidebar"),
            format!("{:.0}%", width / 13.75 * 100.),
            follow,
        ));
    }
    if let Some(density) = hints.density {
        let label = match density {
            Density::Comfortable => t("settings.option.density.comfortable"),
            Density::Spacious => t("settings.option.density.spacious"),
            Density::Compact => t("settings.option.density.compact"),
        };
        rows.push(Setting::Density.row(
            "pack-layout-density",
            t("settings.field.ui_density.label"),
            label.to_string(),
            follow,
        ));
    }
    if let Some(radius) = hints.radius {
        rows.push(Setting::Radius.row(
            "pack-layout-radius",
            t("settings.addons.layout.radius"),
            format!("{radius} px"),
            follow,
        ));
    }
    if let Some(lift) = hints.lift {
        rows.push(Setting::Lift.row(
            "pack-layout-lift",
            t("settings.field.ui_cover_hover.label"),
            format!("{lift} px"),
            follow,
        ));
    }
    use irori_packs::typeface::Status;
    let family_names = [false, true]
        .into_iter()
        .filter_map(|tv| {
            let name = match irori_ui::pack_theme::fonts::status(cx, tv)? {
                Status::Active(name) | Status::Builtin(name) => name,
                _ => return None,
            };
            let surface = slot_label(if tv {
                PackSlotKind::BigPicture
            } else {
                PackSlotKind::Desktop
            });
            Some(format!("{surface} ({name})"))
        })
        .collect::<Vec<_>>();
    if !family_names.is_empty() {
        rows.push(Setting::Font.row(
            "pack-layout-font",
            t("settings.field.ui_font_family.label"),
            family_names.join(" · "),
            follow,
        ));
    }
    rows.extend(font_messages(cx));
    if let Some(scale) = hints.typography {
        rows.push(Setting::Typography.row(
            "pack-layout-size",
            t("settings.field.ui_font_size.label"),
            format!("{:.0}%", 100. * scale),
            follow,
        ));
    }
    if hints.surfaces != Default::default() {
        let border = t("settings.addons.layout.border");
        let opacity = t("settings.addons.layout.opacity");
        let (label, value) = match (hints.surfaces.border, hints.surfaces.opacity) {
            (Some(b), Some(a)) => (border, format!("{b} px · {opacity} {:.0}%", 100. * a)),
            (Some(b), None) => (border, format!("{b} px")),
            (None, Some(a)) => (opacity, format!("{:.0}%", 100. * a)),
            (None, None) => (t("settings.field.ui_translucency.label"), String::new()),
        };
        rows.push(Setting::Surfaces.row("pack-layout-surfaces", label, value, follow));
    }
    let (wallpaper, hero) = irori_ui::pack_theme::media::supplied(prefs, cx);
    if wallpaper && prefs.library_background == irori_core::settings::LibraryBackground::GameArt {
        rows.push(Setting::Wallpaper.row(
            "pack-layout-wallpaper",
            t("settings.art.background"),
            t("settings.addons.target.desktop").to_string(),
            follow,
        ));
    }
    if hero {
        rows.push(Setting::Hero.row(
            "pack-layout-hero",
            t("settings.field.ui_hero_banner_strength.label"),
            String::new(),
            follow,
        ));
    }
    if prefs.pack_slots.effective_bigpicture_pack().is_some() {
        rows.push(Setting::Tv.row(
            "pack-layout-tv",
            t("settings.art.background"),
            t("settings.addons.target.bigpicture").to_string(),
            follow,
        ));
    }
    if rows.is_empty() {
        return None;
    }
    Some(
        SectionCard::new()
            .id("addons-pack-layout".into())
            .debug_selector(SharedString::new_static("addons-pack-layout"))
            .title(t("settings.addons.layout.follow"))
            .padded(true)
            .row(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(muted_xs(t("settings.addons.layout.help"), cx).whitespace_normal())
                    .children(rows)
                    .into_any_element(),
            )
            .into_any_element(),
    )
}
