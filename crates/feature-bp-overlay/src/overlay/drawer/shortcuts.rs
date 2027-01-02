//! A single focus stop with stable per-game slots, including when a device disappears.
use super::{
    DrawerPane, DrawerRow as R, DrawerTab as Tab, OverlayDrawerView, favorites::Favorite as F,
};
use crate::gamepad::{self, GamepadInput as Input};
use gpui_kit::assets::IconName as I;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::t;
use irori_ui_bigpicture::{Colors, row_helpers::bp_selectable_style};
use irori_ui_dialogs::perf::perf_domain::step_slice;

#[derive(Default)]
pub(super) struct Selection {
    selected: Option<F>,
    pub(super) moving: bool,
    hold: Option<gpui_kit::Task<()>>,
    pressed: Option<std::time::Instant>,
}

impl Selection {
    pub(super) fn end_reorder(&mut self) {
        self.hold = None;
        self.moving = false;
        self.pressed = None;
    }
    fn current(&self, pins: &[F]) -> Option<F> {
        self.selected
            .filter(|f| pins.contains(f))
            .or_else(|| pins.first().copied())
    }
}

impl OverlayDrawerView {
    pub(super) fn visible_pins(&self) -> Vec<F> {
        self.favorites
            .iter()
            .copied()
            .filter(|f| match f {
                F::Volume => self.game_audio.game.is_some(),
                F::Brightness => self.brightness.is_some(),
                F::Mic => self.game_audio.microphone.is_some(),
                F::Power | F::FrameGen => cfg!(target_os = "linux"),
                _ => true,
            })
            .collect()
    }

    fn run_pin(&mut self, f: F, configure: bool, cx: &mut Context<Self>) {
        let action = match f {
            F::Hud if !configure && self.live.hud.is_some() => R::SessionHud,
            F::Fps if !configure => self
                .live_items()
                .into_iter()
                .find(|i| matches!(i.row, R::SessionFps | R::GsFpsLimit))
                .map_or(R::OpenHudFps, |i| i.row),
            F::Fps | F::Hud | F::HudSettings => R::OpenHudFps,
            F::FrameGen => R::OpenFrameGen,
            F::Profile => R::OpenTrial,
            F::Volume if !configure => R::GameVolume,
            F::Audio if !configure && self.game_audio.system.is_some() => R::SystemVolume,
            F::Volume | F::Audio => return self.select_tab(Tab::Audio, cx),
            F::Mic if !configure => R::InputVolume,
            F::Mic => R::OpenMicrophone,
            F::Brightness | F::Power | F::Display => {
                self.select_tab(Tab::System, cx);
                let target = match f {
                    F::Brightness => R::Brightness,
                    F::Power => R::PauseGameOnSleep,
                    _ => R::DisplaySummary,
                };
                self.restore_focus(Some(target), cx);
                return;
            }
            F::Controller => return self.select_tab(Tab::Controllers, cx),
            F::Captures if !configure => R::TakeScreenshot,
            F::Captures => R::OpenCaptures,
        };
        self.activate_row(action, cx);
    }

    fn configure_or_move(&mut self, pin: F, cx: &mut Context<Self>) {
        let button = gamepad::model(cx)
            .and_then(|m| m.read(cx).active_kind())
            .and_then(|kind| gamepad::bindings::current().button_for(Input::Search, kind));
        let (Some(button), Some(config)) = (button, gamepad::shared_config(cx)) else {
            self.run_pin(pin, true, cx);
            return;
        };
        let guard = config.telemetry.acquire();
        self.quick.hold = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(460))
                .await;
            let held = config.telemetry.latest().is_pressed(button);
            drop(guard);
            if let Err(error) = this.update(cx, |view, cx| {
                if view.focused_item(cx) != Some(R::QuickBar)
                    || view.quick.current(&view.visible_pins()) != Some(pin)
                {
                    return;
                }
                if held {
                    view.quick.moving = true;
                    cx.notify()
                } else {
                    view.run_pin(pin, true, cx)
                }
            }) {
                tracing::trace!(?error, "drawer closed during hold")
            }
        }));
    }

    pub(super) fn quick_input(&mut self, key: Input, cx: &mut Context<Self>) -> bool {
        let visible = self.visible_pins();
        let Some(pin) = self.quick.current(&visible) else {
            return false;
        };
        self.quick.hold = None;
        match key {
            Input::Left | Input::Right => {
                let next = step_slice(&visible, pin, if key == Input::Left { -1 } else { 1 });
                if self.quick.moving {
                    if let (Some(a), Some(b)) = (
                        self.favorites.iter().position(|p| *p == pin),
                        self.favorites.iter().position(|p| *p == next),
                    ) {
                        self.favorites.swap(a, b);
                        self.save_pins(cx);
                    }
                    self.quick.selected = Some(pin);
                } else {
                    self.quick.selected = Some(next)
                }
            }
            Input::Alt => self.quick.moving = !self.quick.moving,
            Input::Back | Input::Confirm | Input::Search if self.quick.moving => {
                self.quick.end_reorder()
            }
            Input::Search => self.configure_or_move(pin, cx),
            Input::Confirm => self.run_pin(pin, false, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn tile_value(&self, f: F) -> (I, SharedString) {
        let volume = |v: Option<irori_services::audio::Volume>| {
            v.map_or_else(
                || "—".into(),
                |v| {
                    if v.muted {
                        "×".into()
                    } else {
                        format!("{}%", v.percent).into()
                    }
                },
            )
        };
        match f {
            F::Hud => (
                if self.live.hud.is_some_and(|h| !h.visible) {
                    I::EyeOff
                } else {
                    I::Eye
                },
                super::panel::external(),
            ),
            F::Fps => {
                let cap = self.live.hud.and_then(|h| h.fps_limit).or_else(|| {
                    Some(self.gamescope_live.fps_limit)
                        .filter(|v| self.gamescope_live.available && *v > 0)
                });
                (
                    I::Gauge,
                    cap.map_or_else(|| "FPS".into(), |n| format!("{n} FPS").into()),
                )
            }
            F::FrameGen => (I::Layers, "FG".into()),
            F::Audio => (I::Volume2, volume(self.game_audio.system)),
            F::Mic => (I::Mic, volume(self.game_audio.microphone)),
            F::Volume => (I::Volume2, volume(self.game_audio.game)),
            F::Brightness => (
                I::Sun,
                format!("{}%", self.brightness.unwrap_or_default()).into(),
            ),
            F::Controller => (I::Gamepad2, Tab::Controllers.label()),
            F::Display => (I::Monitor, Tab::System.label()),
            F::Power => (I::Moon, t("bigpicture.dock.power")),
            F::Profile => (I::SlidersHorizontal, t("bigpicture.quick.profile")),
            F::HudSettings => (I::LayoutGrid, "HUD".into()),
            F::Captures => (I::Camera, t("bigpicture.overlay.drawer.captures")),
        }
    }

    pub(super) fn quick_strip(
        &self,
        ix: usize,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pins = self.visible_pins();
        let current = self.quick.current(&pins);
        let tiles = pins.into_iter().map(|f| {
            let active = focused && current == Some(f);
            let (icon, value) = self.tile_value(f);
            let ink = if active { c.primary } else { c.foreground };
            let base = v_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .h(rems(4.55))
                .gap_1p5()
                .rounded(rems(0.86))
                .id(SharedString::from(format!("ov-tile-{}", f.key())))
                .role(Role::Button)
                .aria_selected(active)
                .aria_label(f.label())
                .border_2()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, _, cx| {
                        view.stack.set_focused_row(ix);
                        view.quick.pressed = Some(std::time::Instant::now());
                        if !view.quick.moving {
                            view.quick.selected = Some(f);
                        }
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.stack.current() != DrawerPane::Root(Tab::Menu) {
                        return;
                    }
                    let held = view
                        .quick
                        .pressed
                        .take()
                        .is_some_and(|t| t.elapsed().as_millis() >= 460);
                    if view.quick.moving {
                        if let Some(source) = view.quick.current(&view.visible_pins())
                            && let Some(from) = view.favorites.iter().position(|x| *x == source)
                            && let Some(to) = view.favorites.iter().position(|x| *x == f)
                            && from != to
                        {
                            view.favorites.swap(from, to);
                            view.save_pins(cx);
                        }
                        view.quick.end_reorder();
                        cx.notify();
                        return;
                    }
                    view.quick.selected = Some(f);
                    view.stack.set_focused_row(ix);
                    if held {
                        view.quick.moving = true;
                    } else {
                        view.quick_input(Input::Confirm, cx);
                    }
                    cx.notify();
                }));
            bp_selectable_style(base, active, false, c)
                .child(Icon::new(icon).size(rems(1.44)).text_color(ink))
                .child(
                    div()
                        .max_w_full()
                        .px_1()
                        .truncate()
                        .font_semibold()
                        .text_size(rems(if f == F::Hud && cfg!(target_os = "linux") {
                            0.72
                        } else {
                            0.82
                        }))
                        .text_color(ink)
                        .child(value),
                )
        });
        v_flex()
            .flex_shrink_0()
            .gap_2()
            .child(h_flex().w_full().gap_2().children(tiles))
            .children(current.filter(|_| focused).map(|f| {
                h_flex()
                    .gap_2()
                    .justify_center()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.primary)
                    .children(
                        self.quick
                            .moving
                            .then(|| t("bigpicture.overlay.drawer.move")),
                    )
                    .child(f.label())
            }))
            .into_any_element()
    }
}
