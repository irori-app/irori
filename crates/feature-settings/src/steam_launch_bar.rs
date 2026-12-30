//! Thin re-export of [`irori_ui_dialogs::perf::steam_launch_bar`] plus test helper.

#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
use gpui_kit::{App, SharedString, Window};

pub(crate) use irori_ui_dialogs::perf::steam_launch_bar::{
    compose_for_ui_with_extras, feature_badge_label, flush_sidecars, save_to_steam_with_callback,
    save_to_steam_with_compat, steam_copy_button, steam_sync_status_label,
};

#[cfg(test)]
pub(crate) fn open_close_steam_confirm_for_test(
    line: Option<String>,
    can_close_steam: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let tmp = tempfile::tempdir().expect("temp dir").keep();
    let data = tmp.join("irori");
    let b = irori_ui::backend(cx);
    let settings = b.settings.clone();
    let steam = crate::stores::test_steam_port(irori_steam::SteamStore::with_layout(
        b.bus.clone(),
        Arc::new(move || settings.app()),
        tmp,
        &data,
        irori_steam_api::Endpoints::default(),
    ));
    irori_ui_dialogs::perf::steam_launch_bar::open_close_steam_confirm_dialog(
        steam,
        "620".into(),
        SharedString::new_static("Portal 2"),
        line,
        can_close_steam,
        window,
        cx,
    );
}
