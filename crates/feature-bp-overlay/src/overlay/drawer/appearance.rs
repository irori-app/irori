//! A theme may style ordinary rows. The drawer owns input, contrast, timing,
//! status, session controls, display confirmations and the keyboard.
use super::state::{DrawerPane, DrawerRow};
use gpui_kit::{App, rgb};
use irori_ui::{
    models,
    pack_theme::{
        active_layout,
        drawer::{Effect, Overlay, Transitions},
    },
    style::{ICON_CONTRAST, TEXT_CONTRAST, legible},
};
use irori_ui_bigpicture::Colors;
use std::time::{Duration, Instant};

const LENGTH: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct Motion {
    previous: Option<(DrawerPane, usize)>,
    playing: Option<(Instant, Effect)>,
    last_change: Option<Instant>,
}

#[derive(Clone, Copy)]
pub(super) struct Appearance {
    pub colors: Colors,
    pub style: Option<Overlay>,
    pub mix: Option<(Effect, f32)>,
}

pub(super) fn native(row: &DrawerRow, danger: bool) -> bool {
    // New and session-sensitive actions inherit the native look by default.
    danger
        || !matches!(
            row,
            DrawerRow::OpenKeyboard
                | DrawerRow::OpenAchievements
                | DrawerRow::OpenNotes
                | DrawerRow::OpenCaptures
                | DrawerRow::TakeScreenshot
                | DrawerRow::SaveClip
                | DrawerRow::MarkMoment
                | DrawerRow::Brightness
                | DrawerRow::OpenAudioOutputs
                | DrawerRow::GameVolume
                | DrawerRow::SystemVolume
                | DrawerRow::MediaVolume
                | DrawerRow::OpenHudFps
                | DrawerRow::OpenFrameGen
                | DrawerRow::OpenOptiScaler
                | DrawerRow::OpenPostFx
                | DrawerRow::PerfHudPreset
                | DrawerRow::MediaPlayPause
                | DrawerRow::MediaSwitchPlayer
                | DrawerRow::GlyphStyle
                | DrawerRow::HidePointer
                | DrawerRow::ConfirmButton
        )
}

impl Motion {
    pub fn interrupt(&mut self) {
        self.playing = None;
    }

    fn sample(
        &mut self,
        now: Instant,
        pane: DrawerPane,
        index: usize,
        policy: Option<Transitions>,
    ) -> Option<(Effect, f32)> {
        let old = self.previous.replace((pane, index));
        let Some(policy) = policy else {
            self.playing = None;
            self.last_change = None;
            return None;
        };
        if old != Some((pane, index)) {
            let choice = match old {
                None => policy.open,
                Some((last, _)) if pane == last => policy.focus,
                Some((last, _)) if !last.is_root() && pane.is_root() => policy.close,
                Some((last, _)) if last.is_root() && !pane.is_root() => policy.open,
                Some(_) => policy.content,
            };
            // Key repeat must not loop the effect or delay selection.
            let rapid = self
                .last_change
                .replace(now)
                .is_some_and(|at| now.duration_since(at) < LENGTH);
            self.playing = (!rapid && choice != Effect::None).then_some((now, choice));
        }
        let (start, choice) = self.playing?;
        let age = now.duration_since(start);
        if age >= LENGTH {
            self.playing = None;
            return None;
        }
        let x = 1. - age.as_secs_f32() / LENGTH.as_secs_f32();
        Some((choice, x * x))
    }

    pub fn frame(
        &mut self,
        pane: DrawerPane,
        index: usize,
        mut colors: Colors,
        allow_transition: bool,
        cx: &App,
    ) -> Appearance {
        let ui = &models(cx).settings.read(cx).app.ui;
        if !ui.pack_layout.overlay_style && !ui.pack_layout.transitions {
            *self = Self {
                previous: Some((pane, index)),
                ..Default::default()
            };
            return Appearance {
                colors,
                style: None,
                mix: None,
            };
        }
        let layout = if !pane.is_keyboard()
            && pane != DrawerPane::DisplayModes
            && !irori_ui::theme::system_contrast(cx)
            && !irori_ui::backend(cx).boot_guard.is_suppressed()
        {
            active_layout(ui, cx)
        } else {
            Default::default()
        };
        if let Some(request) = layout.overlay {
            let [r, g, b] = request.accent;
            let tint = rgb(u32::from_be_bytes([0, r, g, b])).into();
            colors = colors.with_auto_accent(tint);
            let surface = colors.background.blend(colors.primary.opacity(0.22));
            // Include the selection fill when correcting pale focus rings.
            colors.primary = legible(
                colors.primary,
                &[colors.background, surface],
                ICON_CONTRAST,
                cx,
            );
            colors.ring = colors.primary;
            let surface = colors.background.blend(colors.primary.opacity(0.22));
            colors.foreground = legible(
                colors.foreground,
                &[colors.background, surface],
                TEXT_CONTRAST,
                cx,
            );
        }
        let policy = layout.transitions.filter(|_| {
            allow_transition && !cx.reduce_motion() && !irori_ui::style::reduce_motion(cx)
        });
        let mix = self.sample(Instant::now(), pane, index, policy);

        Appearance {
            colors,
            style: layout.overlay,
            mix,
        }
    }
}

impl super::OverlayDrawerView {
    pub(super) fn update_appearance(
        &mut self,
        items: &[super::state::DrawerItem],
        c: Colors,
        window: &gpui_kit::Window,
        cx: &gpui_kit::App,
    ) {
        let pane = self.stack.current();
        let focused_ix = self.stack.focused_row();
        let can_animate = items
            .get(focused_ix)
            .is_some_and(|item| !native(&item.row, false));
        let appearance = self.motion.frame(pane, focused_ix, c, can_animate, cx);
        if appearance.mix.is_some() {
            window.request_animation_frame();
        }
        self.appearance = Some(appearance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::drawer::state::DrawerTab;
    #[test]
    fn single_shot_no_idle_loop_or_repeat() {
        let mut m = Motion::default();
        let t = Instant::now();
        let root = DrawerPane::Root(DrawerTab::Menu);
        let next = DrawerPane::Root(DrawerTab::Performance);
        let rules = Some(Transitions {
            version: 1,
            open: Effect::Fade,
            close: Effect::Tint,
            content: Effect::Fade,
            focus: Effect::Tint,
        });
        assert_eq!(m.sample(t, root, 0, rules), Some((Effect::Fade, 1.)));
        assert_eq!(
            m.sample(t + LENGTH / 2, root, 0, rules),
            Some((Effect::Fade, 0.25))
        );
        assert_eq!(m.sample(t + LENGTH, root, 0, rules), None);
        assert_eq!(
            m.sample(t + LENGTH * 2, root, 1, rules),
            Some((Effect::Tint, 1.))
        );
        m.interrupt();
        assert_eq!(m.sample(t + LENGTH * 2, root, 1, rules), None);
        assert_eq!(m.sample(t + LENGTH * 2, root, 2, rules), None);
        assert_eq!(
            m.sample(t + LENGTH * 3, next, 0, rules),
            Some((Effect::Fade, 1.))
        );
        assert_eq!(
            m.sample(t + LENGTH * 4, DrawerPane::Notes, 0, rules),
            Some((Effect::Fade, 1.))
        );
        assert_eq!(
            m.sample(t + LENGTH * 5, root, 0, rules),
            Some((Effect::Tint, 1.))
        );
        assert_eq!(m.sample(t + LENGTH * 5, root, 0, None), None);
        assert_eq!(m.sample(t + LENGTH * 6, root, 0, rules), None);
        assert!(m.playing.is_none());
    }
    #[test]
    fn protected_controls_do_not_accept_theme_styles() {
        for row in [
            DrawerRow::Resume,
            DrawerRow::StopGame,
            DrawerRow::KeepDisplayMode,
            DrawerRow::RevertDisplayMode,
        ] {
            assert!(native(&row, false));
        }
        assert!(native(&DrawerRow::OpenNotes, true));
        assert!(!native(&DrawerRow::OpenNotes, false));
    }
}
