//! Show only properties the selected theme actually supplies.
use super::*;
use gpui_kit::component::switch::Switch;
use irori_settings_schema::settings::{Density, PackLayoutPrefs};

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
                    .on_click(move |&next: &bool, w, cx| {
                        change_appearance(w, cx, move |ui| {
                            *self.current(&mut ui.pack_layout) = next
                        });
                    }),
            )
            .into_any_element()
    }
}

pub(super) fn controls(
    backend: &Backend,
    offers: &crate::scene_controls::Offers,
    cx: &App,
) -> Option<AnyElement> {
    if !can_edit_appearance(backend, cx) {
        return None;
    }
    layout_fields(&backend.settings.app().ui, offers, cx)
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

fn layout_fields(
    prefs: &irori_settings_schema::settings::UiPrefs,
    offers: &crate::scene_controls::Offers,
    cx: &App,
) -> Option<AnyElement> {
    let follow = prefs.pack_layout;
    let hints = irori_ui::pack_theme::requested_layout(prefs, cx);
    let mut rows = Vec::new();
    let exp = t("settings.tag.experimental").to_string();
    let bp_active = prefs.pack_slots.effective_bigpicture_pack().is_some();
    crate::scene_controls::append(&mut rows, prefs, offers, cx);
    let add = |rows: &mut Vec<_>, s: Setting, id: &'static str, lbl: SharedString, val: String| {
        rows.push(s.row(id, lbl, val, follow));
    };
    for (show, s, id, key) in [
        (
            hints.overlay.is_some() || follow.overlay_style,
            Setting::Overlay,
            "pack-overlay",
            "bigpicture.options.section.overlay",
        ),
        (
            hints.transitions.is_some() || follow.transitions,
            Setting::Transitions,
            "pack-transitions",
            "addons.overlay.transitions",
        ),
        (
            hints.game_page.is_some() || follow.game_page,
            Setting::GamePage,
            "pack-game-page",
            "settings.group.game_page",
        ),
        (
            bp_active || follow.home_regions,
            Setting::Home,
            "pack-home",
            "bigpicture.editor.home_shelves",
        ),
    ] {
        if show {
            add(&mut rows, s, id, t(key), exp.clone());
        }
    }
    if let Some(w) = hints.sidebar_rem {
        add(
            &mut rows,
            Setting::Sidebar,
            "pack-layout-sidebar",
            t("settings.pair.sidebar"),
            format!("{:.0}%", w / 13.75 * 100.),
        );
    }
    if let Some(d) = hints.density {
        let lbl = t(match d {
            Density::Comfortable => "settings.option.density.comfortable",
            Density::Spacious => "settings.option.density.spacious",
            Density::Compact => "settings.option.density.compact",
        });
        add(
            &mut rows,
            Setting::Density,
            "pack-layout-density",
            t("settings.field.ui_density.label"),
            lbl.to_string(),
        );
    }
    if let Some(r) = hints.radius {
        add(
            &mut rows,
            Setting::Radius,
            "pack-layout-radius",
            t("settings.addons.layout.radius"),
            format!("{r} px"),
        );
    }
    if let Some(l) = hints.lift {
        add(
            &mut rows,
            Setting::Lift,
            "pack-layout-lift",
            t("settings.field.ui_cover_hover.label"),
            format!("{l} px"),
        );
    }
    use irori_packs::typeface::Status;
    let family_names: Vec<_> = [false, true]
        .into_iter()
        .filter_map(|tv| {
            let (Status::Active(name) | Status::Builtin(name)) =
                irori_ui::pack_theme::fonts::status(cx, tv)?
            else {
                return None;
            };
            let surface = slot_label(if tv {
                PackSlotKind::BigPicture
            } else {
                PackSlotKind::Desktop
            });
            Some(format!("{surface} ({name})"))
        })
        .collect();
    if !family_names.is_empty() {
        add(
            &mut rows,
            Setting::Font,
            "pack-layout-font",
            t("settings.field.ui_font_family.label"),
            family_names.join(" · "),
        );
    }
    rows.extend(font_messages(cx));
    if let Some(scale) = hints.typography {
        add(
            &mut rows,
            Setting::Typography,
            "pack-layout-size",
            t("settings.field.ui_font_size.label"),
            format!("{:.0}%", 100. * scale),
        );
    }
    if hints.surfaces != Default::default() {
        let (border, opacity) = (
            t("settings.addons.layout.border"),
            t("settings.addons.layout.opacity"),
        );
        let (lbl, val) = match (hints.surfaces.border, hints.surfaces.opacity) {
            (Some(b), Some(a)) => (border, format!("{b} px · {opacity} {:.0}%", 100. * a)),
            (Some(b), None) => (border, format!("{b} px")),
            (None, Some(a)) => (opacity, format!("{:.0}%", 100. * a)),
            (None, None) => (t("settings.field.ui_translucency.label"), String::new()),
        };
        add(
            &mut rows,
            Setting::Surfaces,
            "pack-layout-surfaces",
            lbl,
            val,
        );
    }
    let (wallpaper, hero) = irori_ui::pack_theme::media::supplied(prefs, cx);
    if wallpaper
        && prefs.library_background == irori_settings_schema::settings::LibraryBackground::GameArt
    {
        add(
            &mut rows,
            Setting::Wallpaper,
            "pack-layout-wallpaper",
            t("settings.art.background"),
            t("settings.addons.target.desktop").to_string(),
        );
    }
    if hero {
        add(
            &mut rows,
            Setting::Hero,
            "pack-layout-hero",
            t("settings.field.ui_hero_banner_strength.label"),
            String::new(),
        );
    }
    if bp_active {
        add(
            &mut rows,
            Setting::Tv,
            "pack-layout-tv",
            t("settings.art.background"),
            t("settings.addons.target.bigpicture").to_string(),
        );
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
