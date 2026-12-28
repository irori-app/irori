//! Capture theme values using the same resolver and preferences as Home.
//! Never sample the focused game, ambient art, shelf content or library.
use crate::{
    Colors,
    look::Look,
    theme::{
        self,
        store::{self, ThemeRef, UserTheme},
    },
};
use anyhow::Result;
use gpui_kit::{App, component::ActiveTheme as _};
use irori_packs::{
    BpAutoAccent, BpCoverStyle, BpFocusStyle, ThemeModePref, ThemeSeed,
    composition::{PackComposition, PackSlotKind},
    share::Screen,
};
use irori_ui::{BackendTask, backend, theme::hsla_to_hex6};

pub fn capture(cx: &App) -> BackendTask<Result<Screen>> {
    let b = backend(cx);
    let base = Colors::base(cx);
    let dark = cx.theme().is_dark();
    let settings = b.settings.app();
    let packs = b.packs.clone();
    let safe = b.boot_guard.is_suppressed();
    irori_ui::run(cx, async move {
        b.spawn_blocking(move || {
            let selected = if safe {
                None
            } else {
                PackComposition::active(&packs, &settings.ui.pack_slots)
                    .get(PackSlotKind::BigPicture)
            };
            let mut look = Look::from_app(&settings);
            if let Some(pack) = selected {
                let active = crate::pack_runtime::resolve_bp_pack_from_loaded(
                    &pack,
                    base,
                    &settings,
                    &look.pack_overrides(),
                    dark,
                    None,
                )
                .ok_or_else(|| anyhow::anyhow!("cannot resolve Big Screen theme"))?;
                let mut screen = visuals(
                    active.colors,
                    active.covers.cover_style(),
                    active.focus,
                    active.covers.expand_focused_cover,
                    active.auto_accent,
                );
                screen.layout = active.layout.id().into();
                if settings.ui.pack_layout.home_regions
                    && settings.ui.big_picture_shelves.is_none()
                    && let Some(bp) = &pack.manifest.bigpicture
                {
                    screen.home = irori_packs::regions::Home::read(bp).ok().flatten();
                }
                if settings.ui.pack_layout.font
                    && let Some(font) = active.font
                    && matches!(font.as_str(), "irori" | "system" | "mono" | "serif")
                {
                    screen.font = font;
                }
                return Ok(screen);
            }
            if !safe && let ThemeRef::User(id) = &look.active {
                let dir = store::themes_dir();
                if let Ok(theme) = store::read_visual(&dir, id) {
                    look.user.push(UserTheme {
                        id: id.clone(),
                        theme,
                    });
                }
            }
            look.resolve();
            let theme = look.theme();
            let colors = base.themed(&theme.palette, theme.covers.corners);
            let auto = if look.auto_accent() {
                BpAutoAccent::AccentOnly
            } else {
                BpAutoAccent::Off
            };
            let mut screen = visuals(
                colors,
                look.effective_cover_style(),
                look.effective_focus_style(),
                look.expand_focused_cover(),
                auto,
            );
            screen.font = theme.font.id().into();
            screen.layout = look.layout().id().into();
            Ok(screen)
        })
        .await?
    })
}

pub(crate) fn visuals(
    c: Colors,
    covers: theme::CoverStyle,
    focus: crate::ResolvedFocusStyle,
    expand: bool,
    auto: BpAutoAccent,
) -> Screen {
    let hex = |v| format!("#{}", hsla_to_hex6(v));
    let mut screen = Screen::new(ThemeSeed {
        mode: ThemeModePref::Auto,
        background: hex(c.background),
        surface: hex(c.popover),
        foreground: hex(c.foreground),
        accent: hex(c.primary),
        // An inherited ring must keep following game artwork after import.
        highlight: (c.ring != c.primary).then(|| hex(c.ring)),
    });
    screen.seed.mode = if screen.seed.resolved_is_dark().unwrap_or(true) {
        ThemeModePref::Dark
    } else {
        ThemeModePref::Light
    };
    screen.covers = BpCoverStyle {
        shape: Some(covers.shape.id().into()),
        size: Some(covers.size.id().into()),
        corners: Some(covers.corners.id().into()),
        expand_focused_cover: Some(expand),
    };
    screen.focus = BpFocusStyle {
        style: Some(focus.style.id().into()),
        scale: Some(focus.scale),
        border_width_px: Some(focus.border_width_px),
    };
    screen.auto_accent = auto;
    screen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_user_palette_retains_visuals_without_personal_fields() {
        let mut example = theme::Theme {
            name: "Private".into(),
            font: theme::FontChoice::Serif,
            ..Default::default()
        };
        example.palette.accent = Some(theme::Rgb([255, 132, 57]));
        let root = tempfile::tempdir().unwrap();
        store::save(root.path(), "example", &example).unwrap();
        let clean = store::read_visual(root.path(), "example").unwrap();
        assert_eq!(clean.font, example.font);
        assert_eq!(clean.palette, example.palette);
        assert_ne!(clean.name, example.name);
        assert!(store::read_visual(root.path(), "../example").is_err());
    }
}
