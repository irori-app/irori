//! Row and grouped-section rendering extracted from [`super::view`] to stay
//! well below the 800-line module ceiling.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    ScrollWheelEvent, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::rows::{DotTone, QuickAccessory};
use super::{QuickAccessDrawer, QuickRow, QuickTab};
use crate::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot};
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_selectable_style, bp_step_media_volume_wheel, bp_tint,
};
use irori_ui_bigpicture::tab_rail::{bp_progress_bar, bp_toggle_switch};
use irori_ui_bigpicture::types::Overlay;

fn group_heading(tab: QuickTab, row: &QuickRow) -> Option<&'static str> {
    use QuickRow::*;
    match (tab, row) {
        (QuickTab::Menu, ResumeGame(_) | ConfigureGame(_)) => {
            Some("bigpicture.quick.group_now_playing")
        }
        (QuickTab::Menu, OpenGameOsk | SaveClip | MarkMoment) => {
            Some("bigpicture.overlay.drawer.tools")
        }
        (QuickTab::Menu, StopGame(_)) => Some("bigpicture.options.tab.manage"),
        (QuickTab::Menu, OpenWindowRow(_)) => Some("bigpicture.quick.group_open_windows"),
        (QuickTab::Menu, ToggleDownloads) => Some("bigpicture.mods.sort.downloads"),
        (QuickTab::Menu, NavHome | NavLibrary | NavMods | NavMediaActivity | Customize) => {
            Some("bigpicture.idle.hint_browse")
        }
        (QuickTab::Menu, OpenPower) => Some("bigpicture.quick.tab.system"),
        (QuickTab::Performance, BackgroundFps | BackgroundMute | BackgroundPause) => {
            Some("bigpicture.perf.section.background")
        }
        (QuickTab::Performance, RestartRunningGame(_)) => {
            Some("bigpicture.overlay.drawer.section.requires_restart")
        }
        (QuickTab::Performance, _) => Some("bigpicture.quick.game_defaults"),
        (QuickTab::Audio, AudioOutput | SystemVolume | AudioNavSounds | AudioStartupIntro) => {
            Some("bigpicture.quick.device")
        }
        (QuickTab::Audio, _) => Some("bigpicture.overlay.drawer.section.media"),
        (QuickTab::Controllers, DisconnectController(_, _)) => Some("bigpicture.bluetooth.title"),
        (QuickTab::Controllers, GlyphStyle | ConfirmButton | HidePointer) => {
            Some("bigpicture.idle.hint_browse")
        }
        (QuickTab::Controllers, _) => Some("bigpicture.mods.games_heading"),
        (QuickTab::System, Brightness | OpenDisplay | OpenBluetooth) => {
            Some("bigpicture.quick.device")
        }
        (QuickTab::System, RefreshLibrary) => Some("bigpicture.tab.library"),
        (QuickTab::System, OfflineMode | OpenWifi) => Some("bigpicture.quick.network"),
        _ => None,
    }
}

impl QuickAccessDrawer {
    pub(super) fn render_grouped_quick_rows(
        &self,
        snap: &BpHostSnapshot,
        rows: Vec<QuickRow>,
        ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut row_els = Vec::with_capacity(rows.len());
        let mut prev_group = None;
        for (i, row) in rows.into_iter().enumerate() {
            let group = group_heading(self.tab, &row);
            let item = self.render_quick_row(snap, i, row, i == ix, c, cx);
            // Keep one direct child per command so item indices stay in sync.
            if let Some(key) = group
                && group != prev_group
            {
                row_els.push(
                    v_flex()
                        .flex_shrink_0()
                        .w_full()
                        .when(i > 0, |d| {
                            d.when_else(c.hearth, |el| el.pt_1(), |el| el.pt_2p5())
                        })
                        .child(
                            div()
                                .px_2()
                                .h(rems(if c.hearth { 1.86 } else { 2.25 }))
                                .line_height(rems(1.75))
                                .text_size(rems(0.8125))
                                .font_extrabold()
                                .text_color(c.primary)
                                .truncate()
                                .child(t(key).to_uppercase()),
                        )
                        .child(item)
                        .into_any_element(),
                );
            } else {
                row_els.push(item);
            }
            prev_group = group;
        }
        row_els
    }

    fn row_accessory(
        &self,
        (row_ix, row): (usize, &QuickRow),
        accessory: QuickAccessory,
        main_focus: bool,
        focused: bool,
        c: Colors,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let value_color = if main_focus {
            c.primary_foreground
        } else if focused {
            c.primary
        } else {
            c.foreground.opacity(0.88)
        };
        let adjustable =
            row.has_value() && (*row != QuickRow::SystemVolume || self.volume.value.is_some());
        match accessory {
            QuickAccessory::None => None,
            QuickAccessory::Toggle(on) => Some(bp_toggle_switch(
                on,
                false,
                Colors {
                    primary: c.green,
                    ..c
                },
            )),
            other => {
                let (value, color) = match other {
                    QuickAccessory::Stepper(val) => (Some(val), value_color),
                    QuickAccessory::DoorValue { value, tone, .. } => (
                        Some(value),
                        match tone {
                            DotTone::Warn => c.yellow,
                            DotTone::Active => value_color,
                            DotTone::Muted => c.muted_foreground,
                        },
                    ),
                    QuickAccessory::VolumeBar(pct) => (Some(format!("{pct}%").into()), value_color),
                    QuickAccessory::Download { percent, .. } => {
                        (percent.map(|p| format!("{p}%").into()), value_color)
                    }
                    _ => (None, value_color),
                };
                let arrow = |step: isize| {
                    let (id, icon) = if step < 0 {
                        ("bp-qa-decrease", IconName::ChevronLeft)
                    } else {
                        ("bp-qa-increase", IconName::ChevronRight)
                    };
                    let icon = Icon::new(icon).size(rems(1.)).flex_shrink_0().text_color(
                        if main_focus || focused && adjustable {
                            value_color
                        } else {
                            c.muted_foreground
                        },
                    );
                    if !adjustable {
                        return icon.into_any_element();
                    }
                    let target = row.clone();
                    h_flex()
                        .id(id)
                        .debug_selector(move || format!("{id}-{row_ix}"))
                        .role(Role::Button)
                        .aria_label(if step < 0 { "−" } else { "+" })
                        .flex_shrink_0()
                        .w(rems(1.625))
                        .h(rems(2.))
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(c.foreground.opacity(0.10)))
                        .child(icon)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.click_quick_row(row_ix, target.clone(), Some(step), window, cx);
                        }))
                        .into_any_element()
                };
                Some(
                    h_flex()
                        .when(!adjustable, |d| d.gap_1p5())
                        .items_center()
                        .min_w_0()
                        .max_w(gpui_kit::relative(0.48))
                        .when(adjustable, |d| d.child(arrow(-1)))
                        .when_some(value, |d, v| {
                            d.child(
                                div()
                                    .min_w_0()
                                    .text_base()
                                    .text_right()
                                    .line_clamp(2)
                                    .text_color(color)
                                    .child(v),
                            )
                        })
                        .child(arrow(1))
                        .into_any_element(),
                )
            }
        }
    }

    pub(super) fn render_quick_row(
        &self,
        snap: &BpHostSnapshot,
        row_ix: usize,
        row: QuickRow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if row == QuickRow::MediaPlayPause {
            return self.render_quick_media_transport(row_ix, focused, c, cx);
        }
        if let QuickRow::OpenWindowRow(ref win) = row
            && snap.system_hub.confirm_close_window.as_ref() == Some(&win.id)
        {
            return self.render_close_window_confirm(win, focused, c, cx);
        }
        let spec = self.quick_row_spec(snap, &row, cx);
        let is_volume = row == QuickRow::MediaVolume;
        let is_brightness = row == QuickRow::Brightness;
        let click_row = row.clone();
        let primary = self.tab == QuickTab::Menu && !self.customizing && self.pending_end.is_none();
        let main_focus = focused && primary && !spec.danger;
        let game = match (&row, &spec.accessory) {
            (QuickRow::ResumeGame(id), _) => Some(id),
            (_, QuickAccessory::Download { game, .. }) => game.as_ref(),
            _ => None,
        };
        let cover = game
            .and_then(|id| irori_ui::models(cx).library.read(cx).snapshot.get(id))
            .and_then(|game| game.cover_art().map(str::to_owned))
            .and_then(|url| irori_ui::components::art_img_cover(&url, 96, 132, false, cx));
        let meter = match &spec.accessory {
            QuickAccessory::VolumeBar(pct) => Some(*pct),
            QuickAccessory::Download { percent, .. } => *percent,
            _ => None,
        };
        let subtitle = match &spec.accessory {
            QuickAccessory::Download { action, .. } => Some(action.clone()),
            QuickAccessory::DoorValue { action_label, .. } => action_label.clone(),
            _ => None,
        };
        let has_art = cover.is_some() || subtitle.is_some();
        let accessory =
            self.row_accessory((row_ix, &row), spec.accessory, main_focus, focused, c, cx);
        let label_block = v_flex()
            .flex_1()
            .min_w_0()
            .child(div().line_clamp(2).child(spec.label))
            .when_some(subtitle, |d, sub| {
                d.child(
                    div()
                        .text_sm()
                        .truncate()
                        .font_medium()
                        .text_color(if main_focus {
                            c.primary_foreground
                        } else {
                            c.muted_foreground
                        })
                        .child(sub),
                )
            });

        let base = v_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .keyboard_focusable(cx)
            .w_full()
            .flex_shrink_0()
            .justify_center()
            .min_h(rems(
                if has_art {
                    4.625
                } else if c.hearth {
                    2.86
                } else {
                    3.125
                } + if meter.is_some() { 0.875 } else { 0. },
            ))
            .px_3()
            .py_1p5()
            .gap_2()
            .rounded(rems(0.8125))
            .when(focused, |d| d.border_2())
            .when(!focused, |d| d.border_1())
            .cursor_pointer()
            .line_height(rems(1.375))
            .text_size(rems(1.0625));

        let icon_fg = if main_focus {
            c.primary_foreground
        } else if spec.danger {
            c.danger
        } else if focused {
            c.primary
        } else {
            c.muted_foreground
        };

        bp_selectable_style(base, focused, spec.danger, c)
            .font_bold()
            .when(!spec.danger, |d| d.text_color(c.foreground))
            .when(primary && !focused, |d| {
                d.bg(c.foreground.opacity(0.))
                    .border_color(c.foreground.opacity(0.))
            })
            .when(main_focus, |d| {
                d.bg(c.primary)
                    .text_color(c.primary_foreground)
                    .font_semibold()
            })
            .when(is_volume, |d| d.on_scroll_wheel(bp_step_media_volume_wheel))
            .when(is_brightness, |d| {
                d.on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, window, cx| {
                    let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
                    if dy.abs() < 0.01 {
                        return;
                    }
                    cx.stop_propagation();
                    this.host.run_action(
                        BpHostAction::StepBrightness(if dy > 0.0 { 1 } else { -1 }),
                        window,
                        cx,
                    );
                }))
            })
            .on_mouse_move(
                cx.listener(move |this, _, window, cx| this.hover_quick_row(row_ix, window, cx)),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .when(cover.is_none(), |d| {
                        d.child(
                            Icon::new(if spec.loading {
                                IconName::LoaderCircle
                            } else {
                                spec.icon
                            })
                            .size(rems(1.3125))
                            .flex_shrink_0()
                            .text_color(icon_fg),
                        )
                    })
                    .when_some(cover, |d, art| {
                        d.child(
                            bp_art_box(Some(art), IconName::Play, icon_fg, c.muted, rems(0.375))
                                .w(rems(2.4375))
                                .h(rems(3.375)),
                        )
                    })
                    .child(label_block)
                    .when_some(accessory, |d, el| d.child(el)),
            )
            .when_some(meter, |d, pct| {
                d.child(bp_progress_bar(
                    pct as f32 / 100.,
                    0.3125,
                    if main_focus {
                        c.primary_foreground
                    } else {
                        c.primary
                    },
                    c,
                ))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.click_quick_row(row_ix, click_row.clone(), None, window, cx);
            }))
            .into_any_element()
    }

    fn click_quick_row(
        &mut self,
        ix: usize,
        row: QuickRow,
        step: Option<isize>,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_anchor = Some((self.tab, ix, row.clone()));
        self.host.set_overlay(Some(Overlay::Menu { ix }), cx);
        if let Some(step) = step {
            self.change_quick_row(row, step, window, cx);
        } else {
            self.activate_quick_row(row, window, cx);
        }
        self.host.refocus(window, cx);
    }

    fn render_close_window_confirm(
        &self,
        win: &irori_services::game_window::OpenWindow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let close_id = win.id.clone();
        h_flex()
            .id(SharedString::from(format!(
                "bp-qa-win-confirm-{}",
                win.id.element_key()
            )))
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .h(rems(3.55))
            .px_3()
            .gap_2()
            .items_center()
            .rounded(rems(0.7))
            .border_1()
            .bg(bp_tint(c.danger, c, 0.20, 0.14))
            .border_color(c.danger.opacity(0.85))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(c.danger),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.foreground)
                    .child(t_args(
                        "bigpicture.quick.close_window_confirm",
                        &[(
                            "title",
                            if win.title.is_empty() {
                                win.app.as_str()
                            } else {
                                win.title.as_str()
                            },
                        )],
                    )),
            )
            .child(
                h_flex()
                    .id("bp-qa-win-close-yes")
                    .px_2p5()
                    .h(rems(1.9))
                    .gap_1()
                    .items_center()
                    .rounded_full()
                    .bg(c.danger)
                    .text_color(c.primary_foreground)
                    .text_xs()
                    .font_bold()
                    .cursor_pointer()
                    .child(glyph(GamepadInput::Confirm, kind, c, cx))
                    .child(t("bigpicture.hint.close"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.host.run_action(
                            BpHostAction::CloseOpenWindow(close_id.clone()),
                            window,
                            cx,
                        );
                        this.host.refocus(window, cx);
                    })),
            )
            .into_any_element()
    }
}
