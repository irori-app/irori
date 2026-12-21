//! The `Settings -> Controller -> Shortcuts` full-bleed panel:
//! renders `BIG PICTURE` and `IN-GAME SHORTCUTS` cards alongside a responsive
//! studio controller chord preview card.

mod preview;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, ClipboardItem, Context, Entity, Image, InteractiveElement as _,
    IntoElement, ParentElement as _, Rems, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::overlay_support::{Os, Support};
use irori_core::settings::{OverlayChordAction, OverlayPrefs};
use irori_services::ShortcutState;
use irori_ui::art::LruImageCache;
use irori_ui::components::{CapsuleBtn, Pill, SectionCard, label_with_tooltip};
use irori_ui::gamepad::bindings::ButtonMap;
use irori_ui::gamepad::drawing::{Colours, Shape};
use irori_ui::gamepad::{self, ControllerKind, PadButton};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;
use irori_ui::{UiColors, backend, models};

use crate::controller_map::CONTROLLER_MAX_WIDTH_REM;
use crate::controller_map::overlay_shortcuts::{
    chord_action_label, open_big_picture_description, render_open_big_picture_dropdown,
    render_screenshot_key_dropdown, render_single_chord_dropdown, render_volume_chord_dropdown,
    render_volume_indicator_toggle, render_volume_step_pills,
};
use crate::controller_map::render_text_keycap;
use crate::controllers::{
    ControllerStripSpec, active_controller, connected_controllers, render_controller_strip,
    selected_controller_model,
};
use crate::graphics_mods::CapsuleBtnExt as _;
use crate::widgets::info_tip_icon;

use preview::{HoveredShortcutRow, PreviewInput};

fn shows_linux_shortcut_setup(os: Os, shortcut: &ShortcutState) -> bool {
    os == Os::Linux && matches!(shortcut, ShortcutState::Off)
}

fn shows_replay_shortcut_row(os: Os) -> bool {
    os == Os::Linux
}

fn switch_keyboard_label(os: Os) -> Option<&'static str> {
    match os {
        Os::Windows => Some("Ctrl+Shift+O"),
        Os::MacOs => Some("⌃⇧O"),
        Os::Linux | Os::Other => None,
    }
}

fn muted_dash(c: UiColors) -> AnyElement {
    div()
        .text_xs()
        .text_color(c.muted.opacity(0.65))
        .child("-")
        .into_any_element()
}

fn row_label(text: SharedString, c: UiColors) -> AnyElement {
    div()
        .min_w_0()
        .text_sm()
        .font_medium()
        .text_color(c.fg)
        .child(text)
        .into_any_element()
}

fn col_header(widths: (Rems, Rems), c: UiColors) -> AnyElement {
    let fixed = |w: Rems, label: SharedString| div().w(w).flex_shrink_0().child(label);
    h_flex()
        .w_full()
        .min_w_0()
        .px_4()
        .py_2()
        .gap_2p5()
        .items_center()
        .text_xs()
        .font_medium()
        .text_color(c.muted)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(t("settings.controller_map.overview.col_action")),
        )
        .child(fixed(
            widths.0,
            t("settings.controller_map.overview.col_controller"),
        ))
        .child(fixed(
            widths.1,
            t("settings.controller_map.overview.col_keyboard"),
        ))
        .into_any_element()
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
        let mut subs = Vec::new();
        if let Some(model) = gamepad::model(cx) {
            subs.push(cx.observe(&model, |_, _, cx| cx.notify()));
        }
        let settings = models(cx).settings.clone();
        subs.push(cx.observe(&settings, |_, _, cx| cx.notify()));
        let selected = selected_controller_model(cx);
        subs.push(cx.observe(&selected, |_, _, cx| cx.notify()));
        let images = LruImageCache::new(16, cx);
        cx.on_release(|this: &mut Self, cx| {
            let wh = this.window_handle;
            for (_, img) in this.base_svgs.drain() {
                if let Some(wh) = wh {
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
            _subscriptions: subs,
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
            HoveredShortcutRow::Osk => "osk",
            HoveredShortcutRow::Replay => "replay",
        })
    }

    fn set_hovered_row(&mut self, row: HoveredShortcutRow, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(row)
        } else if self.hovered_row == Some(row) {
            None
        } else {
            return;
        };
        if self.hovered_row != next {
            self.hovered_row = next;
            cx.notify();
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
        let c = UiColors::of(cx);
        let tip = if is_clip {
            "overlay-kb-system-clip"
        } else {
            "overlay-kb-system-shot"
        };
        let sys = || {
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("settings.controller_map.overview.kb_system")),
                )
                .child(info_tip_icon(
                    tip,
                    t("settings.controller_map.overview.kb_system_tip"),
                    cx,
                ))
                .into_any_element()
        };
        let off = |alpha: f32| {
            div()
                .text_xs()
                .text_color(c.muted.opacity(alpha))
                .child(t("settings.controller_map.overview.off"))
                .into_any_element()
        };
        match &self.shortcut {
            ShortcutState::Portal { clip, screenshot } => {
                match (if is_clip { clip } else { screenshot }).as_deref() {
                    Some(k) if !k.is_empty() => render_text_keycap(k.to_owned(), cx),
                    Some(_) => sys(),
                    None => off(1.0),
                }
            }
            ShortcutState::Grabbed { clip, screenshot } => {
                render_text_keycap((if is_clip { clip } else { screenshot }).clone(), cx)
            }
            ShortcutState::Commands(_) => sys(),
            ShortcutState::Off => off(0.75),
            ShortcutState::Unavailable => muted_dash(c),
        }
    }

    fn render_commands_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ShortcutState::Commands(binding) = &self.shortcut else {
            return None;
        };
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let intro = match binding.compositor {
            Some(comp) => t_args(
                "settings.replay.shortcut_commands_file",
                &[("desktop", comp.name()), ("file", comp.config_file())],
            ),
            None => t("settings.replay.shortcut_commands_other"),
        };
        let lines = binding.lines.clone();
        let (icon, label) = if self.copied_commands {
            (IconName::Check, t("settings.common.copied"))
        } else {
            (IconName::Copy, t("settings.replay.copy_lines"))
        };
        let copy_btn = CapsuleBtn::outline("overlay-copy-binding", label)
            .xs()
            .with_icon(icon)
            .on_click_fn(cx.listener(move |this, _, w, cx| {
                this.copy_compositor_commands(lines.clone(), w, cx);
            }));
        let code = surface_inset(cx)
            .w_full()
            .min_w_0()
            .p_2()
            .text_xs()
            .font_family(mono)
            .children(
                binding
                    .lines
                    .lines()
                    .map(|l| div().min_w_0().child(l.to_string())),
            );
        Some(
            v_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_1p5()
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
                                .text_color(c.muted)
                                .child(intro),
                        )
                        .child(copy_btn),
                )
                .child(code)
                .into_any_element(),
        )
    }

    fn table_row(
        &self,
        selector: &'static str,
        row_kind: HoveredShortcutRow,
        widths: (Rems, Rems),
        cells: (AnyElement, AnyElement, AnyElement),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let col = |w, el| {
            h_flex()
                .w(w)
                .min_w_0()
                .flex_shrink_0()
                .items_center()
                .child(el)
        };
        h_flex()
            .id(selector)
            .debug_selector(move || selector.to_owned())
            .w_full()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_2p5()
            .items_center()
            .when(self.hovered_row == Some(row_kind), |d| {
                d.bg(c.primary.opacity(0.08))
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_hovered_row(row_kind, *hovered, cx);
            }))
            .child(div().flex_1().min_w_0().child(cells.0))
            .child(col(widths.0, cells.1))
            .child(col(widths.1, cells.2))
            .into_any_element()
    }

    fn single_chord_row(
        &self,
        action: OverlayChordAction,
        kb: AnyElement,
        ctx: (ControllerKind, &OverlayPrefs, (Rems, Rems)),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (row_sel, chord_id, row_kind) = match action {
            OverlayChordAction::Screenshot => (
                "overlay-row-screenshot",
                "overlay-chord-screenshot",
                HoveredShortcutRow::Screenshot,
            ),
            OverlayChordAction::Moment => (
                "overlay-row-moment",
                "overlay-chord-moment",
                HoveredShortcutRow::Moment,
            ),
            OverlayChordAction::Clip => (
                "overlay-row-replay",
                "overlay-chord-clip",
                HoveredShortcutRow::Replay,
            ),
            OverlayChordAction::Osk => (
                "overlay-row-osk",
                "overlay-chord-osk",
                HoveredShortcutRow::Osk,
            ),
        };
        let c = UiColors::of(cx);
        let ctrl = render_single_chord_dropdown(chord_id, action, ctx.1, ctx.0, cx);
        self.table_row(
            row_sel,
            row_kind,
            ctx.2,
            (row_label(chord_action_label(action), c), ctrl, kb),
            cx,
        )
    }

    fn render_big_picture_card(
        &mut self,
        os: Os,
        hold_button: irori_core::settings::HoldButton,
        shown: ControllerKind,
        widths: (Rems, Rems),
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let with_desc = |title: AnyElement, desc: SharedString| {
            v_flex()
                .min_w_0()
                .gap_0p5()
                .child(title)
                .child(div().text_xs().text_color(c.muted).child(desc))
                .into_any_element()
        };
        let open_with = with_desc(
            label_with_tooltip(
                t("settings.overlay.open_with"),
                Some((
                    SharedString::new_static("overlay-open-with-tip"),
                    t("settings.overlay.open_with_tip"),
                )),
                cx,
            ),
            open_big_picture_description(hold_button, shown),
        );
        let switch_ctrl = Pill::neutral(
            format!(
                "{} + {}",
                shown.button_label(PadButton::Select),
                shown.button_label(PadButton::Start)
            )
            .into(),
        )
        .into_any_element();
        let switch_kb = switch_keyboard_label(os)
            .map(|l| render_text_keycap(l, cx))
            .unwrap_or_else(|| muted_dash(c));
        let open_ctrl = render_open_big_picture_dropdown(hold_button, shown, cx);
        SectionCard::new()
            .debug_selector("overlay-big-picture-card".into())
            .title(t("settings.group.big_picture"))
            .first(true)
            .rows(vec![
                col_header(widths, c),
                self.table_row(
                    "overlay-row-open-with",
                    HoveredShortcutRow::OpenWith,
                    widths,
                    (open_with, open_ctrl, muted_dash(c)),
                    cx,
                ),
                self.table_row(
                    "overlay-row-switch",
                    HoveredShortcutRow::Switch,
                    widths,
                    (
                        with_desc(
                            row_label(t("settings.overlay.switch_game_bp"), c),
                            t("settings.overlay.switch_game_bp_desc"),
                        ),
                        switch_ctrl,
                        switch_kb,
                    ),
                    cx,
                ),
            ])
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
        let widths = if vis_rem < 56.0 {
            (rems(8.75), rems(7.25))
        } else {
            (rems(10.5), rems(9.5))
        };
        let c = UiColors::of(cx);
        let big_picture_card =
            self.render_big_picture_card(os, app.ui.big_picture_hold_button, shown, widths, c, cx);

        // Card 2: IN-GAME SHORTCUTS
        let linux_setup_btn = shows_linux_shortcut_setup(os, &self.shortcut).then(|| {
            CapsuleBtn::outline(
                "overlay-linux-kb-setup",
                t("settings.replay.set_up_shortcuts"),
            )
            .xs()
            .with_debug("overlay-linux-kb-setup")
            .with_icon(IconName::Keyboard)
            .with_loading(self.asking_shortcuts)
            .with_disabled(self.asking_shortcuts)
            .on_click_fn(cx.listener(|this, _, _, cx| this.ask_for_shortcuts(cx)))
            .into_any_element()
        });
        let shot_kb = if support.shortcut {
            render_screenshot_key_dropdown(overlay.screenshot_key, cx)
        } else if os == Os::Linux {
            self.render_linux_key_cell(false, cx)
        } else {
            muted_dash(c)
        };
        let vol_action = v_flex()
            .min_w_0()
            .gap_1p5()
            .child(row_label(
                t("settings.controller_map.overview.action_volume"),
                c,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_1p5()
                    .child(render_volume_step_pills(overlay, cx))
                    .child(div().h(rems(0.875)).w(px(1.0)).bg(c.hairline))
                    .child(render_volume_indicator_toggle(overlay.level_notice, cx)),
            )
            .into_any_element();
        let vol_ctrl = render_volume_chord_dropdown(overlay, shown, cx);
        let row_ctx = (shown, overlay, widths);
        let replay_row = shows_replay_shortcut_row(os).then(|| {
            let kb = self.render_linux_key_cell(true, cx);
            self.single_chord_row(OverlayChordAction::Clip, kb, row_ctx, cx)
        });
        let commands = (os == Os::Linux)
            .then(|| self.render_commands_block(cx))
            .flatten();
        let ingame_card = SectionCard::new()
            .debug_selector("overlay-shortcuts-table".into())
            .title(t("settings.group.overlay"))
            .opt_header_trailing(linux_setup_btn)
            .rows(vec![
                col_header(widths, c),
                self.single_chord_row(OverlayChordAction::Screenshot, shot_kb, row_ctx, cx),
                self.single_chord_row(OverlayChordAction::Moment, muted_dash(c), row_ctx, cx),
                self.table_row(
                    "overlay-row-volume",
                    HoveredShortcutRow::Volume,
                    widths,
                    (vol_action, vol_ctrl, muted_dash(c)),
                    cx,
                ),
                self.single_chord_row(OverlayChordAction::Osk, muted_dash(c), row_ctx, cx),
            ])
            .opt_row(replay_row)
            .opt_row(commands);

        let cards_col = v_flex()
            .flex_1()
            .min_w_0()
            .child(big_picture_card)
            .child(ingame_card);
        if avail_w_rem < 42.0 {
            return cards_col.into_any_element();
        }
        let split = avail_w_rem >= 64.0;
        let preview_w = (avail_w_rem * 0.36).clamp(26.0, 42.0);
        let svg_w = if split {
            (preview_w - 4.0).clamp(21.0, 36.0)
        } else {
            (avail_w_rem * 0.48).clamp(18.0, 26.0)
        };
        let preview = self.render_controller_preview_card(
            PreviewInput {
                shown,
                hold: app.ui.big_picture_hold_button,
                overlay,
                os,
                svg_w,
            },
            cx,
        );
        if split {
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
                        .child(preview),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(cards_col)
                .child(preview)
                .into_any_element()
        }
    }
}

impl Render for OverlayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controllers = connected_controllers(cx);
        let entity = cx.entity().downgrade();
        let on_refresh: crate::controllers::RefreshCallback = std::rc::Rc::new(move |cx| {
            if let Err(err) = entity.update(cx, |_, cx| cx.notify()) {
                tracing::debug!(?err, "overlay panel dropped before refresh notify");
            }
        });
        let strip = render_controller_strip(
            &controllers,
            ControllerStripSpec {
                id_prefix: "shortcuts-controllers",
                extra_action: None,
                footer: None,
            },
            Some(on_refresh),
            cx,
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(strip)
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
                screenshot: Some("Alt+F12".into())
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
