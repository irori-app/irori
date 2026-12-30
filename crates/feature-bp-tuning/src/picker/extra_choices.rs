//! Quick Access and Install Sheet title/choice builders and appliers.

use gpui_kit::{App, Context, SharedString, Window};
use irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID;
use irori_ui::i18n::t;
use irori_ui_bigpicture::hooks::BpHostAction;
use irori_ui_bigpicture::layout::HomeLayout;
use irori_ui_bigpicture::model::scale_slots;
use irori_ui_bigpicture::quick_types::{
    CONFIRM_BUTTON_ALL, GLYPH_STYLE_ALL, LAUNCH_SPLASH_ALL, NAV_SOUNDS_ALL, STARTUP_INTRO_ALL,
    confirm_button_label, glyph_style_label, launch_splash_value_key, nav_sounds_label,
    startup_intro_value_key,
};
use irori_ui_bigpicture::row_helpers::label_only;

use super::options::{enum_opts, indexed_opts, opt};
use super::*;
use crate::BpTuningView;

fn assign_at<T: Copy>(slot: &mut T, all: &[T], ix: usize) {
    if let Some(&v) = all.get(ix) {
        *slot = v;
    }
}

impl BpTuningView {
    pub(super) fn quick_choice_title(row: QuickChoiceRow) -> SharedString {
        let (key, ph) = match row {
            QuickChoiceRow::AudioOutput => ("bigpicture.menu.sound_output", "output"),
            QuickChoiceRow::InterfaceSize => ("bigpicture.menu.interface_size", "percent"),
            QuickChoiceRow::NavSounds => ("bigpicture.menu.sounds", "sounds"),
            QuickChoiceRow::StartupIntro => ("bigpicture.quick.startup_intro", "value"),
            QuickChoiceRow::LaunchSplash => ("bigpicture.quick.launch_splash", "value"),
            QuickChoiceRow::GlyphStyle => ("bigpicture.quick.glyphs", "value"),
            QuickChoiceRow::ConfirmButton => ("bigpicture.quick.confirm_button", "value"),
            QuickChoiceRow::GameRemapProfile => ("bigpicture.quick.remap_profile", "value"),
            QuickChoiceRow::Layout => return t("bigpicture.editor.layout"),
        };
        label_only(key, ph)
    }

    pub(super) fn quick_choice_options(&self, row: QuickChoiceRow, cx: &App) -> Vec<PickerOption> {
        let app = &irori_ui::models(cx).settings.read(cx).app;
        let snap = self.host.read_snapshot(cx);
        match row {
            QuickChoiceRow::AudioOutput => snap
                .outputs
                .iter()
                .map(|o| opt(SharedString::from(o.name.clone()), o.current))
                .collect(),
            QuickChoiceRow::InterfaceSize => {
                let slots = scale_slots();
                let cur = (!app.ui.big_picture_scale_auto)
                    .then_some(app.ui.big_picture_scale)
                    .map_or(0, |pct| {
                        slots
                            .iter()
                            .position(|s| s.is_some_and(|v| v >= pct))
                            .unwrap_or(slots.len().saturating_sub(1))
                    });
                indexed_opts(
                    slots.into_iter().map(|s| {
                        s.map_or_else(
                            || t("bigpicture.scale.auto"),
                            |pct| format!("{pct}%").into(),
                        )
                    }),
                    cur,
                )
            }
            QuickChoiceRow::NavSounds => {
                enum_opts(&NAV_SOUNDS_ALL, app.big_picture.sounds, nav_sounds_label)
            }
            QuickChoiceRow::StartupIntro => {
                enum_opts(&STARTUP_INTRO_ALL, app.big_picture.startup_intro, |m| {
                    t(startup_intro_value_key(m))
                })
            }
            QuickChoiceRow::LaunchSplash => {
                enum_opts(&LAUNCH_SPLASH_ALL, app.big_picture.launch_splash, |l| {
                    t(launch_splash_value_key(l))
                })
            }
            QuickChoiceRow::GlyphStyle => {
                enum_opts(&GLYPH_STYLE_ALL, app.controller.glyphs, glyph_style_label)
            }
            QuickChoiceRow::ConfirmButton => enum_opts(
                &CONFIRM_BUTTON_ALL,
                app.controller.confirm_button,
                confirm_button_label,
            ),
            QuickChoiceRow::GameRemapProfile => {
                let profiles = &app.controller.game_profiles;
                let cur = match app.controller.active_game_profile.as_deref() {
                    None | Some("") | Some(DEFAULT_GAME_PROFILE_ID) => 0,
                    Some(id) => profiles
                        .iter()
                        .position(|p| p.id == id)
                        .map_or(0, |i| i + 1),
                };
                indexed_opts(
                    std::iter::once(t("bigpicture.quick.remap_default"))
                        .chain(profiles.iter().map(|p| SharedString::from(p.name.clone()))),
                    cur,
                )
            }
            QuickChoiceRow::Layout => {
                enum_opts(&HomeLayout::VISIBLE, snap.layout, HomeLayout::label)
            }
        }
    }

    pub(super) fn apply_quick_choice(
        &mut self,
        row: QuickChoiceRow,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            QuickChoiceRow::AudioOutput => {
                self.host
                    .run_action(BpHostAction::SelectAudioOutputIndex(ix), window, cx);
            }
            QuickChoiceRow::Layout => {
                if let Some(&layout) = HomeLayout::VISIBLE.get(ix) {
                    self.host.set_home_layout(layout, cx);
                }
            }
            _ => {
                let profile_id = (row == QuickChoiceRow::GameRemapProfile)
                    .then(|| {
                        ix.checked_sub(1).and_then(|i| {
                            irori_ui::models(cx)
                                .settings
                                .read(cx)
                                .app
                                .controller
                                .game_profiles
                                .get(i)
                                .map(|p| p.id.clone())
                        })
                    })
                    .flatten();
                self.update_app_settings(
                    move |app| match row {
                        QuickChoiceRow::InterfaceSize => {
                            if let Some(&slot) = scale_slots().get(ix) {
                                app.ui.big_picture_scale_auto = slot.is_none();
                                if let Some(pct) = slot {
                                    app.ui.big_picture_scale = pct;
                                }
                            }
                        }
                        QuickChoiceRow::NavSounds => {
                            assign_at(&mut app.big_picture.sounds, &NAV_SOUNDS_ALL, ix);
                        }
                        QuickChoiceRow::StartupIntro => {
                            assign_at(&mut app.big_picture.startup_intro, &STARTUP_INTRO_ALL, ix);
                        }
                        QuickChoiceRow::LaunchSplash => {
                            assign_at(&mut app.big_picture.launch_splash, &LAUNCH_SPLASH_ALL, ix);
                        }
                        QuickChoiceRow::GlyphStyle => {
                            assign_at(&mut app.controller.glyphs, &GLYPH_STYLE_ALL, ix);
                        }
                        QuickChoiceRow::ConfirmButton => {
                            assign_at(&mut app.controller.confirm_button, &CONFIRM_BUTTON_ALL, ix);
                        }
                        QuickChoiceRow::GameRemapProfile => {
                            app.controller.active_game_profile = profile_id;
                        }
                        QuickChoiceRow::AudioOutput | QuickChoiceRow::Layout => {}
                    },
                    cx,
                );
            }
        }
    }

    pub(super) fn install_choice_title(row: InstallChoiceRow) -> SharedString {
        label_only(
            match row {
                InstallChoiceRow::Platform => "bigpicture.install.platform",
                InstallChoiceRow::Language => "bigpicture.install.language",
                InstallChoiceRow::Branch => "bigpicture.install.branch",
            },
            "value",
        )
    }
}
