//! Quick Access, Theme Editor, and Install Sheet choice option builders and appliers.

use gpui_kit::{App, Context, SharedString, Window};
use irori_core::big_picture_prefs::{NavSounds, StartupIntroMode};
use irori_core::controller_prefs::{ConfirmButton, DEFAULT_GAME_PROFILE_ID, GlyphStyle};
use irori_ui::i18n::t;

use super::super::BigPictureView;
use super::super::editor::{BACKDROP_KINDS, EditorRow, accent_options};
use super::super::sound::Outputs;
use crate::layout::HomeLayout;
use crate::model::scale_slots;
use crate::quick_access::startup_intro_value_key;
use crate::theme::store::ThemeRef;
use crate::theme::{ShelfKind, gallery};

use super::*;

impl BigPictureView {
    pub(super) fn quick_choice_title(row: QuickChoiceRow) -> SharedString {
        match row {
            QuickChoiceRow::AudioOutput => {
                picker_label_only("bigpicture.menu.sound_output", "output")
            }
            QuickChoiceRow::InterfaceSize => {
                picker_label_only("bigpicture.menu.interface_size", "percent")
            }
            QuickChoiceRow::NavSounds => picker_label_only("bigpicture.menu.sounds", "sounds"),
            QuickChoiceRow::StartupIntro => {
                picker_label_only("bigpicture.quick.startup_intro", "value")
            }
            QuickChoiceRow::GlyphStyle => picker_label_only("bigpicture.quick.glyphs", "value"),
            QuickChoiceRow::ConfirmButton => {
                picker_label_only("bigpicture.quick.confirm_button", "value")
            }
            QuickChoiceRow::GameRemapProfile => {
                picker_label_only("bigpicture.quick.remap_profile", "value")
            }
            QuickChoiceRow::Layout => t("bigpicture.editor.layout"),
        }
    }

    pub(super) fn quick_choice_initial_index(&self, row: QuickChoiceRow, cx: &App) -> usize {
        let app = &irori_ui::models(cx).settings.read(cx).app;
        match row {
            QuickChoiceRow::AudioOutput => match &self.outputs {
                Outputs::Ready(list) => list.iter().position(|o| o.current).unwrap_or(0),
                _ => 0,
            },
            QuickChoiceRow::InterfaceSize => {
                let cur = (!app.ui.big_picture_scale_auto).then_some(app.ui.big_picture_scale);
                let slots = scale_slots();
                match cur {
                    None => 0,
                    Some(pct) => slots
                        .iter()
                        .position(|s| s.is_some_and(|v| v >= pct))
                        .unwrap_or(slots.len().saturating_sub(1)),
                }
            }
            QuickChoiceRow::NavSounds => [NavSounds::Off, NavSounds::Soft, NavSounds::Classic]
                .iter()
                .position(|s| *s == app.big_picture.sounds)
                .unwrap_or(0),
            QuickChoiceRow::StartupIntro => [
                StartupIntroMode::VoiceAndChime,
                StartupIntroMode::ChimeOnly,
                StartupIntroMode::VisualOnly,
                StartupIntroMode::Off,
            ]
            .iter()
            .position(|m| *m == app.big_picture.startup_intro)
            .unwrap_or(0),
            QuickChoiceRow::GlyphStyle => [
                GlyphStyle::Auto,
                GlyphStyle::Xbox,
                GlyphStyle::PlayStation,
                GlyphStyle::Nintendo,
            ]
            .iter()
            .position(|g| *g == app.controller.glyphs)
            .unwrap_or(0),
            QuickChoiceRow::ConfirmButton => [
                ConfirmButton::Auto,
                ConfirmButton::South,
                ConfirmButton::East,
            ]
            .iter()
            .position(|c| *c == app.controller.confirm_button)
            .unwrap_or(0),
            QuickChoiceRow::GameRemapProfile => {
                let cur = match app.controller.active_game_profile.as_deref() {
                    None | Some("") | Some(DEFAULT_GAME_PROFILE_ID) => None,
                    Some(id) => Some(id),
                };
                match cur {
                    None => 0,
                    Some(id) => app
                        .controller
                        .game_profiles
                        .iter()
                        .position(|p| p.id == id)
                        .map_or(0, |i| i + 1),
                }
            }
            QuickChoiceRow::Layout => HomeLayout::VISIBLE
                .iter()
                .position(|l| *l == self.look.layout)
                .unwrap_or(0),
        }
    }

    pub(super) fn quick_choice_options(&self, row: QuickChoiceRow, cx: &App) -> Vec<PickerOption> {
        let cur_ix = self.quick_choice_initial_index(row, cx);
        let simple = |ix: usize, label: SharedString| PickerOption {
            label,
            subtitle: None,
            badge: None,
            dot: None,
            selected: ix == cur_ix,
            locked: false,
        };
        match row {
            QuickChoiceRow::AudioOutput => match &self.outputs {
                Outputs::Ready(list) => list
                    .iter()
                    .enumerate()
                    .map(|(ix, out)| simple(ix, SharedString::from(out.name.clone())))
                    .collect(),
                _ => Vec::new(),
            },
            QuickChoiceRow::InterfaceSize => scale_slots()
                .into_iter()
                .enumerate()
                .map(|(ix, slot)| {
                    let label = match slot {
                        None => t("bigpicture.scale.auto"),
                        Some(pct) => SharedString::from(format!("{pct}%")),
                    };
                    simple(ix, label)
                })
                .collect(),
            QuickChoiceRow::NavSounds => [
                t("bigpicture.sounds.off"),
                t("bigpicture.sounds.soft"),
                t("bigpicture.sounds.classic"),
            ]
            .into_iter()
            .enumerate()
            .map(|(ix, l)| simple(ix, l))
            .collect(),
            QuickChoiceRow::StartupIntro => [
                StartupIntroMode::VoiceAndChime,
                StartupIntroMode::ChimeOnly,
                StartupIntroMode::VisualOnly,
                StartupIntroMode::Off,
            ]
            .into_iter()
            .enumerate()
            .map(|(ix, mode)| simple(ix, t(startup_intro_value_key(mode))))
            .collect(),
            QuickChoiceRow::GlyphStyle => [
                t("bigpicture.quick.glyph_auto"),
                SharedString::new_static("Xbox"),
                SharedString::new_static("PlayStation"),
                SharedString::new_static("Nintendo"),
            ]
            .into_iter()
            .enumerate()
            .map(|(ix, l)| simple(ix, l))
            .collect(),
            QuickChoiceRow::ConfirmButton => [
                t("bigpicture.perf.auto"),
                t("bigpicture.quick.confirm_south"),
                t("bigpicture.quick.confirm_east"),
            ]
            .into_iter()
            .enumerate()
            .map(|(ix, l)| simple(ix, l))
            .collect(),
            QuickChoiceRow::GameRemapProfile => {
                let profiles = &irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .controller
                    .game_profiles;
                let mut opts = vec![simple(0, t("bigpicture.quick.remap_default"))];
                for (i, p) in profiles.iter().enumerate() {
                    opts.push(simple(i + 1, SharedString::from(p.name.clone())));
                }
                opts
            }
            QuickChoiceRow::Layout => HomeLayout::VISIBLE
                .into_iter()
                .enumerate()
                .map(|(ix, l)| simple(ix, l.label()))
                .collect(),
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
                self.select_output_index(ix, window, cx);
            }
            QuickChoiceRow::InterfaceSize => {
                if let Some(&slot) = scale_slots().get(ix) {
                    self.update_app_settings(
                        move |app| match slot {
                            None => app.ui.big_picture_scale_auto = true,
                            Some(pct) => {
                                app.ui.big_picture_scale_auto = false;
                                app.ui.big_picture_scale = pct;
                            }
                        },
                        cx,
                    );
                }
            }
            QuickChoiceRow::NavSounds => {
                const ALL: [NavSounds; 3] = [NavSounds::Off, NavSounds::Soft, NavSounds::Classic];
                if let Some(&next) = ALL.get(ix) {
                    self.update_app_settings(move |app| app.big_picture.sounds = next, cx);
                }
            }
            QuickChoiceRow::StartupIntro => {
                const ALL: [StartupIntroMode; 4] = [
                    StartupIntroMode::VoiceAndChime,
                    StartupIntroMode::ChimeOnly,
                    StartupIntroMode::VisualOnly,
                    StartupIntroMode::Off,
                ];
                if let Some(&next) = ALL.get(ix) {
                    self.update_app_settings(move |app| app.big_picture.startup_intro = next, cx);
                }
            }
            QuickChoiceRow::GlyphStyle => {
                const ALL: [GlyphStyle; 4] = [
                    GlyphStyle::Auto,
                    GlyphStyle::Xbox,
                    GlyphStyle::PlayStation,
                    GlyphStyle::Nintendo,
                ];
                if let Some(&next) = ALL.get(ix) {
                    self.update_app_settings(move |app| app.controller.glyphs = next, cx);
                }
            }
            QuickChoiceRow::ConfirmButton => {
                const ALL: [ConfirmButton; 3] = [
                    ConfirmButton::Auto,
                    ConfirmButton::South,
                    ConfirmButton::East,
                ];
                if let Some(&next) = ALL.get(ix) {
                    self.update_app_settings(move |app| app.controller.confirm_button = next, cx);
                }
            }
            QuickChoiceRow::GameRemapProfile => {
                let next_id = if ix == 0 {
                    None
                } else {
                    irori_ui::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .controller
                        .game_profiles
                        .get(ix - 1)
                        .map(|p| p.id.clone())
                };
                self.update_app_settings(
                    move |app| app.controller.active_game_profile = next_id,
                    cx,
                );
            }
            QuickChoiceRow::Layout => {
                if let Some(&layout) = HomeLayout::VISIBLE.get(ix) {
                    self.set_home_layout(layout, cx);
                }
            }
        }
    }

    pub(super) fn editor_choice_initial_index(&self, row: EditorRow) -> usize {
        let Some(editor) = self.look.editor.as_ref() else {
            return 0;
        };
        match row {
            EditorRow::Layout => HomeLayout::VISIBLE
                .iter()
                .position(|l| *l == editor.layout)
                .unwrap_or(0),
            EditorRow::Theme => self
                .look
                .choices()
                .iter()
                .position(|c| *c == editor.source)
                .unwrap_or(0),
            EditorRow::Accent => accent_options()
                .iter()
                .position(|a| *a == editor.accent_override)
                .unwrap_or(0),
            EditorRow::Backdrop => BACKDROP_KINDS
                .iter()
                .position(|k| *k == editor.draft.background.kind())
                .unwrap_or(0),
            EditorRow::HomeShelves | EditorRow::Reset | EditorRow::Delete => 0,
        }
    }

    pub(super) fn editor_choice_options(&self, row: EditorRow) -> Vec<PickerOption> {
        let cur_ix = self.editor_choice_initial_index(row);
        match row {
            EditorRow::Layout => HomeLayout::VISIBLE
                .into_iter()
                .enumerate()
                .map(|(ix, layout)| {
                    let subtitle = Some(t(match layout {
                        HomeLayout::Cinema => "bigpicture.editor.layout_cinema_desc",
                        HomeLayout::Shelves => "bigpicture.editor.layout_shelves_desc",
                        HomeLayout::Wall => "bigpicture.editor.layout_wall_desc",
                        HomeLayout::Compact => "bigpicture.editor.layout_compact_desc",
                        HomeLayout::Spotlight | HomeLayout::Carousel => {
                            "bigpicture.editor.layout_cinema_desc"
                        }
                    }));
                    PickerOption {
                        label: layout.label(),
                        subtitle,
                        badge: None,
                        dot: None,
                        selected: ix == cur_ix,
                        locked: false,
                    }
                })
                .collect(),
            EditorRow::Theme => self
                .look
                .choices()
                .into_iter()
                .enumerate()
                .map(|(ix, choice)| {
                    let theme = self.look.find(&choice);
                    let (label, subtitle) = match &choice {
                        ThemeRef::BuiltIn(id) if id == gallery::DEFAULT_ID => (
                            t("bigpicture.editor.scheme_follow_app"),
                            Some(t("bigpicture.editor.scheme_follow_app_desc")),
                        ),
                        ThemeRef::BuiltIn(id) => {
                            let label = theme
                                .as_ref()
                                .map(|th| SharedString::from(th.name.clone()))
                                .unwrap_or_else(|| SharedString::from(id.clone()));
                            let sub = match id.as_str() {
                                "noir" => Some(t("bigpicture.editor.scheme_noir_desc")),
                                "hearth" => Some(t("bigpicture.editor.scheme_hearth_desc")),
                                "glacier" => Some(t("bigpicture.editor.scheme_glacier_desc")),
                                _ => None,
                            };
                            (label, sub)
                        }
                        ThemeRef::User(_) => (
                            theme
                                .as_ref()
                                .map(|th| SharedString::from(th.name.clone()))
                                .unwrap_or_else(|| SharedString::from(choice.setting())),
                            None,
                        ),
                    };
                    let dot = theme
                        .as_ref()
                        .and_then(|th| th.palette.accent.or(th.palette.background))
                        .map(|a| a.hsla());
                    PickerOption {
                        label,
                        subtitle,
                        badge: None,
                        dot,
                        selected: ix == cur_ix,
                        locked: false,
                    }
                })
                .collect(),
            EditorRow::Accent => accent_options()
                .into_iter()
                .enumerate()
                .map(|(ix, opt)| PickerOption {
                    label: match opt {
                        None => t("bigpicture.editor.color_default"),
                        Some(rgb) => SharedString::from(rgb.hex()),
                    },
                    subtitle: None,
                    badge: None,
                    dot: opt.map(|rgb| rgb.hsla()),
                    selected: ix == cur_ix,
                    locked: false,
                })
                .collect(),
            EditorRow::Backdrop => BACKDROP_KINDS
                .into_iter()
                .enumerate()
                .map(|(ix, kind)| {
                    let key = match kind {
                        "gradient" => "bigpicture.theme.background.gradient",
                        "solid" => "bigpicture.theme.background.solid",
                        _ => "bigpicture.theme.background.art",
                    };
                    PickerOption {
                        label: t(key),
                        subtitle: None,
                        badge: None,
                        dot: None,
                        selected: ix == cur_ix,
                        locked: false,
                    }
                })
                .collect(),
            EditorRow::HomeShelves => {
                let enabled = self
                    .look
                    .editor
                    .as_ref()
                    .map(|e| e.draft.shelves.as_slice())
                    .unwrap_or(&[]);
                ShelfKind::PRIMARY
                    .into_iter()
                    .map(|kind| PickerOption {
                        label: kind.label(),
                        subtitle: None,
                        badge: None,
                        dot: None,
                        selected: enabled.contains(&kind),
                        locked: false,
                    })
                    .collect()
            }
            EditorRow::Reset | EditorRow::Delete => Vec::new(),
        }
    }

    pub(super) fn install_choice_title(row: InstallChoiceRow) -> SharedString {
        match row {
            InstallChoiceRow::Platform => picker_label_only("bigpicture.install.platform", "value"),
            InstallChoiceRow::Language => picker_label_only("bigpicture.install.language", "value"),
            InstallChoiceRow::Branch => picker_label_only("bigpicture.install.branch", "value"),
        }
    }

    pub(super) fn install_choice_initial_index(&self, row: InstallChoiceRow) -> usize {
        let Some(sheet) = self.install_sheet.as_ref() else {
            return 0;
        };
        match row {
            InstallChoiceRow::Platform => sheet
                .platforms
                .iter()
                .position(|p| *p == sheet.platform)
                .unwrap_or(0),
            InstallChoiceRow::Language => sheet.language_ix,
            InstallChoiceRow::Branch => sheet.branch_ix,
        }
    }

    pub(super) fn install_choice_options(&self, row: InstallChoiceRow) -> Vec<PickerOption> {
        let Some(sheet) = self.install_sheet.as_ref() else {
            return Vec::new();
        };
        let cur_ix = self.install_choice_initial_index(row);
        let simple = |ix: usize, label: SharedString| PickerOption {
            label,
            subtitle: None,
            badge: None,
            dot: None,
            selected: ix == cur_ix,
            locked: false,
        };
        match row {
            InstallChoiceRow::Platform => sheet
                .platforms
                .iter()
                .enumerate()
                .map(|(ix, p)| simple(ix, SharedString::new_static(p.label())))
                .collect(),
            InstallChoiceRow::Language => sheet
                .info
                .as_ref()
                .map(|inf| {
                    inf.languages
                        .iter()
                        .enumerate()
                        .map(|(ix, lang)| simple(ix, SharedString::from(lang.clone())))
                        .collect()
                })
                .unwrap_or_default(),
            InstallChoiceRow::Branch => sheet
                .info
                .as_ref()
                .map(|inf| {
                    inf.branches
                        .iter()
                        .enumerate()
                        .map(|(ix, br)| simple(ix, SharedString::from(br.clone())))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}
