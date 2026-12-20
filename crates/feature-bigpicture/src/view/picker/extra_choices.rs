//! Quick Access, Theme Editor, and Install Sheet choice option builders and appliers.

use gpui_kit::{App, Context, SharedString, Window};
use irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID;
use irori_ui::i18n::t;

use super::super::BigPictureView;
use super::super::editor::{BACKDROP_KINDS, EditorRow, accent_options};
use super::super::row_helpers::{label_only, slice_index};
use super::super::sound::Outputs;
use super::options::{enum_opts, indexed_opts, opt, opt_dot, opt_sub};
use crate::layout::HomeLayout;
use crate::model::scale_slots;
use crate::quick_access::{
    CONFIRM_BUTTON_ALL, GLYPH_STYLE_ALL, LAUNCH_SPLASH_ALL, NAV_SOUNDS_ALL, STARTUP_INTRO_ALL,
    confirm_button_label, glyph_style_label, launch_splash_value_key, nav_sounds_label,
    startup_intro_value_key,
};
use crate::theme::store::ThemeRef;
use crate::theme::{ShelfKind, gallery};

use super::*;

fn assign_at<T: Copy>(slot: &mut T, all: &[T], ix: usize) {
    if let Some(&v) = all.get(ix) {
        *slot = v;
    }
}

impl BigPictureView {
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
        match row {
            QuickChoiceRow::AudioOutput => match &self.outputs {
                Outputs::Ready(list) => list
                    .iter()
                    .map(|o| opt(SharedString::from(o.name.clone()), o.current))
                    .collect(),
                _ => Vec::new(),
            },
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
                enum_opts(&HomeLayout::VISIBLE, self.look.layout, HomeLayout::label)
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
            QuickChoiceRow::AudioOutput => self.select_output_index(ix, window, cx),
            QuickChoiceRow::Layout => {
                if let Some(&layout) = HomeLayout::VISIBLE.get(ix) {
                    self.set_home_layout(layout, cx);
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

    pub(super) fn editor_choice_options(&self, row: EditorRow) -> Vec<PickerOption> {
        let Some(editor) = self.look.editor.as_ref() else {
            return Vec::new();
        };
        match row {
            EditorRow::Layout => HomeLayout::VISIBLE
                .into_iter()
                .map(|layout| {
                    let key = match layout {
                        HomeLayout::Shelves => "bigpicture.editor.layout_shelves_desc",
                        HomeLayout::Wall => "bigpicture.editor.layout_wall_desc",
                        HomeLayout::Compact => "bigpicture.editor.layout_compact_desc",
                        _ => "bigpicture.editor.layout_cinema_desc",
                    };
                    opt_sub(layout.label(), Some(t(key)), layout == editor.layout)
                })
                .collect(),
            EditorRow::Theme => self
                .look
                .choices()
                .into_iter()
                .map(|choice| {
                    let theme = self.look.find(&choice);
                    let name = theme
                        .as_ref()
                        .map(|th| SharedString::from(th.name.clone()))
                        .unwrap_or_else(|| SharedString::from(choice.setting()));
                    let (label, sub) = match &choice {
                        ThemeRef::BuiltIn(id) if id == gallery::DEFAULT_ID => (
                            t("bigpicture.editor.scheme_follow_app"),
                            Some(t("bigpicture.editor.scheme_follow_app_desc")),
                        ),
                        ThemeRef::BuiltIn(id) => (
                            name,
                            match id.as_str() {
                                "noir" => Some(t("bigpicture.editor.scheme_noir_desc")),
                                "hearth" => Some(t("bigpicture.editor.scheme_hearth_desc")),
                                "glacier" => Some(t("bigpicture.editor.scheme_glacier_desc")),
                                _ => None,
                            },
                        ),
                        ThemeRef::User(_) => (name, None),
                    };
                    let dot = theme
                        .as_ref()
                        .and_then(|th| th.palette.accent.or(th.palette.background))
                        .map(|a| a.hsla());
                    opt_dot(label, dot, sub, choice == editor.source)
                })
                .collect(),
            EditorRow::Accent => accent_options()
                .into_iter()
                .map(|rgb_opt| {
                    let label = rgb_opt.map_or_else(
                        || t("bigpicture.editor.color_default"),
                        |rgb| SharedString::from(rgb.hex()),
                    );
                    opt_dot(
                        label,
                        rgb_opt.map(|rgb| rgb.hsla()),
                        None,
                        rgb_opt == editor.accent_override,
                    )
                })
                .collect(),
            EditorRow::Backdrop => indexed_opts(
                BACKDROP_KINDS.into_iter().map(|kind| {
                    t(match kind {
                        "gradient" => "bigpicture.theme.background.gradient",
                        "solid" => "bigpicture.theme.background.solid",
                        _ => "bigpicture.theme.background.art",
                    })
                }),
                slice_index(&BACKDROP_KINDS, &editor.draft.background.kind()),
            ),
            EditorRow::HomeShelves => ShelfKind::PRIMARY
                .into_iter()
                .map(|kind| opt(kind.label(), editor.draft.shelves.contains(&kind)))
                .collect(),
            EditorRow::Reset | EditorRow::Delete => Vec::new(),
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

    pub(super) fn install_choice_options(&self, row: InstallChoiceRow) -> Vec<PickerOption> {
        let Some(sheet) = self.install_sheet.as_ref() else {
            return Vec::new();
        };
        match row {
            InstallChoiceRow::Platform => enum_opts(&sheet.platforms, sheet.platform, |p| {
                SharedString::new_static(p.label())
            }),
            InstallChoiceRow::Language | InstallChoiceRow::Branch => sheet
                .info
                .as_ref()
                .map(|inf| {
                    let (list, cur) = if row == InstallChoiceRow::Language {
                        (&inf.languages, sheet.language_ix)
                    } else {
                        (&inf.branches, sheet.branch_ix)
                    };
                    indexed_opts(list.iter().map(|s| SharedString::from(s.clone())), cur)
                })
                .unwrap_or_default(),
        }
    }
}
