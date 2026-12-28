//! Appearance and preview controls in the Menu → Customize subpage.

use gpui_kit::{App, Context};
use irori_ui::models;
use irori_ui_bigpicture::hooks::BpHostSnapshot;
use irori_ui_bigpicture::model::MenuItem;
use irori_ui_bigpicture::overlay_state::update_app_settings;
use irori_ui_bigpicture::row_helpers::cycle_slice;

use super::{QuickAccessDrawer, QuickRow};

impl QuickAccessDrawer {
    pub(super) fn customize_rows(snap: &BpHostSnapshot, cx: &App) -> Vec<QuickRow> {
        let mut rows = Vec::new();
        if snap.menu_items.contains(&MenuItem::Themes) {
            rows.push(QuickRow::Menu(MenuItem::Themes));
        }
        for &item in &snap.menu_items {
            if matches!(item, MenuItem::InterfaceSize(_)) {
                rows.extend([QuickRow::Menu(item), QuickRow::LaunchSplash]);
            }
        }
        rows.extend(Self::ambient_rows(snap, cx));
        rows
    }

    pub(super) fn ambient_rows(snap: &BpHostSnapshot, cx: &App) -> Vec<QuickRow> {
        let mut rows = Vec::new();
        let amb = &models(cx).settings.read(cx).app.ambient_media;
        rows.extend([QuickRow::AmbientScope, QuickRow::AmbientPreviews]);
        if amb.game_previews {
            rows.extend([
                QuickRow::AmbientDelay,
                QuickRow::AmbientStoreTrailers,
                QuickRow::AmbientPreviewVolume,
            ]);
        }
        if amb.scope != irori_settings_schema::settings::AmbientMediaScope::Off {
            rows.push(QuickRow::AmbientMusicVolume);
            if let Some((cat, name)) = snap.active_collection.clone() {
                rows.push(QuickRow::AmbientCollectionMusic(cat, name));
            }
            rows.push(QuickRow::AmbientLibraryMusic);
        }
        rows
    }

    pub(super) fn change_ambient(row: QuickRow, step: isize, cx: &mut Context<Self>) {
        update_app_settings(
            move |app| {
                use irori_settings_schema::settings::{
                    AmbientMediaScope as S, PREVIEW_DELAY_PRESETS_MS,
                };
                let a = &mut app.ambient_media;
                match row {
                    QuickRow::AmbientScope => {
                        const ALL: [S; 4] = [S::Off, S::BigPictureOnly, S::DesktopOnly, S::Both];
                        a.scope = cycle_slice(&ALL, a.scope, step);
                    }
                    QuickRow::AmbientPreviews => a.game_previews = !a.game_previews,
                    QuickRow::AmbientDelay => {
                        let cur = PREVIEW_DELAY_PRESETS_MS
                            .iter()
                            .copied()
                            .find(|d| *d >= a.preview_delay_ms)
                            .unwrap_or(500);
                        a.preview_delay_ms = cycle_slice(&PREVIEW_DELAY_PRESETS_MS, cur, step);
                    }
                    QuickRow::AmbientStoreTrailers => {
                        a.store_trailer_fallback = !a.store_trailer_fallback;
                    }
                    QuickRow::AmbientPreviewVolume => {
                        a.preview_volume =
                            (a.preview_volume as i32 + step as i32 * 5).clamp(0, 100) as u32;
                    }
                    QuickRow::AmbientMusicVolume => {
                        a.music_volume =
                            (a.music_volume as i32 + step as i32 * 5).clamp(0, 100) as u32;
                    }
                    _ => {}
                }
            },
            cx,
        );
        cx.notify();
    }
}
