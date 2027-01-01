//! The Stores tab always remains available, including when all optional tabs are hidden.
use super::*;
use gpui_kit::component::{
    button::Button,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use irori_ui::backend;

pub(super) fn show_tabs(cx: &gpui_kit::App) -> Option<AnyElement> {
    let discover = irori_ui::hooks::has_discover(cx);
    let recomp = irori_ui::hooks::has_recomps(cx);
    let mods = irori_ui::hooks::has_mod_store(cx);
    if !(discover || recomp || mods) {
        return None;
    }
    let label = t("manage.stores.show_tabs");
    Some(
        Button::new("stores-show-tabs")
            .debug_selector(|| "stores-show-tabs".into())
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::SlidersHorizontal)
            .tooltip(label.clone())
            .accessibility_label(label)
            .dropdown_menu(move |mut menu, _, cx| {
                let app = &models(cx).settings.read(cx).app;
                for (tab, available, enabled) in [
                    (StoresTab::Deals, discover, app.deals),
                    (StoresTab::News, discover, app.news),
                    (StoresTab::Recomp, recomp, app.recomps),
                    (StoresTab::Mods, mods, app.mod_store),
                ] {
                    if available {
                        menu =
                            menu.item(PopupMenuItem::new(tab.label()).checked(enabled).on_click(
                                move |_, _, cx| {
                                    backend(cx).settings.update_app(|s| match tab {
                                        StoresTab::Deals => s.deals = !enabled,
                                        StoresTab::News => s.news = !enabled,
                                        StoresTab::Recomp => s.recomps = !enabled,
                                        StoresTab::Mods => s.mod_store = !enabled,
                                        _ => {}
                                    });
                                },
                            ));
                    }
                }
                if recomp && app.recomps {
                    menu = menu.item(
                        PopupMenuItem::new(t("settings.field.recomps_catalog_url.label")).on_click(
                            |_, w, cx| {
                                if let Some(view) = irori_ui::hooks::global_settings_view(
                                    "stores/recomp-catalog",
                                    w,
                                    cx,
                                ) {
                                    irori_ui::components::open_dialog(
                                        w,
                                        cx,
                                        move |dialog, _, _| {
                                            dialog
                                                .title(t(
                                                    "settings.field.recomps_catalog_url.label",
                                                ))
                                                .child(view.clone())
                                                .overlay(true)
                                        },
                                    );
                                } else {
                                    irori_ui::navigate(
                                        irori_ui::Route::Settings(
                                            "field:iroriRecompsCatalogUrl".into(),
                                        ),
                                        cx,
                                    );
                                }
                            },
                        ),
                    );
                }
                menu
            })
            .into_any_element(),
    )
}
