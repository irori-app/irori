//! Localized screen and density labels shared by installer and editor.
use crate::host::i18n::t;
use crate::host::settings::{CoverCaption, Density, ListRowSize};
use gpui_kit::SharedString;
use irori_packs::{
    PackTarget, scenes,
    surfaces::{Surface, Template},
};
pub fn label(surface: Surface) -> SharedString {
    let key = match surface.template() {
        Some(Template::Game) => "settings.group.game_page",
        Some(Template::Library) => "settings.group.library",
        Some(Template::Navigation) => "settings.big_screen.navigation",
        Some(Template::Menu) => "bigpicture.menu.title",
        Some(Template::Settings) => "settings.backup.part_settings",
        Some(Template::Home) => "bigpicture.tab.home",
        Some(Template::QuickAccess) => "settings.controller_map.overview.quick_access",
        Some(Template::Achievement) => "bigpicture.page.tab.achievements",
        Some(Template::Dashboard) if surface.id == "desktop.stats" => "shell.nav.stats",
        Some(Template::Dashboard) if surface.id == "desktop.emulators" => "shell.nav.emulators",
        Some(Template::Dashboard) if surface.id == "desktop.wine-prefix" => {
            "settings.subtab.wine_manager.prefixes"
        }
        Some(Template::Dashboard) => "shell.nav.downloads",
        Some(Template::Launch) => "addons.scene.launch",
        None => return surface.id.into(),
    };
    let target = if scenes::target(surface.id) == PackTarget::Desktop {
        "settings.addons.target.desktop"
    } else {
        "settings.addons.target.bigpicture"
    };
    format!("{} · {}", t(target), t(key)).into()
}

pub fn density(d: Density) -> SharedString {
    t(match d {
        Density::Compact => "settings.option.density.compact",
        Density::Comfortable => "settings.option.density.comfortable",
        Density::Spacious => "settings.option.density.spacious",
    })
}

pub fn detail_label(v: bool) -> SharedString {
    t(if v {
        "settings.option.tray_icon.show"
    } else {
        "settings.art.media_hide"
    })
}
pub fn caption_label(v: CoverCaption) -> SharedString {
    t(match v {
        CoverCaption::Full => "library.look.caption_full",
        CoverCaption::Title => "library.look.caption_title",
        CoverCaption::Hover => "library.look.caption_hover",
        CoverCaption::None => "library.look.caption_none",
    })
}
pub fn row_label(v: ListRowSize) -> SharedString {
    t(match v {
        ListRowSize::Medium => "library.look.row_size_medium",
        ListRowSize::Compact => "library.look.row_size_compact",
        ListRowSize::Large => "library.look.row_size_large",
    })
}

pub fn filter_label(visible: bool) -> SharedString {
    if visible {
        format!("Aa ≥ {} rem", scenes::Options::FILTER_LABEL_MIN_REM).into()
    } else {
        t("settings.art.media_hide")
    }
}
