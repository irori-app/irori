//! TV resolution and refresh-rate mode switcher with a 15-second automatic
//! revert confirmation prompt inside `Overlay::DisplaySheet`.
//!
//! Focus always starts on `Revert` (and pressing `B` reverts immediately) so an
//! unreadable TV signal never strands the user.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::displays::{Display, DisplayMode};
use irori_ui::i18n::{t, t_args};

use super::{SystemErrorCtx, system_error_message};
use crate::gamepad::GamepadInput;
use crate::view::{BigPictureView, Colors};

/// Countdown duration before an unconfirmed display mode automatically reverts.
pub const MODE_REVERT_SECONDS: u8 = 15;

/// Active mode list for a chosen monitor inside `Overlay::DisplaySheet`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisplayModePickerState {
    pub connector: String,
    pub display_label: String,
    pub current: Option<DisplayMode>,
    pub modes: Vec<DisplayMode>,
    pub ix: usize,
}

/// Active 15-second revert confirmation prompt after applying a display mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisplayModeConfirm {
    pub connector: String,
    pub display_label: String,
    pub previous: DisplayMode,
    pub applied: DisplayMode,
    pub remaining_secs: u8,
    /// `false` = `Revert` focused (safe default), `true` = `Keep changes`.
    pub focused_keep: bool,
    pub generation: u64,
}

impl DisplayModeConfirm {
    pub fn new(
        connector: String,
        display_label: String,
        previous: DisplayMode,
        applied: DisplayMode,
        generation: u64,
    ) -> Self {
        Self {
            connector,
            display_label,
            previous,
            applied,
            remaining_secs: MODE_REVERT_SECONDS,
            focused_keep: false,
            generation,
        }
    }

    /// Advance the 1-second timer; returns `true` when it expires and must
    /// automatically revert to [`Self::previous`].
    pub fn tick(&mut self) -> bool {
        self.remaining_secs = self.remaining_secs.saturating_sub(1);
        self.remaining_secs == 0
    }
}

/// Collect unique hardware display modes suitable for the TV mode picker
/// (largest resolution and highest refresh rate first).
pub(crate) fn display_mode_choices(display: &Display) -> Vec<DisplayMode> {
    let mut out = Vec::new();
    for &mode in &display.modes {
        if mode.width > 0 && mode.height > 0 && !out.contains(&mode) {
            out.push(mode);
        }
    }
    if let Some(cur) = display.current
        && cur.width > 0
        && cur.height > 0
        && !out.contains(&cur)
    {
        out.insert(0, cur);
    }
    out
}

impl BigPictureView {
    pub(crate) fn open_display_mode_picker(&mut self, display: &Display, cx: &mut Context<Self>) {
        if !irori_ui::backend(cx).supports_display_mode_switch() || display.connector.is_empty() {
            return;
        }
        let modes = display_mode_choices(display);
        if modes.is_empty() {
            return;
        }
        let ix = display
            .current
            .and_then(|cur| modes.iter().position(|m| *m == cur))
            .unwrap_or(0);
        let label = if display.label().is_empty() {
            display.connector.clone()
        } else {
            display.label()
        };
        self.system_hub.mode_picker = Some(DisplayModePickerState {
            connector: display.connector.clone(),
            display_label: label,
            current: display.current,
            modes,
            ix,
        });
        self.system_hub.mode_scroll.scroll_to_item(ix);
        cx.notify();
    }

    /// Handle controller input while either the 15-second mode confirmation or
    /// the display mode list is open. Returns `true` if handled.
    pub(crate) fn display_mode_picker_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(confirm) = self.system_hub.mode_confirm.as_mut() {
            match input {
                GamepadInput::Left | GamepadInput::Right => {
                    confirm.focused_keep = !confirm.focused_keep;
                    cx.notify();
                }
                GamepadInput::Confirm => {
                    if confirm.focused_keep {
                        self.confirm_pending_display_mode(window, cx);
                    } else {
                        self.revert_pending_display_mode(false, window, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => {
                    self.revert_pending_display_mode(false, window, cx);
                }
                _ => {}
            }
            return true;
        }

        let Some(picker) = self.system_hub.mode_picker.as_mut() else {
            return false;
        };
        let last = picker.modes.len().saturating_sub(1);
        match input {
            GamepadInput::Up => {
                picker.ix = picker.ix.saturating_sub(1);
                let next_ix = picker.ix;
                self.system_hub.mode_scroll.scroll_to_item(next_ix);
                cx.notify();
            }
            GamepadInput::Down => {
                picker.ix = (picker.ix + 1).min(last);
                let next_ix = picker.ix;
                self.system_hub.mode_scroll.scroll_to_item(next_ix);
                cx.notify();
            }
            GamepadInput::Confirm => {
                let Some(mode) = picker.modes.get(picker.ix).copied() else {
                    return true;
                };
                if picker.current == Some(mode) {
                    return true;
                }
                let connector = picker.connector.clone();
                let label = picker.display_label.clone();
                let prev = picker.current;
                self.apply_selected_display_mode(connector, label, mode, prev, window, cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.system_hub.mode_picker = None;
                cx.notify();
            }
            _ => {}
        }
        true
    }

    pub(crate) fn apply_selected_display_mode(
        &mut self,
        connector: String,
        display_label: String,
        mode: DisplayMode,
        previous_hint: Option<DisplayMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let conn_for_task = connector.clone();
        let task = irori_ui::run(cx, async move {
            b.apply_display_mode(conn_for_task, mode, previous_hint)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| match result {
                Ok(applied) => {
                    this.start_display_mode_revert_timer(
                        applied.connector,
                        display_label,
                        applied.previous,
                        applied.applied,
                        window,
                        cx,
                    );
                }
                Err(e) => {
                    tracing::warn!("applying display mode failed: {e:#}");
                    let msg = system_error_message(&e, SystemErrorCtx::Display);
                    window.push_notification(Notification::error(msg), cx);
                }
            }) {
                tracing::debug!("display mode apply update dropped: {err:#}");
            }
        })
        .detach();
    }

    fn start_display_mode_revert_timer(
        &mut self,
        connector: String,
        display_label: String,
        previous: DisplayMode,
        applied: DisplayMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_hub.mode_confirm_gen = self.system_hub.mode_confirm_gen.wrapping_add(1);
        let confirm_gen = self.system_hub.mode_confirm_gen;
        self.system_hub.mode_confirm = Some(DisplayModeConfirm::new(
            connector,
            display_label,
            previous,
            applied,
            confirm_gen,
        ));
        let timer_task = cx.spawn_in(window, async move |this, cx| {
            for _ in 0..MODE_REVERT_SECONDS {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let mut should_stop = false;
                let res = this.update_in(cx, |this, window, cx| {
                    let matches = this
                        .system_hub
                        .mode_confirm
                        .as_ref()
                        .is_some_and(|c| c.generation == confirm_gen);
                    if !matches {
                        should_stop = true;
                        return;
                    }
                    let expired = this
                        .system_hub
                        .mode_confirm
                        .as_mut()
                        .is_some_and(DisplayModeConfirm::tick);
                    if expired {
                        should_stop = true;
                        this.revert_pending_display_mode(true, window, cx);
                    } else {
                        cx.notify();
                    }
                });
                if res.is_err() || should_stop {
                    break;
                }
            }
        });
        self.system_hub.mode_revert_task = Some(timer_task);
        cx.notify();
    }

    pub(crate) fn confirm_pending_display_mode(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_hub.mode_revert_task = None;
        let Some(confirm) = self.system_hub.mode_confirm.take() else {
            return;
        };
        if let Some(picker) = self.system_hub.mode_picker.as_mut()
            && picker.connector == confirm.connector
        {
            picker.current = Some(confirm.applied);
        }
        let b = irori_ui::backend(cx);
        let connector = confirm.connector.clone();
        let applied = confirm.applied;
        let task = irori_ui::run(cx, async move {
            b.confirm_display_mode(connector, applied).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(t("bigpicture.display.mode_kept")),
                            cx,
                        );
                    }
                    Err(e) => {
                        tracing::warn!("confirming display mode failed: {e:#}");
                        let msg = system_error_message(&e, SystemErrorCtx::Display);
                        window.push_notification(Notification::error(msg), cx);
                    }
                }
                this.refresh_displays(true, cx);
                cx.notify();
            }) {
                tracing::debug!("display mode confirm update dropped: {err:#}");
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn revert_pending_display_mode(
        &mut self,
        auto_expired: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.system_hub.mode_revert_task = None;
        let Some(confirm) = self.system_hub.mode_confirm.take() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let connector = confirm.connector.clone();
        let previous = confirm.previous;
        let task = irori_ui::run(cx, async move {
            b.revert_display_mode(connector, previous).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => {
                        let key = if auto_expired {
                            "bigpicture.display.mode_auto_reverted"
                        } else {
                            "bigpicture.display.mode_reverted"
                        };
                        window.push_notification(Notification::info(t(key)), cx);
                    }
                    Err(e) => {
                        tracing::warn!("reverting display mode failed: {e:#}");
                        let msg = system_error_message(&e, SystemErrorCtx::Display);
                        window.push_notification(Notification::error(msg), cx);
                    }
                }
                this.refresh_displays(true, cx);
                cx.notify();
            }) {
                tracing::debug!("display mode revert update dropped: {err:#}");
            }
        })
        .detach();
        cx.notify();
    }

    /// Render either the 15-second mode revert confirmation panel or the
    /// hardware resolution/refresh list when active inside `Overlay::DisplaySheet`.
    pub(crate) fn render_display_mode_panel(
        &self,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(confirm) = &self.system_hub.mode_confirm {
            return Some(self.render_mode_confirm_panel(confirm, c, is_dark, cx));
        }
        let picker = self.system_hub.mode_picker.as_ref()?;
        Some(self.render_mode_list_panel(picker, c, is_dark, cx))
    }

    fn render_mode_confirm_panel(
        &self,
        confirm: &DisplayModeConfirm,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let btn = |id: &'static str, label: SharedString, focused: bool, primary: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .flex_1()
                .h(rems(2.8))
                .px_4()
                .flex()
                .items_center()
                .justify_center()
                .rounded(rems(0.75))
                .border_2()
                .font_semibold()
                .cursor_pointer()
                .map(|d| {
                    if focused {
                        d.bg(if primary {
                            c.primary
                        } else {
                            c.primary.opacity(if is_dark { 0.24 } else { 0.16 })
                        })
                        .border_color(c.primary)
                        .text_color(if primary {
                            c.primary_foreground
                        } else {
                            c.foreground
                        })
                    } else {
                        d.bg(c.foreground.opacity(0.06))
                            .border_color(c.foreground.opacity(0.14))
                            .text_color(c.foreground)
                    }
                })
                .child(label)
        };
        let revert_btn = btn(
            "bp-display-mode-revert",
            t("bigpicture.display.mode_revert"),
            !confirm.focused_keep,
            false,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.revert_pending_display_mode(false, window, cx);
            this.focus.focus(window, cx);
        }));
        let keep_btn = btn(
            "bp-display-mode-keep",
            t("bigpicture.display.mode_keep"),
            confirm.focused_keep,
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.confirm_pending_display_mode(window, cx);
            this.focus.focus(window, cx);
        }));

        v_flex()
            .id("bp-display-mode-confirm")
            .w_full()
            .p_4()
            .gap_3()
            .rounded(rems(0.85))
            .bg(c.foreground.opacity(if is_dark { 0.06 } else { 0.04 }))
            .border_1()
            .border_color(c.primary.opacity(0.5))
            .child(
                div()
                    .text_lg()
                    .font_bold()
                    .child(t("bigpicture.display.mode_confirm_title")),
            )
            .child(div().text_sm().text_color(c.muted_foreground).child(t_args(
                "bigpicture.display.mode_confirm_desc",
                &[
                    ("display", &confirm.display_label),
                    ("mode", &confirm.applied.plain()),
                    ("seconds", &confirm.remaining_secs.to_string()),
                ],
            )))
            .child(h_flex().w_full().gap_3().child(revert_btn).child(keep_btn))
            .into_any_element()
    }

    fn render_mode_list_panel(
        &self,
        picker: &DisplayModePickerState,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = picker
            .modes
            .iter()
            .enumerate()
            .map(|(i, &mode)| {
                let focused = i == picker.ix;
                let active = picker.current == Some(mode);
                let connector = picker.connector.clone();
                let label = picker.display_label.clone();
                let prev = picker.current;
                h_flex()
                    .id(SharedString::from(format!("bp-display-mode-{i}")))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .min_h(rems(3.1))
                    .px_3p5()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(rems(0.75))
                    .border_1()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.15 }))
                                .border_color(c.primary.opacity(0.88))
                        } else {
                            d.bg(c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }))
                                .border_color(c.foreground.opacity(0.08))
                                .hover(|s| s.bg(c.foreground.opacity(0.09)))
                        }
                    })
                    .child(div().font_semibold().child(mode.plain()))
                    .when(active, |d| {
                        d.child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded(px(999.))
                                        .bg(c.primary.opacity(0.16))
                                        .text_xs()
                                        .font_bold()
                                        .text_color(c.primary)
                                        .child(t("bigpicture.display.active")),
                                )
                                .child(Icon::new(IconName::Check).small().text_color(c.primary)),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = this.system_hub.mode_picker.as_mut()
                            && p.ix != i
                        {
                            p.ix = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.system_hub.mode_picker.as_mut() {
                            p.ix = i;
                        }
                        if prev != Some(mode) {
                            this.apply_selected_display_mode(
                                connector.clone(),
                                label.clone(),
                                mode,
                                prev,
                                window,
                                cx,
                            );
                        }
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .flex_shrink_1()
            .min_h_0()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.muted_foreground)
                            .child(t_args(
                                "bigpicture.display.modes_for",
                                &[("display", &picker.display_label)],
                            )),
                    )
                    .child(
                        div()
                            .id("bp-display-modes-back")
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(c.foreground.opacity(0.08))
                            .text_xs()
                            .font_semibold()
                            .cursor_pointer()
                            .child(t("bigpicture.display.modes_back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.system_hub.mode_picker = None;
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("bp-display-mode-rows")
                    .flex_shrink_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.system_hub.mode_scroll)
                    .gap_2()
                    .children(rows),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;

    #[test]
    fn mode_revert_countdown_starts_on_revert_and_expires_after_15_ticks() {
        let prev = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: Some(60_000),
        };
        let next = DisplayMode {
            width: 3840,
            height: 2160,
            refresh_mhz: Some(120_000),
        };
        let mut confirm = DisplayModeConfirm::new("HDMI-A-1".into(), "TV".into(), prev, next, 1);
        assert!(!confirm.focused_keep, "Revert must be focused by default");
        assert_eq!(confirm.remaining_secs, 15);
        for _ in 0..14 {
            assert!(!confirm.tick());
        }
        assert_eq!(confirm.remaining_secs, 1);
        assert!(confirm.tick(), "15th tick triggers automatic revert");
        assert_eq!(confirm.remaining_secs, 0);
    }

    #[gpui_kit::test]
    fn display_sheet_mode_picker_and_15s_revert_confirmation_flow(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let backend = crate::view::tests::start_backend();
        let (handle, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend, cx);
            crate::register_catalogs();
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| BigPictureView::new(window, cx))
            })
            .expect("open display sheet test window")
        });
        cx.run_until_parked();

        let mode_1080 = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: Some(60_000),
        };
        let mode_4k = DisplayMode {
            width: 3840,
            height: 2160,
            refresh_mhz: Some(120_000),
        };
        let tv = Display {
            connector: "HDMI-A-1".into(),
            name: Some("Living Room TV".into()),
            primary: true,
            enabled: true,
            current: Some(mode_1080),
            modes: vec![mode_4k, mode_1080],
            ..Default::default()
        };

        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |bp, cx| {
                bp.system_hub.displays = vec![tv.clone()];
                bp.overlay = Some(crate::view::Overlay::DisplaySheet);
                bp.open_display_mode_picker(&tv, cx);
                assert!(bp.system_hub.mode_picker.is_some());
                // Focus starts on current (1080p at ix 1); move up to 4K120 (ix 0).
                assert!(bp.display_mode_picker_input(GamepadInput::Up, window, cx));
                assert_eq!(bp.system_hub.mode_picker.as_ref().unwrap().ix, 0);
                // Confirm applies 4K120 and opens 15s revert modal.
                assert!(bp.display_mode_picker_input(GamepadInput::Confirm, window, cx));
            });
        })
        .unwrap();
        crate::view::tests::wait_for(cx, |cx| view.read(cx).system_hub.mode_confirm.is_some());

        cx.read(|cx| {
            let bp = view.read(cx);
            let confirm = bp
                .system_hub
                .mode_confirm
                .as_ref()
                .expect("15s confirmation modal opened");
            assert!(!confirm.focused_keep, "default focus is Revert");
            assert_eq!(confirm.previous, mode_1080);
            assert_eq!(confirm.applied, mode_4k);
        });

        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .unwrap();

        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |bp, cx| {
                // Pressing Back reverts immediately and closes the modal.
                assert!(bp.display_mode_picker_input(GamepadInput::Back, window, cx));
                assert!(bp.system_hub.mode_confirm.is_none());
            });
        })
        .unwrap();

        // Re-apply mode and press Guide: dismissing the overlay must revert and clear mode_confirm.
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |bp, cx| {
                assert!(bp.display_mode_picker_input(GamepadInput::Confirm, window, cx));
            });
        })
        .unwrap();
        crate::view::tests::wait_for(cx, |cx| view.read(cx).system_hub.mode_confirm.is_some());
        cx.read(|cx| assert!(view.read(cx).system_hub.mode_confirm.is_some()));

        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |bp, cx| {
                bp.route_input(GamepadInput::Guide, window, cx);
                assert!(bp.overlay.is_none());
                assert!(
                    bp.system_hub.mode_confirm.is_none(),
                    "Guide dismiss must clear and revert pending display mode confirmation"
                );
                assert!(bp.system_hub.mode_revert_task.is_none());
            });
        })
        .unwrap();
    }
}
