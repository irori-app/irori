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

use super::rows::{DotTone, QuickAccessory};
use super::{QuickAccessDrawer, QuickRow, QuickTab};
use crate::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::hooks::{BpHostAction, BpHostSnapshot};
use irori_ui_bigpicture::row_helpers::{
    bp_divider, bp_dot, bp_selectable_style, bp_step_media_volume_wheel, bp_stepper_chip,
    bp_subtext, bp_tint, bp_toggle_pill,
};
use irori_ui_bigpicture::tab_rail::bp_progress_bar;
use irori_ui_bigpicture::types::Overlay;

fn row_group(tab: QuickTab, row: &QuickRow) -> u8 {
    match (tab, row) {
        (
            QuickTab::Menu,
            QuickRow::ResumeGame(_)
            | QuickRow::OpenGameOsk
            | QuickRow::SaveClip
            | QuickRow::MarkMoment
            | QuickRow::StopGame(_),
        ) => 0,
        (QuickTab::Menu, QuickRow::OpenWindowRow(_)) => 5,
        (
            QuickTab::Menu,
            QuickRow::NavHome
            | QuickRow::NavLibrary
            | QuickRow::NavMods
            | QuickRow::ToggleDownloads
            | QuickRow::NavMediaActivity,
        ) => 2,
        (QuickTab::Menu, QuickRow::Menu(_) | QuickRow::LaunchSplash) => 3,
        (QuickTab::Menu, QuickRow::RefreshLibrary) => 4,
        (
            QuickTab::Audio,
            QuickRow::AudioOutput | QuickRow::AudioNavSounds | QuickRow::AudioStartupIntro,
        ) => 1,
        (QuickTab::Controllers, QuickRow::DisconnectController(_, _)) => 1,
        (QuickTab::System, QuickRow::UnlockKeyring) => 0,
        (
            QuickTab::System,
            QuickRow::OfflineMode | QuickRow::ObserveSteam | QuickRow::ObservePrograms,
        ) => 2,
        (QuickTab::System, _) => 1,
        _ => 0,
    }
}

fn menu_group_heading(tab: QuickTab, group: u8) -> Option<&'static str> {
    match (tab, group) {
        (QuickTab::Menu, 0) => Some("bigpicture.quick.group_now_playing"),
        (QuickTab::Menu, 5) => Some("bigpicture.quick.group_open_windows"),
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
    ) -> (Vec<AnyElement>, Option<AnyElement>) {
        let mut row_els: Vec<AnyElement> = Vec::with_capacity(rows.len());
        let mut pinned_footer: Option<AnyElement> = None;
        let mut prev_group: Option<u8> = None;
        for (i, row) in rows.into_iter().enumerate() {
            // Pin Power at the bottom of the Menu drawer so it never scrolls out of reach.
            if self.tab == QuickTab::Menu && row == QuickRow::OpenPower {
                pinned_footer = Some(self.render_quick_row(snap, i, row, i == ix, c, cx));
                continue;
            }
            let group = row_group(self.tab, &row);
            let show_divider = prev_group.is_some() && prev_group != Some(group);
            let heading = (prev_group != Some(group))
                .then(|| menu_group_heading(self.tab, group))
                .flatten();
            prev_group = Some(group);
            let item = self.render_quick_row(snap, i, row, i == ix, c, cx);
            // Keep one direct child per scrollable QuickRow so `qa_scroll.scroll_to_item(ix)` maps 1:1.
            if show_divider || heading.is_some() {
                row_els.push(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .when(show_divider, |d| d.child(bp_divider(c)))
                        .when_some(heading, |d, key| {
                            d.child(
                                div()
                                    .px_1()
                                    .pt_0p5()
                                    .text_xs()
                                    .font_bold()
                                    .text_color(c.muted_foreground)
                                    .child(t(key)),
                            )
                        })
                        .child(item)
                        .into_any_element(),
                );
            } else {
                row_els.push(item);
            }
        }
        (row_els, pinned_footer)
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
        let door_summary: Option<(SharedString, DotTone)> = match &spec.accessory {
            QuickAccessory::DoorValue { value, tone, .. } => Some((value.clone(), *tone)),
            _ => None,
        };
        let is_door = door_summary.is_some();
        let chevron = |dim: f32| {
            Icon::new(IconName::ChevronRight)
                .small()
                .text_color(if focused {
                    c.primary
                } else {
                    c.muted_foreground.opacity(dim)
                })
        };

        let accessory_el: Option<AnyElement> = match spec.accessory {
            QuickAccessory::None => None,
            QuickAccessory::Chevron => Some(chevron(0.65).into_any_element()),
            QuickAccessory::Toggle(on) => Some(bp_toggle_pill(on, c).into_any_element()),
            QuickAccessory::Stepper(val) => {
                Some(bp_stepper_chip(val, focused, c).into_any_element())
            }
            QuickAccessory::DoorValue { action_label, .. } => {
                let prompt = action_label.unwrap_or_else(|| t("bigpicture.quick.perf_open"));
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1p5()
                        .items_center()
                        .when(focused, |d| {
                            d.child(glyph(GamepadInput::Confirm, active_kind(cx), c, cx))
                                .child(bp_subtext(prompt, c.primary).font_semibold())
                        })
                        .child(chevron(0.6))
                        .into_any_element(),
                )
            }
            QuickAccessory::VolumeBar(pct) => Some(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .child(div().w(rems(4.8)).child(bp_progress_bar(
                        pct as f32 / 100.0,
                        0.4,
                        c.primary,
                        c,
                    )))
                    .child(
                        div()
                            .w(rems(2.5))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground.opacity(0.88))
                            .child(format!("{pct}%")),
                    )
                    .into_any_element(),
            ),
        };

        let label_block: AnyElement = match door_summary {
            Some((summary, tone)) => {
                let (dot_color, text_color) = match tone {
                    DotTone::Active => (c.primary, c.foreground.opacity(0.76)),
                    DotTone::Warn => (c.yellow, c.yellow),
                    DotTone::Muted => (c.muted_foreground.opacity(0.45), c.muted_foreground),
                };
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().truncate().line_height(rems(1.2)).child(spec.label))
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .child(bp_dot(0.375, dot_color))
                            .child(bp_subtext(summary, text_color).font_normal()),
                    )
                    .into_any_element()
            }
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(spec.label)
                .into_any_element(),
        };

        let base = h_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .h(rems(if is_door { 3.55 } else { 3.05 }))
            .px_3()
            .gap_2p5()
            .items_center()
            .rounded(rems(0.7))
            .border_1()
            .cursor_pointer()
            .text_base();

        let icon_fg = if spec.danger {
            c.danger
        } else if focused {
            c.primary
        } else {
            c.muted_foreground
        };

        bp_selectable_style(base, focused, spec.danger, c)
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
                Icon::new(if spec.loading {
                    IconName::LoaderCircle
                } else {
                    spec.icon
                })
                .small()
                .text_color(icon_fg),
            )
            .child(label_block)
            .when_some(accessory_el, |d, acc| d.child(acc))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.host
                    .set_overlay(Some(Overlay::Menu { ix: row_ix }), cx);
                this.activate_quick_row(click_row.clone(), window, cx);
                this.host.refocus(window, cx);
            }))
            .into_any_element()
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
