//! In-game shortcuts table and Guide chord dropdown editors for Overview.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_bigpicture::gamepad::bindings::REBINDABLE;
use irori_bigpicture::gamepad::{ControllerKind, PadButton};
use irori_bigpicture::overlay::support::{Os, Support, shortcut_label};
use irori_core::settings::{OverlayChordAction, OverlayPrefs, VolumeChordMode};
use irori_services::ShortcutState;
use irori_ui::backend;
use irori_ui::i18n::t;

use super::super::{ButtonMapPanel, guide_label};

use super::*;

impl ButtonMapPanel {
    /// Unified `Action | Controller | Keyboard` table for the `In a game` context.
    pub(super) fn render_in_game_table(
        &self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, fg, muted_fg, secondary, bg, primary, radius_lg) = (
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.secondary,
            theme.background,
            theme.primary,
            theme.radius_lg,
        );
        let overlay_on = overlay.enabled;
        let support = Support::current();
        let clip_shortcuts = backend(cx).clip_shortcut();

        let header = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_3()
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
                    .w(rems(11.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_controller")),
            )
            .child(
                div()
                    .w(rems(9.5))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.col_keyboard")),
            );

        let overlay_off_banner = (!overlay_on).then(|| Self::render_overlay_off_banner(cx));

        let table_row = |action_el: AnyElement, ctrl_el: AnyElement, kb_el: AnyElement| {
            h_flex()
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .items_center()
                .border_t_1()
                .border_color(border.opacity(0.6))
                .child(div().flex_1().min_w_0().child(action_el))
                .child(
                    h_flex()
                        .w(rems(11.5))
                        .flex_shrink_0()
                        .items_center()
                        .child(ctrl_el),
                )
                .child(
                    h_flex()
                        .w(rems(9.5))
                        .flex_shrink_0()
                        .items_center()
                        .child(kb_el),
                )
        };

        let muted_dash = || {
            div()
                .text_xs()
                .text_color(muted_fg.opacity(0.65))
                .child("-")
                .into_any_element()
        };

        // Row 1: Open the overlay
        let open_overlay_ctrl = h_flex()
            .gap_1p5()
            .items_center()
            .when(!overlay_on, |r| r.opacity(0.5))
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.tap_prefix")),
            )
            .child(render_text_keycap(guide_label(shown), cx))
            .into_any_element();
        let open_overlay_kb = if support.shortcut {
            div()
                .when(!overlay_on, |d| d.opacity(0.5))
                .child(render_text_keycap(shortcut_label(Os::current()), cx))
                .into_any_element()
        } else {
            muted_dash()
        };

        // Row 2: Take a screenshot
        let screenshot_ctrl = self.render_single_chord_dropdown(
            "overview-chord-screenshot",
            OverlayChordAction::Screenshot,
            overlay,
            shown,
            !overlay_on,
            cx,
        );
        let screenshot_kb =
            if support.shortcut {
                let key_text = if cfg!(target_os = "macos") {
                    "⌃⇧S"
                } else {
                    "Ctrl+Shift+S"
                };
                let enabled = overlay.screenshot_key;
                Button::new("overview-kb-screenshot")
                    .outline()
                    .small()
                    .rounded_full()
                    .dropdown_caret(true)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .when(!enabled, |r| r.opacity(0.6))
                            .when(!enabled, |r| {
                                r.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted_fg)
                                        .child(t("settings.controller_map.overview.off")),
                                )
                            })
                            .child(render_text_keycap(key_text, cx)),
                    )
                    .dropdown_menu(move |menu, _, _| {
                        menu.item(PopupMenuItem::new(key_text).checked(enabled).on_click(
                            |_, _, cx| {
                                save_overlay(cx, |o| o.screenshot_key = true);
                            },
                        ))
                        .item(
                            PopupMenuItem::new(t("settings.controller_map.overview.off"))
                                .checked(!enabled)
                                .on_click(|_, _, cx| {
                                    save_overlay(cx, |o| o.screenshot_key = false);
                                }),
                        )
                    })
                    .into_any_element()
            } else {
                render_portal_key_cell(&clip_shortcuts, false, cx)
            };

        // Row 3: Save the replay (works even with overlay off)
        let replay_ctrl = self.render_single_chord_dropdown(
            "overview-chord-clip",
            OverlayChordAction::Clip,
            overlay,
            shown,
            false,
            cx,
        );
        let replay_kb = render_portal_key_cell(&clip_shortcuts, true, cx);

        // Row 4: Mark a moment
        let moment_ctrl = self.render_single_chord_dropdown(
            "overview-chord-moment",
            OverlayChordAction::Moment,
            overlay,
            shown,
            !overlay_on,
            cx,
        );

        // Row 5: Volume up / down + inline `In steps of 2% 5% 10%` pills
        let current_step = overlay.volume_step() as u32;
        let step_pills = VOLUME_STEP_PRESETS.into_iter().fold(
            h_flex()
                .gap_1()
                .items_center()
                .when(!overlay_on, |r| r.opacity(0.5))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .mr_1()
                        .child(t("settings.controller_map.overview.in_steps_of")),
                ),
            |row, step| {
                let active = current_step == step;
                row.child(
                    div()
                        .id(("overview-vol-step", step as usize))
                        .debug_selector(move || format!("overview-vol-step-{step}"))
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .text_xs()
                        .font_medium()
                        .text_color(if active { fg } else { muted_fg })
                        .bg(if active {
                            primary.opacity(0.20)
                        } else {
                            bg.opacity(0.5)
                        })
                        .border_1()
                        .border_color(if active { primary } else { border })
                        .on_click(move |_, _, cx| {
                            save_overlay(cx, |o| o.volume_step = step);
                        })
                        .child(format!("{step}%")),
                )
            },
        );
        let volume_action = v_flex()
            .gap_1p5()
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t("settings.controller_map.overview.action_volume")),
            )
            .child(step_pills)
            .into_any_element();
        let volume_ctrl = self.render_volume_chord_dropdown(overlay, shown, !overlay_on, cx);

        let steam_footer = h_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(border.opacity(0.6))
            .bg(bg.opacity(0.25))
            .child(
                Icon::new(IconName::Info)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(muted_fg),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.overview.steam_guide_note")),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(radius_lg)
            .bg(secondary.opacity(0.32))
            .border_1()
            .border_color(border)
            .child(header)
            .children(overlay_off_banner)
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(t("settings.controller_map.overview.action_open_overlay"))
                    .into_any_element(),
                open_overlay_ctrl,
                open_overlay_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Screenshot))
                    .into_any_element(),
                screenshot_ctrl,
                screenshot_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Clip))
                    .into_any_element(),
                replay_ctrl,
                replay_kb,
            ))
            .child(table_row(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(fg)
                    .child(chord_action_label(OverlayChordAction::Moment))
                    .into_any_element(),
                moment_ctrl,
                muted_dash(),
            ))
            .child(table_row(volume_action, volume_ctrl, muted_dash()))
            .child(steam_footer)
            .into_any_element()
    }

    fn render_single_chord_dropdown(
        &self,
        id: &'static str,
        action: OverlayChordAction,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        dimmed: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let current_btn = overlay
            .chord_button(action)
            .and_then(PadButton::from_any_id);

        let content = match current_btn {
            Some(btn) => h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(guide_label(shown)),
                )
                .child(div().text_xs().text_color(muted_fg).child("+"))
                .child(render_button_badge(btn, shown, cx))
                .into_any_element(),
            None => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.controller_map.overview.off"))
                .into_any_element(),
        };

        let current_id = current_btn.map(PadButton::id);
        Button::new(id)
            .debug_selector(move || id.to_owned())
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .when(dimmed, |b| b.opacity(0.52))
            .child(content)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.item(
                    PopupMenuItem::new(t("settings.controller_map.overview.off"))
                        .checked(current_id.is_none())
                        .on_click(move |_, _, cx| {
                            save_overlay(cx, |o| o.set_chord_button(action, None));
                        }),
                );
                for btn in REBINDABLE {
                    let btn_id = btn.id();
                    let label: SharedString =
                        format!("{} + {}", guide_label(shown), shown.button_label(btn)).into();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(current_id == Some(btn_id))
                            .on_click(move |_, _, cx| {
                                save_overlay(cx, |o| o.set_chord_button(action, Some(btn_id)));
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn render_volume_chord_dropdown(
        &self,
        overlay: &OverlayPrefs,
        shown: ControllerKind,
        dimmed: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let current_mode = overlay.volume_chord_mode();

        let content = match current_mode {
            Some(mode) => h_flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(guide_label(shown)),
                )
                .child(div().text_xs().text_color(muted_fg).child("+"))
                .child(render_text_keycap(volume_mode_glyph(mode, shown), cx))
                .into_any_element(),
            None => div()
                .text_xs()
                .text_color(muted_fg)
                .child(t("settings.controller_map.overview.off"))
                .into_any_element(),
        };

        Button::new("overview-chord-volume")
            .debug_selector(|| "overview-chord-volume".into())
            .outline()
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .when(dimmed, |b| b.opacity(0.52))
            .child(content)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.item(
                    PopupMenuItem::new(t("settings.controller_map.overview.off"))
                        .checked(current_mode.is_none())
                        .on_click(|_, _, cx| {
                            save_overlay(cx, |o| o.set_volume_chord_mode(None));
                        }),
                );
                for mode in VolumeChordMode::ALL {
                    menu = menu.item(
                        PopupMenuItem::new(volume_mode_menu_label(mode, shown))
                            .checked(current_mode == Some(mode))
                            .on_click(move |_, _, cx| {
                                save_overlay(cx, |o| o.set_volume_chord_mode(Some(mode)));
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }
}

/// Render the Linux portal / global-grabbed keyboard shortcut cell for Clip or Screenshot.
fn render_portal_key_cell(state: &ShortcutState, is_clip: bool, cx: &App) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    match state {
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
                    .child(t("settings.controller_map.overview.none"))
                    .into_any_element(),
            }
        }
        ShortcutState::Grabbed { clip, screenshot } => {
            let key = if is_clip { clip } else { screenshot };
            render_text_keycap(key.clone(), cx)
        }
        _ => div()
            .text_xs()
            .text_color(muted_fg.opacity(0.65))
            .child(t("settings.controller_map.overview.none"))
            .into_any_element(),
    }
}
