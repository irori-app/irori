//! The `Settings -> Controller -> Shortcuts` full-bleed panel:
//!
//! Renders two aligned cards:
//! 1. `BIG PICTURE`: unified `Open with` controller trigger (`Hold Start`,
//!    `Hold Select`, `Press Guide`, or `Off`) and `Switch between game and
//!    Big Picture` (`Select + Start` / platform keyboard hotkey).
//! 2. `IN-GAME SHORTCUTS`: `Take screenshot`, `Mark moment`, `Adjust volume`
//!    (with inline `Step 2% / 5% / 10%` pills and `Volume indicator` switch),
//!    and Linux-only `Save replay` (`gpu-screen-recorder`), plus direct Linux
//!    desktop shortcut setup when portal shortcuts are not yet bound.

mod preview;

use std::collections::HashMap;
use std::sync::Arc;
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
    AnyElement, AnyWindowHandle, ClipboardItem, Context, Entity, Image, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rems,
};
use irori_bigpicture::gamepad::bindings::ButtonMap;
use irori_bigpicture::gamepad::drawing::{Colours, Shape};
use irori_bigpicture::gamepad::{self, ControllerKind, PadButton};
use irori_bigpicture::overlay::support::{Os, Support};
use irori_core::settings::OverlayChordAction;
use irori_services::ShortcutState;
use irori_ui::art::LruImageCache;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, surface_inset};
use irori_ui::{backend, models};

use crate::controller_map::CONTROLLER_MAX_WIDTH_REM;
use crate::controller_map::overlay_shortcuts::{
    chord_action_label, open_big_picture_description, render_open_big_picture_dropdown,
    render_screenshot_key_dropdown, render_single_chord_dropdown, render_volume_chord_dropdown,
    render_volume_indicator_toggle, render_volume_step_pills,
};
use crate::controller_map::render_text_keycap;
use crate::controllers::{active_controller, selected_controller_model};
use crate::widgets::{
    CAPSULE_RADIUS, group_header, group_panel, info_tip_icon, label_with_tooltip,
};

use preview::HoveredShortcutRow;

/// Whether the Linux desktop global-shortcut setup button should be shown for
/// `os` in `shortcut` state (never on Windows or macOS, which use native hotkeys).
fn shows_linux_shortcut_setup(os: Os, shortcut: &ShortcutState) -> bool {
    os == Os::Linux && matches!(shortcut, ShortcutState::Off)
}

/// Whether the `Save replay` row applies on `os` (`gpu-screen-recorder` is Linux-only).
fn shows_replay_shortcut_row(os: Os) -> bool {
    os == Os::Linux
}

/// Platform keyboard shortcut label for switching between a running game and
/// Big Picture (`Ctrl+Shift+O` on Windows, `⌃⇧O` on macOS, none on Linux).
fn switch_keyboard_label(os: Os) -> Option<&'static str> {
    match os {
        Os::Windows => Some("Ctrl+Shift+O"),
        Os::MacOs => Some("⌃⇧O"),
        Os::Linux | Os::Other => None,
    }
}

/// Renders the `BIG PICTURE` and `IN-GAME SHORTCUTS` cards, following
/// connected controllers and settings live.
pub(crate) struct OverlayPanel {
    shortcut: ShortcutState,
    asking_shortcuts: bool,
    copied_commands: bool,
    hovered_row: Option<HoveredShortcutRow>,
    images: Entity<LruImageCache>,
    base_svgs: HashMap<(Shape, Colours), Arc<Image>>,
    window_handle: Option<AnyWindowHandle>,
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
        let images = LruImageCache::new(16, cx);
        cx.on_release(|this: &mut Self, cx| {
            let window_handle = this.window_handle;
            for (_, img) in this.base_svgs.drain() {
                if let Some(wh) = window_handle {
                    irori_ui::art::drop_image_asset_in(img, wh, cx);
                } else {
                    irori_ui::art::drop_image_asset(img, None, cx);
                }
            }
        })
        .detach();
        Self {
            shortcut: if Os::current() == Os::Linux {
                backend(cx).clip_shortcut()
            } else {
                ShortcutState::Unavailable
            },
            asking_shortcuts: false,
            copied_commands: false,
            hovered_row: None,
            images,
            base_svgs: HashMap::new(),
            window_handle: None,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn hovered_row_id(&self) -> Option<&'static str> {
        self.hovered_row.map(|r| match r {
            HoveredShortcutRow::OpenWith => "open_with",
            HoveredShortcutRow::Switch => "switch",
            HoveredShortcutRow::Screenshot => "screenshot",
            HoveredShortcutRow::Moment => "moment",
            HoveredShortcutRow::Volume => "volume",
            HoveredShortcutRow::Replay => "replay",
        })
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

    fn render_linux_system_cell(&self, tip_key: &'static str, cx: &Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.kb_system")),
            )
            .child(info_tip_icon(
                tip_key,
                t("settings.controller_map.overview.kb_system_tip"),
                cx,
            ))
            .into_any_element()
    }

    fn render_linux_key_cell(&self, is_clip: bool, cx: &Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let tip_key = if is_clip {
            "overlay-kb-system-clip"
        } else {
            "overlay-kb-system-shot"
        };
        match &self.shortcut {
            ShortcutState::Portal { clip, screenshot } => {
                let key = if is_clip { clip } else { screenshot };
                match key.as_deref() {
                    Some(k) if !k.is_empty() => render_text_keycap(k.to_owned(), cx),
                    Some(_) => self.render_linux_system_cell(tip_key, cx),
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
            ShortcutState::Commands(_) => self.render_linux_system_cell(tip_key, cx),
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
                .px_4()
                .py_3()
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

    fn render_shortcuts_sections(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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

        self.window_handle = Some(window.window_handle());
        let vis_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let avail_w_rem = (vis_rem - 25.0).clamp(0.0, CONTROLLER_MAX_WIDTH_REM - 4.5);
        let split_preview = avail_w_rem >= 64.0;
        let compact = vis_rem < 56.0;
        let ctrl_w = if compact { rems(8.75) } else { rems(10.5) };
        let kb_w = if compact { rems(7.25) } else { rems(9.5) };

        let (fg, muted_fg, bg, primary) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.background,
                theme.primary,
            )
        };
        let border = hairline_color(cx);
        let hovered_row = self.hovered_row;

        let col_header = || {
            h_flex()
                .w_full()
                .min_w_0()
                .px_4()
                .py_2()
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
                )
        };

        let table_row = |selector: &'static str,
                         row_kind: HoveredShortcutRow,
                         action_el: AnyElement,
                         ctrl_el: AnyElement,
                         kb_el: AnyElement,
                         cx: &mut Context<Self>| {
            let active = hovered_row == Some(row_kind);
            h_flex()
                .id(selector)
                .debug_selector(move || selector.to_owned())
                .w_full()
                .min_w_0()
                .px_4()
                .py_3()
                .gap_2p5()
                .items_center()
                .border_t_1()
                .border_color(border)
                .when(active, |d| d.bg(primary.opacity(0.08)))
                .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                    if *is_hovered {
                        if this.hovered_row != Some(row_kind) {
                            this.hovered_row = Some(row_kind);
                            cx.notify();
                        }
                    } else if this.hovered_row == Some(row_kind) {
                        this.hovered_row = None;
                        cx.notify();
                    }
                }))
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

        // --- Card 1: BIG PICTURE ---
        let open_with_action = v_flex()
            .min_w_0()
            .gap_0p5()
            .child(label_with_tooltip(
                t("settings.overlay.open_with"),
                Some((
                    SharedString::new_static("overlay-open-with-tip"),
                    t("settings.overlay.open_with_tip"),
                )),
                muted_fg,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(open_big_picture_description(
                        app.ui.big_picture_hold_button,
                        shown,
                    )),
            )
            .into_any_element();
        let open_with_ctrl =
            render_open_big_picture_dropdown(app.ui.big_picture_hold_button, shown, cx);

        let switch_action = v_flex()
            .min_w_0()
            .gap_0p5()
            .child(label_el(t("settings.overlay.switch_game_bp")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.overlay.switch_game_bp_desc")),
            )
            .into_any_element();
        let switch_chord = format!(
            "{} + {}",
            shown.button_label(PadButton::Select),
            shown.button_label(PadButton::Start)
        );
        let switch_ctrl = div()
            .px_2p5()
            .py_1()
            .rounded(CAPSULE_RADIUS)
            .border_1()
            .border_color(border)
            .bg(bg.opacity(0.5))
            .text_xs()
            .font_medium()
            .text_color(fg)
            .child(switch_chord)
            .into_any_element();
        let switch_kb = match switch_keyboard_label(os) {
            Some(label) => render_text_keycap(label, cx),
            None => muted_dash(),
        };

        let bp_open_row = table_row(
            "overlay-row-open-with",
            HoveredShortcutRow::OpenWith,
            open_with_action,
            open_with_ctrl,
            muted_dash(),
            cx,
        );
        let bp_switch_row = table_row(
            "overlay-row-switch",
            HoveredShortcutRow::Switch,
            switch_action,
            switch_ctrl,
            switch_kb,
            cx,
        );
        let big_picture_card = v_flex()
            .w_full()
            .min_w_0()
            .debug_selector(|| "overlay-big-picture-card".into())
            .child(group_header(
                t("settings.group.big_picture"),
                None,
                true,
                cx,
            ))
            .child(
                group_panel(cx)
                    .child(col_header())
                    .child(bp_open_row)
                    .child(bp_switch_row),
            );

        // --- Card 2: IN-GAME SHORTCUTS ---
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

        let ingame_header = h_flex()
            .w_full()
            .min_w_0()
            .pt_4()
            .pb_1()
            .gap_2()
            .items_center()
            .justify_between()
            .child(irori_ui::style::caption(t("settings.group.overlay"), cx))
            .children(linux_setup_btn);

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

        let volume_controls = h_flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1p5()
            .child(render_volume_step_pills(overlay, cx))
            .child(div().h(rems(0.875)).w(px(1.0)).bg(border))
            .child(render_volume_indicator_toggle(overlay.level_notice, cx));

        let volume_action = v_flex()
            .min_w_0()
            .gap_1p5()
            .child(label_el(t(
                "settings.controller_map.overview.action_volume",
            )))
            .child(volume_controls)
            .into_any_element();
        let volume_ctrl = render_volume_chord_dropdown(overlay, shown, cx);

        let replay_row = shows_replay_shortcut_row(os).then(|| {
            let replay_ctrl = render_single_chord_dropdown(
                "overlay-chord-clip",
                OverlayChordAction::Clip,
                overlay,
                shown,
                cx,
            );
            let replay_kb = self.render_linux_key_cell(true, cx);
            table_row(
                "overlay-row-replay",
                HoveredShortcutRow::Replay,
                label_el(chord_action_label(OverlayChordAction::Clip)),
                replay_ctrl,
                replay_kb,
                cx,
            )
        });

        let commands_block = (os == Os::Linux)
            .then(|| self.render_commands_block(cx))
            .flatten();

        let row_shot = table_row(
            "overlay-row-screenshot",
            HoveredShortcutRow::Screenshot,
            label_el(chord_action_label(OverlayChordAction::Screenshot)),
            screenshot_ctrl,
            screenshot_kb,
            cx,
        );
        let row_moment = table_row(
            "overlay-row-moment",
            HoveredShortcutRow::Moment,
            label_el(chord_action_label(OverlayChordAction::Moment)),
            moment_ctrl,
            muted_dash(),
            cx,
        );
        let row_volume = table_row(
            "overlay-row-volume",
            HoveredShortcutRow::Volume,
            volume_action,
            volume_ctrl,
            muted_dash(),
            cx,
        );

        let ingame_card = v_flex()
            .w_full()
            .min_w_0()
            .debug_selector(|| "overlay-shortcuts-table".into())
            .child(ingame_header)
            .child(
                group_panel(cx)
                    .child(col_header())
                    .child(row_shot)
                    .child(row_moment)
                    .child(row_volume)
                    .children(replay_row)
                    .children(commands_block),
            );

        let cards_col = v_flex()
            .flex_1()
            .min_w_0()
            .child(big_picture_card)
            .child(ingame_card);

        if split_preview {
            let preview_w = (avail_w_rem * 0.36).clamp(26.0, 42.0);
            let svg_w = (preview_w - 4.0).clamp(21.0, 36.0);
            let preview_card = self.render_controller_preview_card(
                shown,
                app.ui.big_picture_hold_button,
                overlay,
                os,
                svg_w,
                cx,
            );
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_5()
                .child(cards_col)
                .child(
                    div()
                        .w(rems(preview_w))
                        .flex_shrink_0()
                        .pt_6()
                        .child(preview_card),
                )
                .into_any_element()
        } else if avail_w_rem >= 42.0 {
            let svg_w = (avail_w_rem * 0.48).clamp(18.0, 26.0);
            let preview_card = self.render_controller_preview_card(
                shown,
                app.ui.big_picture_hold_button,
                overlay,
                os,
                svg_w,
                cx,
            );
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(cards_col)
                .child(preview_card)
                .into_any_element()
        } else {
            cards_col.into_any_element()
        }
    }
}

impl Render for OverlayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(self.render_shortcuts_sections(window, cx))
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
    }

    #[test]
    fn replay_row_is_linux_only_and_switch_hotkey_matches_platform() {
        assert!(shows_replay_shortcut_row(Os::Linux));
        assert!(!shows_replay_shortcut_row(Os::Windows));
        assert!(!shows_replay_shortcut_row(Os::MacOs));
        assert_eq!(switch_keyboard_label(Os::Windows), Some("Ctrl+Shift+O"));
        assert_eq!(switch_keyboard_label(Os::MacOs), Some("⌃⇧O"));
        assert_eq!(switch_keyboard_label(Os::Linux), None);
    }
}
