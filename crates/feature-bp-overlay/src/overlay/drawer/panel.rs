//! Per-game overrides copy the global values once. Returning to global
//! removes only this game's override. External layers stay independently opt-in.
use super::{
    DrawerItem, DrawerPane, DrawerRow, OverlayDrawerView, native, rows::DrawerRowSpec as Spec,
};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _,
    assets::IconName as I, div,
};
use irori_core::GameId;
use irori_settings_schema::settings::{
    NativeHud, OverlayPrefs, PanelColor, PanelCorner, PanelStyle, VolumeChordMode,
};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::step_slice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Open,
    Scope,
    Style,
    Corner,
    Opacity,
    Color,
    Notices,
    Compatibility,
    VolumeNotice,
    VolumeStep,
    VolumeKeys,
    #[cfg(windows)]
    Lossless,
}
use Control::*;

pub(super) fn external() -> SharedString {
    SharedString::new_static(if cfg!(windows) { "RTSS" } else { "MangoHud" })
}

pub(in crate::overlay) fn protected(id: &GameId, cx: &App) -> bool {
    irori_ui::backend(cx).game(id).is_some_and(|g| g.has_vac)
}

pub(in crate::overlay) fn settings(id: &GameId, cx: &App) -> NativeHud {
    let mut panel = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .overlay
        .panel_for(&id.key());
    panel.compatibility |= protected(id, cx);
    panel
}

fn style_label(style: PanelStyle) -> SharedString {
    match style {
        PanelStyle::Off => t("bigpicture.perf.inactive"),
        PanelStyle::Fps => "FPS".into(),
        PanelStyle::Graph => t("bigpicture.overlay.drawer.trace"),
        PanelStyle::Compact => t("bigpicture.layout.compact"),
        PanelStyle::Full => t("bigpicture.quick.hud_full"),
    }
}

fn edit(p: &mut OverlayPrefs, key: String, control: Control, step: isize) {
    match control {
        Scope => {
            if p.game_panels.remove(&key).is_none() {
                p.game_panels.insert(key, p.panel);
            }
            return;
        }
        VolumeNotice => {
            p.level_notice = !p.level_notice;
            return;
        }
        VolumeStep => {
            p.volume_step = (p.volume_step() + step.signum() as i32).clamp(1, 25) as u32;
            return;
        }
        VolumeKeys => {
            // Avoid silently unbinding screenshot / clip shoulder shortcuts.
            let next = step_slice(
                &[
                    None,
                    Some(VolumeChordMode::DPadVertical),
                    Some(VolumeChordMode::DPadHorizontal),
                ],
                p.volume_chord_mode(),
                step,
            );
            p.set_volume_chord_mode(next);
            return;
        }
        Compatibility => {
            let panel = p.game_panels.entry(key).or_insert(p.panel);
            panel.compatibility = !panel.compatibility;
            return;
        }
        _ => {}
    }
    let panel = p.game_panels.get_mut(&key).unwrap_or(&mut p.panel);
    match control {
        Style => {
            use PanelStyle::*;
            panel.style = step_slice(&[Off, Fps, Graph, Compact, Full], panel.style, step);
        }
        Corner => {
            use PanelCorner::*;
            panel.corner = step_slice(
                &[TopLeft, TopRight, BottomRight, BottomLeft],
                panel.corner,
                step,
            );
        }
        Color => {
            use PanelColor::*;
            panel.color = step_slice(&[Theme, White, Green], panel.color, step);
        }
        Opacity => {
            panel.opacity =
                (isize::from(panel.opacity.min(100)) + 10 * step.signum()).clamp(0, 100) as u8
        }
        Notices => panel.notices = !panel.notices,
        _ => {}
    }
}

impl OverlayDrawerView {
    pub(super) fn panel_items(&self, cx: &App) -> Vec<DrawerItem> {
        let mut rows = vec![Scope];
        if !settings(&self.game_id, cx).compatibility {
            rows.extend([Style, Corner, Opacity, Color, Notices]);
        }
        rows.push(Compatibility);
        rows.into_iter()
            .map(|r| DrawerItem::plain(DrawerRow::Panel(r)))
            .collect()
    }
    pub(super) fn panel_spec(&self, which: Control, cx: &App) -> Spec {
        let prefs = &irori_ui::models(cx).settings.read(cx).app.overlay;
        let options = settings(&self.game_id, cx);
        let local = prefs.game_panels.contains_key(&self.game_id.key());
        match which {
            Open => Spec::chevron(
                "ov-panel",
                I::Gauge,
                t("bigpicture.overlay.drawer.native"),
                Some(if options.compatibility {
                    t("bigpicture.options.tab.compatibility")
                } else if native::failed(&self.game_id, cx) {
                    t("bigpicture.overlay.output_unavailable")
                } else {
                    style_label(options.style)
                }),
            ),
            Scope => Spec::stepper(
                "ov-scope",
                I::Gamepad2,
                t("bigpicture.quick.profile"),
                t(if local {
                    "bigpicture.overlay.drawer.only_game"
                } else {
                    "bigpicture.perf.scope_global"
                }),
            ),
            Style => Spec::stepper(
                "ov-style",
                I::Gauge,
                t("bigpicture.perf.hud"),
                style_label(options.style),
            ),
            Corner => Spec::stepper(
                "ov-corner",
                I::LayoutGrid,
                t("bigpicture.perf.position"),
                t(match options.corner {
                    PanelCorner::TopLeft => "bigpicture.perf.pos.top_left",
                    PanelCorner::TopRight => "bigpicture.perf.pos.top_right",
                    PanelCorner::BottomLeft => "bigpicture.perf.pos.bottom_left",
                    PanelCorner::BottomRight => "bigpicture.perf.pos.bottom_right",
                }),
            ),
            Opacity => Spec::stepper(
                "ov-opacity",
                I::Layers,
                t("bigpicture.perf.opacity"),
                format!("{}%", options.opacity.min(100)).into(),
            ),
            Color => Spec::stepper(
                "ov-color",
                I::Palette,
                t("bigpicture.perf.text_color"),
                t(match options.color {
                    PanelColor::Theme => "settings.accent.default",
                    PanelColor::White => "bigpicture.overlay.drawer.white",
                    PanelColor::Green => "bigpicture.overlay.drawer.green",
                }),
            ),
            Notices => Spec::toggle(
                "ov-notices",
                I::Trophy,
                t("bigpicture.overlay.drawer.notices"),
                options.notices,
            ),
            Compatibility if protected(&self.game_id, cx) => Spec::badge(
                "ov-safe",
                I::Info,
                t("bigpicture.options.tab.compatibility"),
                "VAC".into(),
            ),
            Compatibility => Spec::toggle(
                "ov-safe",
                I::Info,
                t("bigpicture.options.tab.compatibility"),
                options.compatibility,
            ),
            VolumeNotice => Spec::toggle(
                "ov-volume-notice",
                I::Volume2,
                t("settings.field.overlay_level_notice.label"),
                prefs.level_notice,
            ),
            VolumeStep => Spec::stepper(
                "ov-volume-step",
                I::SlidersHorizontal,
                t("bigpicture.overlay.drawer.volume_step"),
                format!("{}%", prefs.volume_step()).into(),
            ),
            VolumeKeys => Spec::stepper(
                "ov-volume-keys",
                I::Volume2,
                t("bigpicture.overlay.system_volume"),
                match prefs.volume_chord_mode() {
                    None => t("bigpicture.toggle.off"),
                    Some(VolumeChordMode::DPadVertical) => "Guide + ↑ ↓".into(),
                    Some(VolumeChordMode::DPadHorizontal) => "Guide + ← →".into(),
                    Some(VolumeChordMode::Shoulders) => "Guide + LB RB".into(),
                },
            ),
            #[cfg(windows)]
            Lossless => Spec::chevron(
                "ov-lossless",
                I::Scaling,
                "Lossless Scaling".into(),
                Some("Steam".into()),
            ),
        }
    }
    pub(super) fn edit_panel(
        &mut self,
        which: Control,
        step: isize,
        confirm: bool,
        cx: &mut Context<Self>,
    ) {
        if which == Open {
            if confirm {
                self.stack.push(DrawerPane::NativePanel);
                self.scroll.scroll_to_item(0);
                cx.notify()
            }
            return;
        }
        if which == Compatibility && protected(&self.game_id, cx) {
            self.set_status(t("bigpicture.overlay.drawer.safe_hint"), false, cx);
            return;
        }
        #[cfg(windows)]
        if which == Lossless {
            if !confirm {
                return;
            }
            if settings(&self.game_id, cx).compatibility {
                self.set_status(t("bigpicture.overlay.drawer.safe_hint"), false, cx)
            } else {
                irori_ui::deals_steam_hooks::open_steam_url("steam://rungameid/993090", cx);
            }
            return;
        }
        let key = self.game_id.key();
        self.update_app_settings(move |app| edit(&mut app.overlay, key, which, step), cx)
    }
    pub(super) fn panel_preview(&self, c: irori_ui_bigpicture::Colors, cx: &App) -> AnyElement {
        let options = settings(&self.game_id, cx);
        let note = if options.compatibility {
            Some(t("bigpicture.overlay.drawer.safe_hint"))
        } else if native::failed(&self.game_id, cx) {
            Some(t("bigpicture.overlay.drawer.retry"))
        } else if options.style == PanelStyle::Off {
            Some(t("settings.preview.show"))
        } else {
            None
        };
        let preview = if options.style == PanelStyle::Off {
            NativeHud {
                style: PanelStyle::Full,
                ..options
            }
        } else {
            options
        };
        gpui_kit::component::v_flex()
            .flex_shrink_0()
            .gap_2()
            .children(
                note.map(|n: SharedString| div().text_sm().text_color(c.muted_foreground).child(n)),
            )
            .children((!options.compatibility).then(|| self.history.card(preview, &self.sample, c)))
            .into_any_element()
    }
}

#[test]
fn game_settings_and_protection_do_not_change_other_titles() {
    let mut p = OverlayPrefs::default();
    edit(&mut p, "a".into(), Style, -1);
    assert_eq!(p.panel.style, PanelStyle::Full);
    edit(&mut p, "a".into(), Scope, 1);
    for _ in 0..11 {
        edit(&mut p, "a".into(), Opacity, 1)
    }
    assert_eq!(p.panel_for("a").opacity, 100);
    edit(&mut p, "a".into(), Compatibility, 1);
    assert!(p.panel_for("a").compatibility);
    assert!(!p.panel_for("b").compatibility);
    edit(&mut p, "a".into(), Scope, -1);
    assert_eq!(p.panel_for("a"), p.panel);
}
