//! 10-foot Display selector sheet (`Overlay::DisplaySheet`) with multi-monitor
//! wireframe preview, connector/resolution/Hz/HDR/VRR badges, and immediate or
//! next-session apply (`gamescope` hint).

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_services::PowerAction;
use irori_services::displays::Display;
use irori_services::displays::DisplayApplyOutcome;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::rise_in;

use super::{SystemErrorCtx, system_error_message};
use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::{Colors, Overlay};

/// Badge shown inside a Display selector row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplayRowBadge {
    Active,
    NextSession,
}

/// Choose the status badge for a display row without overlapping wireframe borders.
pub(crate) fn display_row_badge(
    is_selected: bool,
    is_active: bool,
    pending_next_session: bool,
) -> Option<DisplayRowBadge> {
    if is_selected && pending_next_session && !is_active {
        Some(DisplayRowBadge::NextSession)
    } else if is_active || (is_selected && !pending_next_session) {
        Some(DisplayRowBadge::Active)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
enum DisplayOption {
    Auto,
    Monitor(Display),
}

impl DisplayOption {
    fn preferred_key(&self, monitor_index: Option<usize>, cx: &gpui_kit::App) -> Option<String> {
        match self {
            Self::Auto => None,
            Self::Monitor(d) => {
                if !d.connector.is_empty() {
                    Some(d.connector.clone())
                } else if let Some(uuid) = monitor_index
                    .and_then(|ix| cx.displays().get(ix).cloned())
                    .and_then(|gd| gd.uuid().ok())
                {
                    Some(uuid.to_string())
                } else {
                    d.name
                        .clone()
                        .or_else(|| monitor_index.map(|ix| format!("index:{ix}")))
                }
            }
        }
    }

    fn matches_preferred(
        &self,
        preferred: Option<&str>,
        monitor_index: Option<usize>,
        cx: &gpui_kit::App,
    ) -> bool {
        match (self, preferred) {
            (Self::Auto, None) => true,
            (Self::Monitor(d), Some(p)) => {
                (!d.connector.is_empty() && d.connector.eq_ignore_ascii_case(p))
                    || d.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(p))
                    || self
                        .preferred_key(monitor_index, cx)
                        .as_deref()
                        .is_some_and(|k| k.eq_ignore_ascii_case(p))
            }
            _ => false,
        }
    }

    fn linux_connector(&self) -> Option<String> {
        match self {
            Self::Auto => None,
            Self::Monitor(d) if !d.connector.is_empty() => Some(d.connector.clone()),
            Self::Monitor(_) => None,
        }
    }
}

/// Move the active GPUI window onto the monitor matching `preferred` on Windows
/// (or back to the primary monitor when `preferred` is `None`), using physical
/// `rcMonitor` pixel bounds from `GetMonitorInfoW`.
#[cfg(windows)]
fn move_window_to_preferred_display(
    preferred: Option<&str>,
    window: &mut Window,
    _cx: &gpui_kit::App,
) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw()
        && !irori_services::displays::move_window_to_display(win32.hwnd.get() as usize, preferred)
    {
        tracing::debug!("move_window_to_display did not reposition window");
    }
}

#[cfg(not(windows))]
fn move_window_to_preferred_display(
    _preferred: Option<&str>,
    _window: &mut Window,
    _cx: &gpui_kit::App,
) {
}

fn display_option_text(
    index: usize,
    opt: &DisplayOption,
) -> (SharedString, Option<SharedString>, Vec<SharedString>) {
    match opt {
        DisplayOption::Auto => (
            t("bigpicture.display.auto"),
            Some(t("bigpicture.display.auto_desc")),
            Vec::new(),
        ),
        DisplayOption::Monitor(d) => {
            let label = if d.label().is_empty() {
                t_args(
                    "bigpicture.display.numbered",
                    &[("index", &index.to_string())],
                )
            } else {
                SharedString::from(d.label())
            };
            let mut parts = Vec::new();
            if !d.connector.is_empty() && d.name.is_some() {
                parts.push(d.connector.clone());
            }
            if let Some(mode) = d.current {
                parts.push(mode.plain());
            }
            let sub = (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")));
            let mut tags = Vec::new();
            if d.primary {
                tags.push(t("bigpicture.display.primary"));
            }
            if d.hdr_on == Some(true) {
                tags.push(SharedString::new_static("HDR"));
            }
            if d.vrr_on == Some(true) {
                tags.push(SharedString::new_static("VRR"));
            }
            (label, sub, tags)
        }
    }
}

impl BpTuningView {
    pub(crate) fn open_display_sheet(&mut self, cx: &mut Context<Self>) {
        self.system_hub.sheet_ix = 0;
        self.system_hub.revert_unconfirmed_display_mode(cx);
        self.set_overlay(Some(Overlay::DisplaySheet), cx);
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        self.refresh_displays(true, cx);
        cx.notify();
    }

    fn display_options(&self) -> Vec<DisplayOption> {
        let mut out = Vec::with_capacity(self.system_hub.displays.len() + 1);
        out.push(DisplayOption::Auto);
        for d in &self.system_hub.displays {
            if d.enabled || !d.connector.is_empty() || d.name.is_some() {
                out.push(DisplayOption::Monitor(d.clone()));
            }
        }
        out
    }

    pub(crate) fn display_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.display_mode_picker_input(input, window, cx) {
            return;
        }
        let options = self.display_options();
        let last = options.len().saturating_sub(1);
        let ix = self.system_hub.sheet_ix.min(last);
        match input {
            GamepadInput::Up => {
                self.system_hub.sheet_ix = ix.saturating_sub(1);
            }
            GamepadInput::Down => {
                self.system_hub.sheet_ix = (ix + 1).min(last);
            }
            GamepadInput::Right => {
                if let Some(DisplayOption::Monitor(disp)) = options.get(ix) {
                    self.open_display_mode_picker(disp, cx);
                }
            }
            GamepadInput::Confirm => {
                if let Some(opt) = options.get(ix).cloned() {
                    let monitor_idx = ix.checked_sub(1);
                    self.apply_display_option(opt, monitor_idx, window, cx);
                }
            }
            GamepadInput::Alt => {
                self.refresh_displays(true, cx);
            }
            GamepadInput::Search
                if (irori_core::platform::in_gamescope_session()
                    || self.system_hub.display_saved_next_session)
                    && self
                        .host
                        .read_snapshot(cx)
                        .power_actions
                        .contains(&PowerAction::LogOut) =>
            {
                self.set_overlay(
                    Some(Overlay::Power {
                        action: PowerAction::LogOut,
                        choice: 0,
                    }),
                    cx,
                );
                cx.notify();
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.close_system_sheet(cx);
            }
            _ => {}
        }
    }

    fn apply_display_option(
        &mut self,
        option: DisplayOption,
        monitor_index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preferred = option.preferred_key(monitor_index, cx);
        let connector = option.linux_connector();
        move_window_to_preferred_display(preferred.as_deref(), window, cx);
        let b = irori_ui::backend(cx);
        let pref_for_task = preferred.clone();
        let task = irori_ui::run(cx, async move {
            b.hw.apply_preferred_display(pref_for_task, connector).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(DisplayApplyOutcome::AppliedLive) => {
                        this.system_hub.display_saved_next_session = false;
                        window.push_notification(
                            Notification::success(t("bigpicture.display.applied_live")),
                            cx,
                        );
                    }
                    Ok(DisplayApplyOutcome::SavedForNextSession) => {
                        this.system_hub.display_saved_next_session = true;
                        window.push_notification(
                            Notification::info(t("bigpicture.display.saved_next_session")),
                            cx,
                        );
                    }
                    Err(e) => {
                        tracing::warn!("display apply failed: {e:#}");
                        let msg = system_error_message(&e, SystemErrorCtx::Display);
                        window.push_notification(Notification::error(msg), cx);
                    }
                }
                this.refresh_displays(true, cx);
                cx.notify();
            }) {
                tracing::debug!("display apply update dropped: {err:#}");
            }
        })
        .detach();
    }

    fn render_display_wireframe_cards(
        &self,
        preferred: Option<&str>,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.system_hub
            .displays
            .iter()
            .enumerate()
            .map(|(i, disp)| {
                let opt = DisplayOption::Monitor(disp.clone());
                let is_selected = opt.matches_preferred(preferred, Some(i), cx);
                let is_active = is_selected || (preferred.is_none() && disp.primary);
                let num = format!("{}", i + 1);
                let sub = if !disp.connector.is_empty() {
                    disp.connector.clone()
                } else {
                    disp.label()
                };
                let click_opt = opt;
                v_flex()
                    .id(SharedString::from(format!("bp-display-wire-{i}")))
                    .role(Role::Button)
                    .flex_1()
                    .min_w(rems(8.5))
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.system_hub.sheet_ix = i + 1;
                        this.apply_display_option(click_opt.clone(), Some(i), window, cx);
                        this.refocus(window, cx);
                    }))
                    .child(
                        v_flex()
                            .w_full()
                            .h(rems(5.6))
                            .p_2()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .rounded(rems(0.65))
                            .border_2()
                            .map(|d| {
                                if is_active {
                                    d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.14 }))
                                        .border_color(c.primary)
                                } else {
                                    d.bg(c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }))
                                        .border_color(c.foreground.opacity(0.16))
                                        .hover(|s| s.border_color(c.primary.opacity(0.6)))
                                }
                            })
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(if is_active { c.primary } else { c.foreground })
                                    .child(num),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted_foreground)
                                    .child(sub),
                            ),
                    )
                    .child(
                        div()
                            .w(rems(1.4))
                            .h(rems(0.32))
                            .rounded_sm()
                            .bg(c.foreground.opacity(if is_active { 0.45 } else { 0.2 })),
                    )
                    .child(
                        div()
                            .w(rems(3.8))
                            .h(rems(0.2))
                            .rounded_full()
                            .bg(c.foreground.opacity(if is_active { 0.55 } else { 0.25 })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn render_display_option_rows(
        &self,
        options: &[DisplayOption],
        focused_ix: usize,
        preferred: Option<&str>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_dark = c.background.l < 0.5;
        let pending_next = self.system_hub.display_saved_next_session;
        let session_output = std::env::var("IRORI_SESSION_OUTPUT").ok();
        options
            .iter()
            .enumerate()
            .map(|(i, opt)| {
                let focused = i == focused_ix;
                let monitor_idx = i.checked_sub(1);
                let selected = opt.matches_preferred(preferred, monitor_idx, cx);
                let click_opt = opt.clone();
                let (title, subtitle, mut badges) = display_option_text(i, opt);
                let is_active = match (opt, session_output.as_deref()) {
                    (DisplayOption::Monitor(d), Some(out)) if !d.connector.is_empty() => {
                        d.connector.eq_ignore_ascii_case(out)
                    }
                    (DisplayOption::Monitor(d), None) if pending_next => d.primary,
                    (DisplayOption::Auto, None) => !pending_next && selected,
                    _ => !pending_next && selected,
                };
                if let Some(badge) = display_row_badge(selected, is_active, pending_next) {
                    badges.push(t(match badge {
                        DisplayRowBadge::Active => "bigpicture.display.active",
                        DisplayRowBadge::NextSession => "bigpicture.display.next_session",
                    }));
                }
                h_flex()
                    .id(SharedString::from(format!("bp-display-opt-{i}")))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .min_h(rems(3.6))
                    .px_3p5()
                    .py_2()
                    .gap_3()
                    .items_center()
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
                    .child(Icon::new(IconName::Monitor).small().text_color(
                        if selected || focused {
                            c.primary
                        } else {
                            c.muted_foreground
                        },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().font_semibold().truncate().child(title))
                            .when_some(subtitle, |d, s| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .truncate()
                                        .child(s),
                                )
                            }),
                    )
                    .children(badges.into_iter().map(|tag| {
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .py_0p5()
                            .rounded(px(999.))
                            .bg(c.primary.opacity(0.16))
                            .text_xs()
                            .font_bold()
                            .text_color(c.primary)
                            .child(tag)
                    }))
                    .when(selected, |d| {
                        d.child(Icon::new(IconName::Check).small().text_color(c.primary))
                    })
                    .when_some(
                        match opt {
                            DisplayOption::Monitor(disp)
                                if irori_ui::backend(cx).hw.supports_display_mode_switch()
                                    && !disp.connector.is_empty()
                                    && !disp.modes.is_empty() =>
                            {
                                Some(disp.clone())
                            }
                            _ => None,
                        },
                        |d, disp| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("bp-display-modes-btn-{i}")))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .bg(c.foreground.opacity(0.08))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .cursor_pointer()
                                    .child(t("bigpicture.display.modes_button"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_display_mode_picker(&disp, cx);
                                        this.refocus(window, cx);
                                    })),
                            )
                        },
                    )
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.system_hub.sheet_ix != i {
                            this.system_hub.sheet_ix = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.system_hub.sheet_ix = i;
                        this.apply_display_option(click_opt.clone(), monitor_idx, window, cx);
                        this.refocus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub(crate) fn render_display_sheet(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let in_gamescope = irori_core::platform::in_gamescope_session();
        let pending_next = self.system_hub.display_saved_next_session;
        let preferred = models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .preferred_display
            .clone();
        let options = self.display_options();
        let focused_ix = self
            .system_hub
            .sheet_ix
            .min(options.len().saturating_sub(1));

        let wireframe_cards =
            self.render_display_wireframe_cards(preferred.as_deref(), c, is_dark, cx);
        let rows =
            self.render_display_option_rows(&options, focused_ix, preferred.as_deref(), c, cx);

        let width = 42.0_f32.min(m.width - 2.0 * m.gutter);
        let card = v_flex()
            .id("bp-display-sheet")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.display.title"))
            .w(rems(width))
            .max_h(rems((m.height - 5.0).max(20.0)))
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
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .child(Icon::new(IconName::Monitor).text_color(c.primary))
                            .child(
                                div()
                                    .text_2xl()
                                    .font_bold()
                                    .child(t("bigpicture.display.title")),
                            ),
                    )
                    .when(self.system_hub.displays_loading, |d| {
                        d.child(Spinner::new())
                    }),
            )
            .when_some(
                self.render_display_mode_panel(c, is_dark, cx),
                |d, panel| d.child(panel),
            )
            .when(
                self.system_hub.mode_confirm.is_none() && self.system_hub.mode_picker.is_none(),
                |d| {
                    let mode_supported = irori_ui::backend(cx).hw.supports_display_mode_switch();
                    d.when(!wireframe_cards.is_empty(), |d| {
                        d.child(
                            h_flex()
                                .w_full()
                                .p_3()
                                .gap_3()
                                .rounded(rems(0.85))
                                .bg(c.background.opacity(if is_dark { 0.45 } else { 0.25 }))
                                .border_1()
                                .border_color(c.foreground.opacity(0.08))
                                .children(wireframe_cards),
                        )
                    })
                    .child(
                        v_flex()
                            .id("bp-display-rows")
                            .flex_shrink_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_2()
                            .children(rows),
                    )
                    .when(!mode_supported, |d| {
                        d.child(
                            div()
                                .px_1()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .child(t("bigpicture.display.modes_unsupported")),
                        )
                    })
                },
            )
            .when(
                (in_gamescope || pending_next)
                    && self
                        .host
                        .read_snapshot(cx)
                        .power_actions
                        .contains(&PowerAction::LogOut),
                |d| {
                    d.child(
                        h_flex()
                            .id("bp-display-next-session-banner")
                            .w_full()
                            .px_3p5()
                            .py_2()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .rounded(rems(0.7))
                            .bg(c.foreground.opacity(if is_dark { 0.06 } else { 0.05 }))
                            .border_1()
                            .border_color(c.foreground.opacity(0.12))
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.muted_foreground)
                                    .child(t("bigpicture.display.applies_next_session")),
                            )
                            .child(
                                h_flex()
                                    .id("bp-display-end-session")
                                    .px_2p5()
                                    .h(rems(1.9))
                                    .gap_1()
                                    .items_center()
                                    .rounded_full()
                                    .bg(c.primary)
                                    .text_color(c.primary_foreground)
                                    .text_xs()
                                    .font_bold()
                                    .cursor_pointer()
                                    .child(glyph(GamepadInput::Search, kind, c, cx))
                                    .child(t("bigpicture.menu.log_out"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.set_overlay(
                                            Some(Overlay::Power {
                                                action: PowerAction::LogOut,
                                                choice: 0,
                                            }),
                                            cx,
                                        );
                                        this.refocus(window, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                },
            );

        let body = if irori_ui::style::reduce_motion(cx) {
            card.into_any_element()
        } else {
            rise_in("bp-display-sheet-in", card, 14.0)
        };

        div()
            .size_full()
            .p(rems(m.gutter))
            .flex()
            .items_center()
            .justify_center()
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_badge_distinguishes_active_and_next_session() {
        assert_eq!(
            display_row_badge(true, true, false),
            Some(DisplayRowBadge::Active)
        );
        assert_eq!(
            display_row_badge(false, true, true),
            Some(DisplayRowBadge::Active)
        );
        assert_eq!(
            display_row_badge(true, false, true),
            Some(DisplayRowBadge::NextSession)
        );
        assert_eq!(display_row_badge(false, false, true), None);
        assert_eq!(display_row_badge(false, false, false), None);
    }
}
