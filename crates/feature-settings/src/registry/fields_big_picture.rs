//! Registry specs for Big Picture settings (hosted under `General -> App`).

use super::options::{BIG_PICTURE_SCALE, IDLE_SCREEN, NAV_SOUNDS};
use super::types::{
    FieldKind::{self, Choice, Text, Toggle},
    FieldSection::General,
    FieldSpec, TextKind, app,
};

const fn bp(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, General, "settings.group.big_picture", k)
}

pub(super) const FIELDS: &[FieldSpec] = &[
    bp(
        "iroriUi.bigPictureScale",
        "settings.field.ui_big_picture_scale.label",
        Choice(BIG_PICTURE_SCALE),
    )
    .tooltip("settings.field.ui_big_picture_scale.tip")
    .keywords(&[
        "big picture",
        "tv",
        "console",
        "zoom",
        "scale",
        "steam deck",
    ]),
    bp(
        "startInConsoleMode",
        "settings.field.start_in_console_mode.label",
        Toggle,
    )
    .tooltip("settings.field.start_in_console_mode.tip")
    .keywords(&["console", "gamepad", "fullscreen", "big picture"]),
    bp(
        "iroriUi.bigPictureInGameMode",
        "settings.field.big_picture_in_game_mode.label",
        Toggle,
    )
    .tooltip("settings.field.big_picture_in_game_mode.tip")
    .keywords(&[
        "steam deck",
        "game mode",
        "gamescope",
        "console",
        "big picture",
    ]),
    bp(
        "iroriUi.bigPictureOnController",
        "settings.field.big_picture_on_controller.label",
        Toggle,
    )
    .tooltip("settings.field.big_picture_on_controller.tip")
    .keywords(&["controller", "gamepad", "console", "big picture", "connect"]),
    bp(
        "iroriUi.bigPictureFullscreen",
        "settings.field.big_picture_fullscreen.label",
        Toggle,
    )
    .tooltip("settings.field.big_picture_fullscreen.help")
    .keywords(&["fullscreen", "window", "console", "big picture"]),
    bp(
        "iroriBigPicture.sounds",
        "settings.field.nav_sounds.label",
        Choice(NAV_SOUNDS),
    )
    .tooltip("settings.field.nav_sounds.help")
    .keywords(&[
        "sound",
        "sounds",
        "audio",
        "beep",
        "navigation",
        "big picture",
    ]),
    bp(
        "iroriBigPicture.soundVolume",
        "settings.field.nav_sound_volume.label",
        Text(TextKind::Number { min: 1, max: 100 }),
    )
    .tooltip("settings.field.nav_sound_volume.help")
    .keywords(&["sound", "volume", "loudness", "big picture"]),
    bp(
        "iroriBigPicture.gameMusic",
        "settings.field.game_music.label",
        Toggle,
    )
    .tooltip("settings.field.game_music.help")
    .keywords(&[
        "music",
        "soundtrack",
        "song",
        "audio",
        "theme",
        "big picture",
    ]),
    bp(
        "iroriBigPicture.musicVolume",
        "settings.field.music_volume.label",
        Text(TextKind::Number { min: 1, max: 100 }),
    )
    .tooltip("settings.field.music_volume.help")
    .keywords(&["music", "volume", "loudness", "big picture"]),
    bp(
        "iroriBigPicture.idleMinutes",
        "settings.field.idle_minutes.label",
        Text(TextKind::Number { min: 0, max: 1440 }),
    )
    .tooltip("settings.field.idle_minutes.help")
    .keywords(&[
        "idle",
        "screensaver",
        "attract",
        "slideshow",
        "dim",
        "big picture",
    ]),
    bp(
        "iroriBigPicture.idleScreen",
        "settings.field.idle_screen.label",
        Choice(IDLE_SCREEN),
    )
    .tooltip("settings.field.idle_screen.tip")
    .keywords(&["idle", "screensaver", "slideshow", "dim", "big picture"]),
];
