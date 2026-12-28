//! Compose & Send in-game OSK modal (`Overlay::GameOsk`).
//!
//! Used under `gamescope`, Windows, macOS, and when launched from Quick Access
//! (`Type in game`). The user composes text cleanly inside Big Picture (zero
//! input leak into the running game), copies it to the clipboard as a fallback,
//! resumes the running game, waits 150 ms for focus handoff, and injects the
//! text (+ optional Enter) via `Backend::inject_game_key`.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::text_inject::InjectedKey;
use irori_ui::i18n::t;
use irori_ui::motion::rise_in;

use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::osk::{OskKey, OskLayer, OskOutcome, OskState};
use irori_ui_bigpicture::{Colors, Overlay};

fn game_osk_key_meta(
    key: OskKey,
    layout: irori_ui_bigpicture::osk::OskLayout,
    layer: OskLayer,
) -> (SharedString, Option<IconName>, bool) {
    match key {
        OskKey::Char(ch) => {
            let shown = if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            };
            (shown, None, false)
        }
        OskKey::Shift => (t("bigpicture.osk.shift"), Some(IconName::ArrowUp), false),
        OskKey::Backspace => (SharedString::default(), Some(IconName::ArrowLeft), false),
        OskKey::Space => (t("bigpicture.osk.space"), None, false),
        OskKey::Enter => (t("bigpicture.osk.enter"), None, false),
        OskKey::Escape => (t("bigpicture.osk.esc"), None, false),
        OskKey::Clear => (t("bigpicture.osk.clear"), None, false),
        OskKey::CycleLayout => (SharedString::new_static(layout.label()), None, false),
        OskKey::ToggleLayer => (
            t(match layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            }),
            None,
            false,
        ),
        OskKey::Done => (t("bigpicture.game_osk.send"), Some(IconName::Check), true),
    }
}

impl BpTuningView {
    pub(crate) fn open_game_osk_modal(&mut self, cx: &mut Context<Self>) {
        self.system_hub.game_osk = OskState::for_in_game();
        self.system_hub.game_osk_buffer.clear();
        self.system_hub.game_osk_press_enter = true;
        self.set_overlay(Some(Overlay::GameOsk), cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::KeyboardOpen, cx);
        cx.notify();
    }

    pub(crate) fn game_osk_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match input {
            GamepadInput::Back => {
                self.set_overlay(None, cx);
                self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuClose, cx);
                return;
            }
            GamepadInput::Menu => {
                self.system_hub.game_osk_press_enter = !self.system_hub.game_osk_press_enter;
                self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
                return;
            }
            _ => {}
        }
        let mut osk = self.system_hub.game_osk;
        let mut buf = std::mem::take(&mut self.system_hub.game_osk_buffer);
        let outcome = osk.handle_input(input, &mut buf);
        self.system_hub.game_osk = osk;
        self.system_hub.game_osk_buffer = buf;
        match outcome {
            OskOutcome::CloseToGrid | OskOutcome::SpecialKey(OskKey::Enter) => {
                self.send_game_osk_buffer(window, cx);
            }
            OskOutcome::SpecialKey(OskKey::Escape) => {
                self.send_single_game_key(InjectedKey::Escape, window, cx);
            }
            OskOutcome::QueryChanged => {
                self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::KeyboardKey, cx);
            }
            OskOutcome::LayerChanged => {
                self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
            }
            _ => {}
        }
    }

    fn send_single_game_key(
        &mut self,
        key: InjectedKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_overlay(None, cx);
        self.host.run_action(
            irori_ui_bigpicture::hooks::BpHostAction::ClearBgGrab,
            window,
            cx,
        );
        let b = irori_ui::backend(cx);
        let Some(target) = b
            .activity
            .snapshot()
            .unique_entry()
            .filter(|e| !b.concealed(&e.game))
            .cloned()
        else {
            cx.notify();
            return;
        };
        self.host.run_action(
            irori_ui_bigpicture::hooks::BpHostAction::ResumeRunningGame(target.game.clone()),
            window,
            cx,
        );
        let b_task = b.clone();
        irori_ui::run(cx, async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if b_task.activity.snapshot().unique_entry() != Some(&target)
                || b_task.concealed(&target.game)
            {
                return Ok(());
            }
            if let Err(err) = b_task.inject_game_key(key).await {
                tracing::debug!("injecting single game key failed: {err:#}");
            }
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    fn send_game_osk_buffer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = std::mem::take(&mut self.system_hub.game_osk_buffer);
        let press_enter = self.system_hub.game_osk_press_enter;
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }
        self.set_overlay(None, cx);
        self.host.run_action(
            irori_ui_bigpicture::hooks::BpHostAction::ClearBgGrab,
            window,
            cx,
        );
        let b = irori_ui::backend(cx);
        let Some(target) = b
            .activity
            .snapshot()
            .unique_entry()
            .filter(|e| !b.concealed(&e.game))
            .cloned()
        else {
            cx.notify();
            return;
        };
        self.host.run_action(
            irori_ui_bigpicture::hooks::BpHostAction::ResumeRunningGame(target.game.clone()),
            window,
            cx,
        );
        let b_task = b.clone();
        irori_ui::run(cx, async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if b_task.activity.snapshot().unique_entry() != Some(&target)
                || b_task.concealed(&target.game)
            {
                return Ok(());
            }
            if !text.is_empty()
                && let Err(err) = b_task.inject_game_key(InjectedKey::Text(text)).await
            {
                tracing::debug!("injecting game OSK text failed: {err:#}");
            }
            if press_enter
                && b_task.activity.snapshot().unique_entry() == Some(&target)
                && let Err(err) = b_task.inject_game_key(InjectedKey::Enter).await
            {
                tracing::debug!("injecting game OSK Enter failed: {err:#}");
            }
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        cx.notify();
    }

    fn render_game_osk_rows(
        &self,
        osk: OskState,
        c: Colors,
        m: Metrics,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::Div> {
        let rows = osk.rows();
        let mut row_els = Vec::with_capacity(rows.len());

        for (ri, row) in rows.iter().enumerate() {
            let mut key_els = Vec::with_capacity(row.len());
            for (ci, &key) in row.iter().enumerate() {
                let focused = ri == osk.row && ci == osk.col;
                let (label, icon, is_done) = game_osk_key_meta(key, osk.layout, osk.layer);
                let fixed_w: Option<f32> = match key {
                    OskKey::Backspace | OskKey::Shift | OskKey::ToggleLayer => Some(5.4),
                    OskKey::CycleLayout => Some(5.4),
                    OskKey::Char(".") => Some(3.4),
                    OskKey::Clear | OskKey::Enter | OskKey::Escape => Some(4.8),
                    OskKey::Done => Some(8.5),
                    _ => None,
                };
                key_els.push(
                    h_flex()
                        .id(SharedString::from(format!("bp-game-osk-{ri}-{ci}")))
                        .role(Role::Button)
                        .map(|d| match fixed_w {
                            Some(w) => d.flex_shrink_0().w(rems(w)),
                            None => d.flex_1().min_w_0(),
                        })
                        .h(rems(if m.compact { 2.45 } else { 2.75 }))
                        .px_1p5()
                        .gap_1()
                        .items_center()
                        .justify_center()
                        .rounded(rems(0.5))
                        .border_1()
                        .cursor_pointer()
                        .text_sm()
                        .font_semibold()
                        .map(|d| {
                            if focused {
                                d.bg(c.primary)
                                    .border_color(c.ring)
                                    .text_color(c.primary_foreground)
                                    .shadow_md()
                            } else if is_done {
                                d.bg(c.primary.opacity(0.22))
                                    .border_color(c.primary.opacity(0.55))
                                    .text_color(c.foreground)
                            } else {
                                d.bg(c.foreground.opacity(if is_dark { 0.085 } else { 0.06 }))
                                    .border_color(c.foreground.opacity(0.12))
                                    .text_color(c.foreground)
                            }
                        })
                        .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                        .when(!label.is_empty(), |d| d.child(label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let mut st = this.system_hub.game_osk;
                            st.row = ri;
                            st.col = ci;
                            let mut buf = std::mem::take(&mut this.system_hub.game_osk_buffer);
                            let outcome = st.activate_key(key, &mut buf);
                            this.system_hub.game_osk = st;
                            this.system_hub.game_osk_buffer = buf;
                            match outcome {
                                OskOutcome::CloseToGrid | OskOutcome::SpecialKey(OskKey::Enter) => {
                                    this.send_game_osk_buffer(window, cx);
                                }
                                OskOutcome::SpecialKey(OskKey::Escape) => {
                                    this.send_single_game_key(InjectedKey::Escape, window, cx);
                                }
                                _ => {}
                            }
                            this.refocus(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            row_els.push(h_flex().w_full().gap_1p5().children(key_els));
        }
        row_els
    }

    pub(crate) fn render_game_osk_modal(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let osk = self.system_hub.game_osk;
        let text = self.system_hub.game_osk_buffer.clone();
        let press_enter = self.system_hub.game_osk_press_enter;
        let row_els = self.render_game_osk_rows(osk, c, m, is_dark, cx);

        let width = 50.0_f32.min(m.width - 2.0 * m.gutter);
        let card = v_flex()
            .id("bp-game-osk-modal")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.game_osk.title"))
            .w(rems(width))
            .p_6()
            .gap_4()
            .rounded(rems(1.25))
            .bg(if irori_ui::theme::reduce_transparency(cx) {
                c.popover
            } else {
                c.popover.opacity(if is_dark { 0.94 } else { 0.97 })
            })
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(Icon::new(IconName::Keyboard).text_color(c.primary))
                            .child(
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .child(t("bigpicture.game_osk.title")),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("bp-game-osk-enter-toggle")
                            .px_3()
                            .h(rems(2.1))
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .cursor_pointer()
                            .text_xs()
                            .font_semibold()
                            .map(|d| {
                                if press_enter {
                                    d.bg(c.primary.opacity(0.22))
                                        .border_1()
                                        .border_color(c.primary.opacity(0.55))
                                        .text_color(c.primary)
                                } else {
                                    d.bg(c.foreground.opacity(0.08))
                                        .text_color(c.muted_foreground)
                                }
                            })
                            .child(t(if press_enter {
                                "bigpicture.game_osk.press_enter_on"
                            } else {
                                "bigpicture.game_osk.press_enter_off"
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.system_hub.game_osk_press_enter =
                                    !this.system_hub.game_osk_press_enter;
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(rems(3.0))
                    .px_3p5()
                    .items_center()
                    .rounded(rems(0.65))
                    .bg(c.background.opacity(if is_dark { 0.65 } else { 0.35 }))
                    .border_1()
                    .border_color(c.primary.opacity(0.6))
                    .child(if text.is_empty() {
                        div()
                            .text_base()
                            .text_color(c.muted_foreground)
                            .child(t("bigpicture.game_osk.placeholder"))
                            .into_any_element()
                    } else {
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_0p5()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_lg()
                                    .font_semibold()
                                    .child(text),
                            )
                            .child(
                                div()
                                    .w(rems(0.16))
                                    .h(rems(1.2))
                                    .rounded_full()
                                    .bg(c.primary),
                            )
                            .into_any_element()
                    }),
            )
            .child(v_flex().w_full().gap_1p5().children(row_els))
            .child({
                let kind = active_kind(cx);
                h_flex()
                    .w_full()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.foreground.opacity(0.08))
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(glyph(GamepadInput::Back, kind, c, cx))
                            .child(t("bigpicture.hint.close")),
                    )
                    .when(!irori_core::platform::in_steam_game_mode(), |d| {
                        d.child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(glyph(GamepadInput::Guide, kind, c, cx))
                                .child("+")
                                .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
                        )
                    })
            });

        let el = if irori_ui::style::reduce_motion(cx) {
            card.into_any_element()
        } else {
            rise_in("bp-game-osk-in", card, 14.0)
        };

        div()
            .size_full()
            .p(rems(m.gutter))
            .flex()
            .items_center()
            .justify_center()
            .child(el)
            .into_any_element()
    }
}
