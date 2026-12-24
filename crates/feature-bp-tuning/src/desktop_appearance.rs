//! Ludic visual Big Picture appearance controls for Desktop
//! `Settings -> App -> Big Picture`, sharing pure-GPUI preview cards from
//! `irori_ui::components::bp_layout_preview`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement as _, PathPromptOptions, Rgba, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, Pill, PillTone, bp_accent_swatch, bp_cover_shape_card,
    bp_layout_card, bp_look_card, bp_theme_card,
};
use irori_ui::hooks::{BpAppearanceField, SettingsWriteFn};
use irori_ui::i18n::t;
use irori_ui::models;
use serde_json::Value;

const BP_LAYOUTS: &[(&str, &str)] = &[
    ("cinema", "settings.bp.layout.cinema"),
    ("shelves", "settings.bp.layout.shelves"),
    ("showcase", "settings.bp.layout.showcase"),
    ("dock", "settings.bp.layout.dock"),
    ("crossbar", "settings.bp.layout.crossbar"),
    ("tiles", "settings.bp.layout.tiles"),
    ("wall", "settings.bp.layout.wall"),
    ("compact", "settings.bp.layout.compact"),
];

const BP_COVER_SHAPES: &[(&str, &str)] = &[
    ("auto", "settings.bp.cover_shape.auto"),
    ("portrait", "settings.bp.cover_shape.portrait"),
    ("square", "settings.bp.cover_shape.square"),
    ("landscape", "settings.bp.cover_shape.landscape"),
];

struct ThemeCardSpec {
    id: &'static str,
    label_key: &'static str,
    bg: Option<[u8; 3]>,
    surface: Option<[u8; 3]>,
    accent: Option<[u8; 3]>,
}

const BP_THEMES: &[ThemeCardSpec] = &[
    ThemeCardSpec {
        id: "",
        label_key: "settings.bp.theme.follow_app",
        bg: None,
        surface: None,
        accent: None,
    },
    ThemeCardSpec {
        id: "builtin:noir",
        label_key: "settings.bp.theme.noir",
        bg: Some([0x0a, 0x0b, 0x0e]),
        surface: Some([0x14, 0x16, 0x1c]),
        accent: Some([0xe5, 0xe7, 0xeb]),
    },
    ThemeCardSpec {
        id: "builtin:hearth",
        label_key: "settings.bp.theme.hearth",
        bg: Some([0x17, 0x11, 0x0d]),
        surface: Some([0x24, 0x1b, 0x14]),
        accent: Some([0xe6, 0x93, 0x45]),
    },
    ThemeCardSpec {
        id: "builtin:glacier",
        label_key: "settings.bp.theme.glacier",
        bg: Some([0x0d, 0x15, 0x1e]),
        surface: Some([0x16, 0x22, 0x30]),
        accent: Some([0x5a, 0xc8, 0xfa]),
    },
];

fn rgb_hsla([r, g, b]: [u8; 3]) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
    .into()
}

fn accent_hue_hex(ix: usize) -> (String, Hsla) {
    let h = ((ix as f32 * 30.0 + 10.0) % 360.0) / 360.0;
    let rgba = Hsla {
        h,
        s: 0.85,
        l: 0.60,
        a: 1.0,
    }
    .to_rgb();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    (format!("#{r:02x}{g:02x}{b:02x}"), rgba.into())
}

struct DesktopLookSpec {
    wireframe: &'static str,
    label_key: &'static str,
    desc_key: &'static str,
    layout: &'static str,
    cover_shape: &'static str,
    theme: &'static str,
    auto_accent: bool,
    expand_cover: bool,
    sounds: &'static str,
    tint: Option<[u8; 3]>,
    accent: Option<[u8; 3]>,
}

const BP_LOOKS: &[DesktopLookSpec] = &[
    DesktopLookSpec {
        wireframe: "cinema",
        label_key: "settings.bp.look.cinema",
        desc_key: "settings.bp.look.cinema_desc",
        layout: "cinema",
        cover_shape: "landscape",
        theme: "builtin:noir",
        auto_accent: true,
        expand_cover: false,
        sounds: "soft",
        tint: Some([0x0a, 0x0b, 0x10]),
        accent: Some([0xff, 0x7b, 0x3b]),
    },
    DesktopLookSpec {
        wireframe: "showcase",
        label_key: "settings.bp.look.showcase",
        desc_key: "settings.bp.look.showcase_desc",
        layout: "showcase",
        cover_shape: "square",
        theme: "builtin:noir",
        auto_accent: true,
        expand_cover: false,
        sounds: "soft",
        tint: Some([0x0b, 0x10, 0x1a]),
        accent: Some([0x5a, 0xc8, 0xfa]),
    },
    DesktopLookSpec {
        wireframe: "dock",
        label_key: "settings.bp.look.dock",
        desc_key: "settings.bp.look.dock_desc",
        layout: "dock",
        cover_shape: "square",
        theme: "builtin:glacier",
        auto_accent: true,
        expand_cover: false,
        sounds: "soft",
        tint: Some([0x0f, 0x17, 0x22]),
        accent: Some([0x4c, 0xc9, 0xf0]),
    },
    DesktopLookSpec {
        wireframe: "crossbar",
        label_key: "settings.bp.look.crossbar",
        desc_key: "settings.bp.look.crossbar_desc",
        layout: "crossbar",
        cover_shape: "portrait",
        theme: "builtin:noir",
        auto_accent: true,
        expand_cover: false,
        sounds: "classic",
        tint: Some([0x0c, 0x0f, 0x18]),
        accent: Some([0x93, 0xc5, 0xfd]),
    },
    DesktopLookSpec {
        wireframe: "tiles",
        label_key: "settings.bp.look.tiles",
        desc_key: "settings.bp.look.tiles_desc",
        layout: "tiles",
        cover_shape: "landscape",
        theme: "",
        auto_accent: false,
        expand_cover: false,
        sounds: "soft",
        tint: None,
        accent: Some([0x22, 0xc5, 0x5e]),
    },
    DesktopLookSpec {
        wireframe: "shelves_hero",
        label_key: "settings.bp.look.console",
        desc_key: "settings.bp.look.console_desc",
        layout: "shelves",
        cover_shape: "portrait",
        theme: "",
        auto_accent: true,
        expand_cover: true,
        sounds: "soft",
        tint: None,
        accent: Some([0x63, 0x9b, 0xff]),
    },
    DesktopLookSpec {
        wireframe: "shelves_retro",
        label_key: "settings.bp.look.retro",
        desc_key: "settings.bp.look.retro_desc",
        layout: "shelves",
        cover_shape: "auto",
        theme: "builtin:hearth",
        auto_accent: false,
        expand_cover: false,
        sounds: "classic",
        tint: Some([0x16, 0x11, 0x0e]),
        accent: Some([0xe6, 0x93, 0x45]),
    },
    DesktopLookSpec {
        wireframe: "compact",
        label_key: "settings.bp.look.handheld",
        desc_key: "settings.bp.look.handheld_desc",
        layout: "compact",
        cover_shape: "portrait",
        theme: "builtin:glacier",
        auto_accent: false,
        expand_cover: false,
        sounds: "soft",
        tint: Some([0x0d, 0x15, 0x1d]),
        accent: Some([0x5a, 0xc8, 0xfa]),
    },
];

fn parse_hex_hsla(hex: &str) -> Option<Hsla> {
    let raw = hex.trim().strip_prefix('#')?;
    if raw.len() != 6 || !raw.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(raw, 16).ok()?;
    Some(rgb_hsla([
        ((v >> 16) & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        (v & 0xff) as u8,
    ]))
}

pub(crate) fn render_field(
    field: BpAppearanceField,
    path: &'static str,
    current: String,
    write: SettingsWriteFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match field {
        BpAppearanceField::Layout => render_bp_layout_cards(path, &current, write, cx),
        BpAppearanceField::CoverShape => render_bp_cover_shape_cards(path, &current, write, cx),
        BpAppearanceField::Theme => render_bp_theme_cards(path, &current, write, cx),
        BpAppearanceField::Accent => render_bp_accent_swatches(path, &current, write, cx),
        BpAppearanceField::SoundPack => render_bp_sound_pack(path, &current, write, window, cx),
    }
}

fn render_bp_layout_cards(
    path: &'static str,
    raw: &str,
    write: SettingsWriteFn,
    cx: &mut App,
) -> AnyElement {
    let current = if raw.trim().is_empty() {
        "cinema"
    } else {
        raw.trim()
    };
    let app = models(cx).settings.read(cx).app.clone();
    let cur_theme = app.ui.big_picture_theme.trim();
    let cur_shape = app.big_picture.cover_shape.as_deref().unwrap_or("").trim();
    let cur_shape_eff = if cur_shape.is_empty() {
        "portrait"
    } else {
        cur_shape
    };
    let muted_fg = cx.theme().muted_foreground;
    let looks_strip =
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .children(BP_LOOKS.iter().enumerate().map(|(ix, spec)| {
                let theme_match = cur_theme.eq_ignore_ascii_case(spec.theme)
                    || (spec.theme.is_empty() && cur_theme.eq_ignore_ascii_case("builtin:irori"));
                let active = current.eq_ignore_ascii_case(spec.layout)
                    && cur_shape_eff.eq_ignore_ascii_case(spec.cover_shape)
                    && theme_match
                    && app.big_picture.auto_accent == spec.auto_accent
                    && app.big_picture.expand_focused_cover == spec.expand_cover;
                let write = write.clone();
                bp_look_card(
                    ("settings-bp-look", ix),
                    spec.wireframe,
                    t(spec.label_key),
                    t(spec.desc_key),
                    (spec.tint.map(rgb_hsla), spec.accent.map(rgb_hsla)),
                    active,
                    cx,
                )
                .on_click(move |_, window, cx| {
                    write(path, Value::String(spec.layout.to_owned()), window, cx);
                    write(
                        "iroriBigPicture.coverShape",
                        Value::String(spec.cover_shape.to_owned()),
                        window,
                        cx,
                    );
                    write(
                        "iroriUi.bigPictureTheme",
                        Value::String(spec.theme.to_owned()),
                        window,
                        cx,
                    );
                    write(
                        "iroriUi.bigPictureAccent",
                        Value::String(String::new()),
                        window,
                        cx,
                    );
                    write(
                        "iroriBigPicture.autoAccent",
                        Value::Bool(spec.auto_accent),
                        window,
                        cx,
                    );
                    write(
                        "iroriBigPicture.expandFocusedCover",
                        Value::Bool(spec.expand_cover),
                        window,
                        cx,
                    );
                    write(
                        "iroriBigPicture.sounds",
                        Value::String(spec.sounds.to_owned()),
                        window,
                        cx,
                    );
                })
            }));
    let layout_strip =
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .children(BP_LAYOUTS.iter().enumerate().map(|(ix, &(id, label_key))| {
                let write = write.clone();
                bp_layout_card(
                    ("settings-bp-layout", ix),
                    id,
                    t(label_key),
                    current.eq_ignore_ascii_case(id),
                    false,
                    cx,
                )
                .on_click(move |_, window, cx| {
                    write(path, Value::String(id.to_owned()), window, cx);
                })
            }));
    v_flex()
        .w_full()
        .gap_3()
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted_fg)
                        .child(t("settings.bp.looks.heading")),
                )
                .child(looks_strip),
        )
        .child(layout_strip)
        .into_any_element()
}

fn render_bp_cover_shape_cards(
    path: &'static str,
    raw: &str,
    write: SettingsWriteFn,
    cx: &mut App,
) -> AnyElement {
    let current = if raw.trim().is_empty() {
        "portrait"
    } else {
        raw.trim()
    };
    h_flex()
        .w_full()
        .gap_2()
        .flex_wrap()
        .children(
            BP_COVER_SHAPES
                .iter()
                .enumerate()
                .map(|(ix, &(id, label_key))| {
                    let write = write.clone();
                    bp_cover_shape_card(
                        ("settings-bp-shape", ix),
                        id,
                        t(label_key),
                        current.eq_ignore_ascii_case(id),
                        false,
                        cx,
                    )
                    .on_click(move |_, window, cx| {
                        write(path, Value::String(id.to_owned()), window, cx);
                    })
                }),
        )
        .into_any_element()
}

fn render_bp_theme_cards(
    path: &'static str,
    raw: &str,
    write: SettingsWriteFn,
    cx: &mut App,
) -> AnyElement {
    let current = raw.trim();
    h_flex()
        .w_full()
        .gap_2()
        .flex_wrap()
        .children(BP_THEMES.iter().enumerate().map(|(ix, spec)| {
            let id = spec.id;
            let write = write.clone();
            bp_theme_card(
                ("settings-bp-theme", ix),
                t(spec.label_key),
                spec.bg.map(rgb_hsla),
                spec.surface.map(rgb_hsla),
                spec.accent.map(rgb_hsla),
                current.eq_ignore_ascii_case(id)
                    || (id.is_empty() && current.eq_ignore_ascii_case("builtin:irori")),
                cx,
            )
            .on_click(move |_, window, cx| {
                write(path, Value::String(id.to_owned()), window, cx);
            })
        }))
        .into_any_element()
}

fn render_bp_accent_swatches(
    path: &'static str,
    raw: &str,
    write: SettingsWriteFn,
    cx: &mut App,
) -> AnyElement {
    let auto_accent = models(cx).settings.read(cx).app.big_picture.auto_accent;
    let current_hex = raw.trim().to_ascii_lowercase();
    let mut items: Vec<AnyElement> = Vec::with_capacity(14);
    let w_auto = write.clone();
    items.push(
        bp_accent_swatch("settings-bp-accent-auto", None, true, auto_accent, cx)
            .on_click(move |_, window, cx| {
                w_auto("iroriBigPicture.autoAccent", Value::Bool(true), window, cx);
                w_auto(path, Value::String(String::new()), window, cx);
            })
            .into_any_element(),
    );
    let w_def = write.clone();
    items.push(
        bp_accent_swatch(
            "settings-bp-accent-default",
            None,
            false,
            !auto_accent && current_hex.is_empty(),
            cx,
        )
        .on_click(move |_, window, cx| {
            w_def("iroriBigPicture.autoAccent", Value::Bool(false), window, cx);
            w_def(path, Value::String(String::new()), window, cx);
        })
        .into_any_element(),
    );
    let mut matched_preset = false;
    for ix in 0..12 {
        let (hex, col) = accent_hue_hex(ix);
        let selected = !auto_accent && current_hex == hex;
        if selected {
            matched_preset = true;
        }
        let hex_click = hex.clone();
        let w_hue = write.clone();
        items.push(
            bp_accent_swatch(
                ("settings-bp-accent-hue", ix),
                Some(col),
                false,
                selected,
                cx,
            )
            .on_click(move |_, window, cx| {
                w_hue("iroriBigPicture.autoAccent", Value::Bool(false), window, cx);
                w_hue(path, Value::String(hex_click.clone()), window, cx);
            })
            .into_any_element(),
        );
    }
    let custom_swatch = (!auto_accent && !current_hex.is_empty() && !matched_preset)
        .then(|| parse_hex_hsla(&current_hex).map(|col| (current_hex.clone(), col)))
        .flatten();
    h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .flex_wrap()
        .children(items)
        .when_some(custom_swatch, |d, (hex, col)| {
            d.child(bp_accent_swatch(
                "settings-bp-accent-custom",
                Some(col),
                false,
                true,
                cx,
            ))
            .child(Pill::tonal(SharedString::from(hex), PillTone::Neutral))
        })
        .when(auto_accent, |d| {
            d.child(Pill::tonal(
                t("settings.bp.accent.auto_badge"),
                PillTone::Info,
            ))
        })
        .into_any_element()
}

fn render_bp_sound_pack(
    path: &'static str,
    raw: &str,
    write: SettingsWriteFn,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let current = raw.trim().to_owned();
    let has_pack = !current.is_empty();
    let label = if has_pack {
        irori_ui::ambient_media::display_name(std::path::Path::new(&current))
    } else {
        t("settings.bp.sound_pack.default")
    };
    let w_browse = write.clone();
    let browse = CapsuleBtn::outline(
        "settings-bp-sound-pack-browse",
        t("settings.bp.sound_pack.choose"),
    )
    .btn_icon(IconName::FolderOpen)
    .on_press(move |_, window, cx| {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.bp.sound_pack.choose")),
        });
        let w_done = w_browse.clone();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(paths))) = rx.await else {
                    return;
                };
                let Some(dir) = paths.into_iter().next() else {
                    return;
                };
                let val = dir.to_string_lossy().into_owned();
                if let Err(err) = cx.update(|window, cx| {
                    w_done(path, Value::String(val), window, cx);
                }) {
                    tracing::debug!(?err, "sound pack folder pick after window drop");
                }
            })
            .detach();
    });
    let clear = has_pack.then(|| {
        let w_clear = write.clone();
        CapsuleBtn::ghost(
            "settings-bp-sound-pack-clear",
            t("settings.bp.sound_pack.clear"),
        )
        .btn_icon(IconName::X)
        .on_press(move |_, window, cx| {
            w_clear(path, Value::Null, window, cx);
        })
    });
    h_flex()
        .gap_2()
        .items_center()
        .flex_wrap()
        .child(div().text_xs().font_semibold().child(label))
        .child(browse)
        .children(clear)
        .into_any_element()
}
