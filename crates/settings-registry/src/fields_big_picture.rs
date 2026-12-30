//! Registry specs for Big Picture settings (hosted under `General -> App`).

use super::options::{
    AMBIENT_MEDIA_SCOPE, BIG_PICTURE_SCALE, BP_BACKDROP_BLUR, BP_BACKDROP_FIT, IDLE_SCREEN,
    NAV_SOUNDS, NEEDS_GAME_PREVIEWS, NEEDS_PREVIEW_SOUND, PREVIEW_DELAY,
};
use super::types::{
    CustomKind,
    FieldKind::{self, Choice, Custom, Text, Toggle},
    FieldSection::General,
    FieldSpec, TextKind, app,
};

const fn bp(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, General, "settings.group.big_picture", k)
}

pub(super) const FIELDS: &[FieldSpec] = &[
    bp(
        "iroriUi.bigPictureLayout",
        "settings.field.bp_layout.label",
        Custom(CustomKind::BigPictureLayout),
    )
    .tooltip("settings.field.bp_layout.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "layout",
        "shelves",
        "cinema",
        "spotlight",
        "wall",
        "carousel",
        "compact",
    ]),
    bp(
        "iroriBigPicture.coverShape",
        "settings.field.bp_cover_shape.label",
        Custom(CustomKind::BigPictureCoverShape),
    )
    .tooltip("settings.field.bp_cover_shape.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "cover",
        "shape",
        "aspect",
        "original",
        "portrait",
        "square",
        "landscape",
        "retro",
    ]),
    bp(
        "iroriUi.bigPictureTheme",
        "settings.field.bp_theme.label",
        Custom(CustomKind::BigPictureTheme),
    )
    .tooltip("settings.field.bp_theme.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "theme",
        "noir",
        "hearth",
        "glacier",
        "palette",
    ]),
    bp(
        "iroriUi.bigPictureAccent",
        "settings.field.bp_accent.label",
        Custom(CustomKind::BigPictureAccent),
    )
    .tooltip("settings.field.bp_accent.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "accent",
        "color",
        "colour",
        "auto",
        "artwork",
    ]),
    bp(
        "iroriBigPicture.expandFocusedCover",
        "settings.field.bp_expand_cover.label",
        Toggle,
    )
    .tooltip("settings.field.bp_expand_cover.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "expand",
        "cover",
        "banner",
        "shelves",
    ]),
    bp(
        "iroriBigPicture.backdropBlur",
        "settings.field.bp_backdrop_blur.label",
        Choice(BP_BACKDROP_BLUR),
    )
    .tooltip("settings.field.bp_backdrop_blur.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "backdrop",
        "background",
        "artwork",
        "blur",
        "soft",
        "crisp",
    ]),
    bp(
        "iroriBigPicture.backdropOpacity",
        "settings.field.bp_backdrop_opacity.label",
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.bp_backdrop_opacity.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "backdrop",
        "background",
        "artwork",
        "opacity",
        "dim",
        "fade",
    ]),
    bp(
        "iroriBigPicture.backdropFit",
        "settings.field.bp_backdrop_fit.label",
        Choice(BP_BACKDROP_FIT),
    )
    .tooltip("settings.field.bp_backdrop_fit.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "backdrop",
        "background",
        "artwork",
        "fit",
        "crop",
        "wide",
        "hero",
        "steamgriddb",
    ]),
    bp(
        "iroriUi.bigPictureScale",
        "settings.field.ui_big_picture_scale.label",
        Choice(BIG_PICTURE_SCALE),
    )
    .tooltip("settings.field.ui_big_picture_scale.tip")
    .keywords(&[
        "big screen",
        "big picture",
        "tv",
        "console",
        "zoom",
        "scale",
        "steam deck",
    ]),
    bp(
        "iroriUi.bigPictureHoldButton",
        "settings.overlay.open_with",
        Choice(super::options::BIG_SCREEN_TRIGGER),
    )
    .tooltip("settings.overlay.open_with_tip")
    .keywords(&[
        "controller",
        "gamepad",
        "shortcut",
        "big screen",
        "guide",
        "menu",
        "hold",
        "start",
        "select",
        "segurar",
        "atalho",
        "controle",
    ]),
    bp(
        "panel.steam-guide-overlay",
        "settings.big_screen.steam_guide_overlay.label",
        super::types::FieldKind::Panel(super::types::PanelKind::SteamGuideOverlay),
    )
    .keywords(&[
        "steam",
        "home",
        "guide",
        "overlay",
        "big screen",
        "big picture",
        "controller",
        "gamepad",
    ]),
    bp(
        "iroriOverlay.toggleTrigger",
        "settings.big_screen.open_overlay",
        Choice(super::options::OVERLAY_TRIGGER),
    )
    .keywords(&["overlay", "guide", "big screen", "atalho", "sobreposição"]),
    bp(
        "startInConsoleMode",
        "settings.field.start_in_console_mode.label",
        Toggle,
    )
    .tooltip("settings.field.start_in_console_mode.tip")
    .keywords(&[
        "console",
        "gamepad",
        "fullscreen",
        "big screen",
        "big picture",
    ]),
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
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriUi.bigPictureOnController",
        "settings.field.big_picture_on_controller.label",
        Toggle,
    )
    .tooltip("settings.field.big_picture_on_controller.tip")
    .keywords(&[
        "controller",
        "gamepad",
        "console",
        "big screen",
        "big picture",
        "connect",
    ]),
    bp(
        "iroriUi.bigPictureFullscreen",
        "settings.field.big_picture_fullscreen.label",
        Toggle,
    )
    .tooltip("settings.field.big_picture_fullscreen.help")
    .keywords(&[
        "fullscreen",
        "window",
        "console",
        "big screen",
        "big picture",
    ]),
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
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriBigPicture.soundVolume",
        "settings.field.nav_sound_volume.label",
        Text(TextKind::Number { min: 1, max: 100 }),
    )
    .tooltip("settings.field.nav_sound_volume.help")
    .keywords(&["sound", "volume", "loudness", "big screen", "big picture"]),
    bp(
        "iroriBigPicture.customSoundPack",
        "settings.field.bp_sound_pack.label",
        Custom(CustomKind::BigPictureSoundPack),
    )
    .tooltip("settings.field.bp_sound_pack.tip")
    .keywords(&[
        "sound",
        "pack",
        "audioloader",
        "wav",
        "custom",
        "big screen",
        "big picture",
    ]),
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
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriBigPicture.idleScreen",
        "settings.field.idle_screen.label",
        Choice(IDLE_SCREEN),
    )
    .tooltip("settings.field.idle_screen.tip")
    .keywords(&[
        "idle",
        "screensaver",
        "slideshow",
        "dim",
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriAmbientMedia.scope",
        "settings.field.ambient_scope.label",
        Choice(AMBIENT_MEDIA_SCOPE),
    )
    .tooltip("settings.field.ambient_scope.tip")
    .keywords(&[
        "music",
        "ambient",
        "preview",
        "audio",
        "big screen",
        "big picture",
        "desktop",
    ]),
    bp(
        "iroriAmbientMedia.gamePreviews",
        "settings.field.game_previews.label",
        Toggle,
    )
    .tooltip("settings.field.game_previews.tip")
    .keywords(&[
        "video",
        "preview videos",
        "vídeos de prévia",
        "preview",
        "hover",
        "autoplay",
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriAmbientMedia.previewDelayMs",
        "settings.field.preview_delay.label",
        Choice(PREVIEW_DELAY),
    )
    .requires(NEEDS_GAME_PREVIEWS)
    .tooltip("settings.field.preview_delay.tip")
    .keywords(&[
        "preview",
        "delay",
        "wait",
        "hover",
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriAmbientMedia.storeTrailerFallback",
        "settings.field.store_trailers.label",
        Toggle,
    )
    .requires(NEEDS_GAME_PREVIEWS)
    .tooltip("settings.field.store_trailers.tip")
    .keywords(&[
        "trailer",
        "store",
        "steam",
        "preview",
        "video",
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriAmbientMedia.previewSound",
        "settings.field.preview_sound.label",
        Toggle,
    )
    .requires(NEEDS_GAME_PREVIEWS)
    .tooltip("settings.field.preview_sound.tip")
    .keywords(&[
        "preview",
        "sound",
        "audio",
        "mute",
        "big screen",
        "big picture",
    ]),
    bp(
        "iroriAmbientMedia.previewVolume",
        "settings.field.preview_volume.label",
        Custom(CustomKind::Percent),
    )
    .requires(NEEDS_PREVIEW_SOUND)
    .tooltip("settings.field.preview_volume.tip")
    .keywords(&["preview", "volume", "audio", "big screen", "big picture"]),
    bp(
        "iroriAmbientMedia.collectionMusic",
        "settings.field.collection_music.label",
        Toggle,
    )
    .tooltip("settings.field.collection_music.tip")
    .keywords(&["collection", "music", "bgm", "ost", "audio"]),
    bp(
        "iroriAmbientMedia.themeMusic",
        "settings.field.theme_music.label",
        Toggle,
    )
    .tooltip("settings.field.theme_music.tip")
    .keywords(&["theme", "music", "game", "bgm", "ost", "audio"]),
    bp(
        "iroriAmbientMedia.musicVolume",
        "settings.field.music_volume.label",
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.music_volume.tip")
    .keywords(&["music", "volume", "bgm", "ost", "audio"]),
];
