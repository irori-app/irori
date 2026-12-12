//! The `Settings -> Controller -> In-game shortcuts` embedded panel:
//!
//! Single-source-of-truth `In-game shortcuts` table (`Action | Controller |
//! Keyboard`): Take screenshot, Mark moment, Adjust volume + inline
//! `2% / 5% / 10%` step pills, and Save replay, plus a direct Linux
//! keyboard-shortcut setup action when portal shortcuts are not yet bound.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::{self, ControllerKind};
use irori_bigpicture::overlay::support::{Os, Support};
use irori_core::settings::OverlayChordAction;
use irori_services::ShortcutState;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hairline_strong, surface_inset};
use irori_ui::{backend, models};

use crate::controller_map::overlay_shortcuts::{
    chord_action_label, render_screenshot_key_dropdown, render_single_chord_dropdown,
    render_volume_chord_dropdown, render_volume_step_pills,
};
use crate::controller_map::render_text_keycap;
use crate::controllers::{active_controller, selected_controller_model};
use crate::widgets::CAPSULE_RADIUS;

/// Whether the Linux desktop global-shortcut setup button should be shown for
/// `os` in `shortcut` state (never on Windows or macOS, which use native hotkeys).
pub(crate) fn shows_linux_shortcut_setup(os: Os, shortcut: &ShortcutState) -> bool {
    os == Os::Linux && matches!(shortcut, ShortcutState::Off)
}

/// Shows the unified `In-game shortcuts` table for this computer, following
/// connected controllers and settings live.
pub(crate) struct OverlayPanel {
    shortcut: ShortcutState,
    asking_shortcuts: bool,
    copied_commands: bool,
    _subscriptions: Vec<Subscription>,
}

impl OverlayPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subscriptions.push(cx.observe(&model, |_, _, cx| cx.notify()));
        }
        let settings = models(cx).settings.clone();
        subscriptions.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        let selected = selected_controller_model(cx);
        subscriptions.push(cx.observe(&selected, |_, _, cx| cx.notify()));
        Self {
            shortcut: if Os::current() == Os::Linux {
                backend(cx).clip_shortcut()
            } else {
                ShortcutState::Unavailable
            },
            asking_shortcuts: false,
            copied_commands: false,
            _subscriptions: subscriptions,
        }
    }

    fn ask_for_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.asking_shortcuts {
            return;
        }
        self.asking_shortcuts = true;
        cx.notify();
        let b = backend(cx).clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { b.listen_for_clip_shortcut().await });
        cx.spawn(async move |this, cx| {
            let state = task.await.unwrap_or(ShortcutState::Unavailable);
            let _ = this.update(cx, |this, cx| {
                this.asking_shortcuts = false;
                this.shortcut = state;
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_compositor_commands(
        &mut self,
        lines: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(lines));
        window.push_notification(Notification::info(t("settings.common.copied")), cx);
        self.copied_commands = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.copied_commands = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn render_linux_key_cell(&self, is_clip: bool, cx: &Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        match &self.shortcut {
            ShortcutState::Portal { clip, screenshot } => {
                let key = if is_clip { clip } else { screenshot };
                match key.as_deref() {
                    Some(k) if !k.is_empty() => render_text_keycap(k.to_owned(), cx),
                    Some(_) => div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.controller_map.overview.kb_desktop"))
                        .into_any_element(),
                    None => div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.controller_map.overview.off"))
                        .into_any_element(),
                }
            }
            ShortcutState::Grabbed { clip, screenshot } => {
                let key = if is_clip { clip } else { screenshot };
                render_text_keycap(key.clone(), cx)
            }
            ShortcutState::Commands(_) => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.controller_map.overview.kb_desktop"))
                .into_any_element(),
            ShortcutState::Off => div()
                .text_xs()
                .text_color(muted_fg.opacity(0.75))
                .child(t("settings.controller_map.overview.off"))
                .into_any_element(),
            ShortcutState::Unavailable => div()
                .text_xs()
                .text_color(muted_fg.opacity(0.65))
                .child("-")
                .into_any_element(),
        }
    }

    fn render_commands_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ShortcutState::Commands(binding) = &self.shortcut else {
            return None;
        };
        let (muted_fg, mono_font) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.mono_font_family.clone())
        };
        let border = hairline_color(cx);
        let intro = match binding.compositor {
            Some(c) => t_args(
                "settings.replay.shortcut_commands_file",
                &[("desktop", c.name()), ("file", c.config_file())],
            ),
            None => t("settings.replay.shortcut_commands_other"),
        };
        let lines = binding.lines.clone();
        let code = surface_inset(cx)
            .w_full()
            .min_w_0()
            .p_2()
            .text_xs()
            .font_family(mono_font)
            .children(
                binding
                    .lines
                    .lines()
                    .map(|line| div().min_w_0().child(line.to_string())),
            );
        Some(
            v_flex()
                .w_full()
                .pt_2p5()
                .gap_1p5()
                .border_t_1()
                .border_color(border)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(intro),
                        )
                        .child(
                            Button::new("overlay-copy-binding")
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .icon(if self.copied_commands {
                                    IconName::Check
                                } else {
                                    IconName::Copy
                                })
                                .label(if self.copied_commands {
                                    t("settings.common.copied")
                                } else {
                                    t("settings.replay.copy_lines")
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.copy_compositor_commands(lines.clone(), window, cx);
                                })),
                        ),
                )
                .child(code)
                .into_any_element(),
        )
    }

    fn render_shortcuts_table(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let os = Os::current();
        if os == Os::Linux && matches!(self.shortcut, ShortcutState::Off) && !self.asking_shortcuts
        {
            let live = backend(cx).clip_shortcut();
            if !matches!(live, ShortcutState::Off) {
                self.shortcut = live;
            }
        }
        let app = models(cx).settings.read(cx).app.clone();
        let overlay = &app.overlay;
        let actual = active_controller(cx)
            .map(|c| c.kind)
            .unwrap_or(ControllerKind::Xbox);
        let shown = ButtonMap::from_prefs(&app.controller).display_kind(actual);
        let support = Support::of(os);

        let vis_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let compact = vis_rem < 56.0;
        let ctrl_w = if compact { rems(8.75) } else { rems(10.5) };
        let kb_w = if compact { rems(7.25) } else { rems(9.5) };

        let (fg, muted_fg) = {
            let theme = cx.theme();
            (theme.foreground, theme.muted_foreground)
        };
        let border = hairline_color(cx);
        let strong_border = hairline_strong(cx);

        let linux_setup_btn = shows_linux_shortcut_setup(os, &self.shortcut).then(|| {
            Button::new("overlay-linux-kb-setup")
                .debug_selector(|| "overlay-linux-kb-setup".into())
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Keyboard)
                .label(t("settings.replay.set_up_shortcuts"))
                .loading(self.asking_shortcuts)
                .disabled(self.asking_shortcuts)
                .on_click(cx.listener(|this, _, _, cx| this.ask_for_shortcuts(cx)))
        });

        let title_bar = h_flex()
            .w_full()
            .min_w_0()
            .py_2()
            .gap_2()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted_fg)
                    .child(t("settings.overlay.shortcuts_title")),
            )
            .children(linux_setup_btn);

        let header = h_flex()
            .w_full()
            .min_w_0()
            .pb_1p5()
            .gap_2p5()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_action")),
            )
            .child(
                div()
                    .w(ctrl_w)
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_controller")),
            )
            .child(
                div()
                    .w(kb_w)
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_keyboard")),
            );

        let table_row = |selector: &'static str,
                         action_el: AnyElement,
                         ctrl_el: AnyElement,
                         kb_el: AnyElement,
                         dimmed: bool,
                         strong_divider: bool| {
            h_flex()
                .debug_selector(move || selector.to_owned())
                .w_full()
                .min_w_0()
                .py_2p5()
                .gap_2p5()
                .items_center()
                .when(strong_divider, |r| {
                    r.mt_1().border_t_2().border_color(strong_border)
                })
                .when(!strong_divider, |r| r.border_t_1().border_color(border))
                .when(dimmed, |r| r.opacity(0.50))
                .child(div().flex_1().min_w_0().child(action_el))
                .child(
                    h_flex()
                        .w(ctrl_w)
                        .min_w_0()
                        .flex_shrink_0()
                        .items_center()
                        .child(ctrl_el),
                )
                .child(
                    h_flex()
                        .w(kb_w)
                        .min_w_0()
                        .flex_shrink_0()
                        .items_center()
                        .child(kb_el),
                )
        };

        let label_el = |text: SharedString| {
            div()
                .min_w_0()
                .text_sm()
                .font_medium()
                .text_color(fg)
                .child(text)
                .into_any_element()
        };
        let muted_dash = || {
            div()
                .text_xs()
                .text_color(muted_fg.opacity(0.65))
                .child("-")
                .into_any_element()
        };

        let screenshot_ctrl = render_single_chord_dropdown(
            "overlay-chord-screenshot",
            OverlayChordAction::Screenshot,
            overlay,
            shown,
            cx,
        );
        let screenshot_kb = if support.shortcut {
            render_screenshot_key_dropdown(overlay.screenshot_key, cx)
        } else if os == Os::Linux {
            self.render_linux_key_cell(false, cx)
        } else {
            muted_dash()
        };

        let moment_ctrl = render_single_chord_dropdown(
            "overlay-chord-moment",
            OverlayChordAction::Moment,
            overlay,
            shown,
            cx,
        );

        let volume_action = v_flex()
            .min_w_0()
            .gap_1p5()
            .child(label_el(t(
                "settings.controller_map.overview.action_volume",
            )))
            .child(render_volume_step_pills(overlay, cx))
            .into_any_element();
        let volume_ctrl = render_volume_chord_dropdown(overlay, shown, cx);

        let replay_ctrl = render_single_chord_dropdown(
            "overlay-chord-clip",
            OverlayChordAction::Clip,
            overlay,
            shown,
            cx,
        );
        let replay_kb = if os == Os::Linux {
            self.render_linux_key_cell(true, cx)
        } else {
            muted_dash()
        };

        let commands_block = (os == Os::Linux)
            .then(|| self.render_commands_block(cx))
            .flatten();

        v_flex()
            .w_full()
            .min_w_0()
            .debug_selector(|| "overlay-shortcuts-table".into())
            .child(title_bar)
            .child(header)
            .child(table_row(
                "overlay-row-screenshot",
                label_el(chord_action_label(OverlayChordAction::Screenshot)),
                screenshot_ctrl,
                screenshot_kb,
                false,
                false,
            ))
            .child(table_row(
                "overlay-row-moment",
                label_el(chord_action_label(OverlayChordAction::Moment)),
                moment_ctrl,
                muted_dash(),
                false,
                false,
            ))
            .child(table_row(
                "overlay-row-volume",
                volume_action,
                volume_ctrl,
                muted_dash(),
                false,
                false,
            ))
            .child(table_row(
                "overlay-row-replay",
                label_el(chord_action_label(OverlayChordAction::Clip)),
                replay_ctrl,
                replay_kb,
                false,
                true,
            ))
            .children(commands_block)
            .into_any_element()
    }
}

impl Render for OverlayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(self.render_shortcuts_table(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_shortcut_setup_button_only_shows_on_linux_when_off() {
        assert!(shows_linux_shortcut_setup(Os::Linux, &ShortcutState::Off));
        assert!(!shows_linux_shortcut_setup(
            Os::Linux,
            &ShortcutState::Unavailable
        ));
        assert!(!shows_linux_shortcut_setup(
            Os::Linux,
            &ShortcutState::Portal {
                clip: Some("Alt+F10".into()),
                screenshot: Some("Alt+F12".into()),
            }
        ));
        assert!(!shows_linux_shortcut_setup(
            Os::Windows,
            &ShortcutState::Off
        ));
        assert!(!shows_linux_shortcut_setup(Os::MacOs, &ShortcutState::Off));
        assert!(!shows_linux_shortcut_setup(Os::Other, &ShortcutState::Off));
    }
}
