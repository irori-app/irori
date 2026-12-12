//! Registry specs for Big Picture settings (hosted under `General -> App`).

use super::options::{BIG_PICTURE_HOLD, BIG_PICTURE_SCALE, IDLE_SCREEN, NAV_SOUNDS};
use super::types::{
    FieldKind::{Choice, Text, Toggle},
    FieldSection::General,
    FieldSpec, TextKind, app,
};

pub(super) const FIELDS: &[FieldSpec] = &[
    app(
        "iroriUi.bigPictureHoldButton",
        "settings.field.big_picture_hold_button.label",
        General,
        "settings.group.big_picture",
        Choice(BIG_PICTURE_HOLD),
    )
    .tooltip("settings.field.big_picture_hold_button.tip")
    .keywords(&[
        "gamepad",
        "controller",
        "hold",
        "start",
        "select",
        "console",
        "big picture",
    ]),
    app(
        "iroriUi.bigPictureScale",
        "settings.field.ui_big_picture_scale.label",
        General,
        "settings.group.big_picture",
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
    app(
        "startInConsoleMode",
        "settings.field.start_in_console_mode.label",
        General,
        "settings.group.big_picture",
        Toggle,
    )
    .tooltip("settings.field.start_in_console_mode.tip")
    .keywords(&["console", "gamepad", "fullscreen", "big picture"]),
    app(
        "iroriUi.bigPictureInGameMode",
        "settings.field.big_picture_in_game_mode.label",
        General,
        "settings.group.big_picture",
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
    app(
        "iroriUi.bigPictureOnController",
        "settings.field.big_picture_on_controller.label",
        General,
        "settings.group.big_picture",
        Toggle,
    )
    .tooltip("settings.field.big_picture_on_controller.tip")
    .keywords(&["controller", "gamepad", "console", "big picture", "connect"]),
    app(
        "iroriUi.bigPictureFullscreen",
        "settings.field.big_picture_fullscreen.label",
        General,
        "settings.group.big_picture",
        Toggle,
    )
    .tooltip("settings.field.big_picture_fullscreen.help")
    .keywords(&["fullscreen", "window", "console", "big picture"]),
    app(
        "iroriBigPicture.sounds",
        "settings.field.nav_sounds.label",
        General,
        "settings.group.big_picture",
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
    app(
        "iroriBigPicture.soundVolume",
        "settings.field.nav_sound_volume.label",
        General,
        "settings.group.big_picture",
        Text(TextKind::Number { min: 1, max: 100 }),
    )
    .tooltip("settings.field.nav_sound_volume.help")
    .keywords(&["sound", "volume", "loudness", "big picture"]),
    app(
        "iroriBigPicture.idleMinutes",
        "settings.field.idle_minutes.label",
        General,
        "settings.group.big_picture",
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
    app(
        "iroriBigPicture.idleScreen",
        "settings.field.idle_screen.label",
        General,
        "settings.group.big_picture",
        Choice(IDLE_SCREEN),
    )
    .tooltip("settings.field.idle_screen.tip")
    .keywords(&["idle", "screensaver", "slideshow", "dim", "big picture"]),
];
