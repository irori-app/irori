//! Shortcuts & saving card and per-game disclosure for [`ReplayPanel`].
//!
//! Reads the user's configured `OverlayChordAction::Clip` chord dynamically
//! instead of hardcoding `Guide + X`, and keeps `replay-shortcut-setup`
//! visible in global defaults even when Instant replay is off (so `Alt+F12`
//! screenshots remain configurable).

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px,
};
use irori_services_media_tuning::ShortcutState;
use irori_settings_schema::settings::OverlayChordAction;
use irori_ui::UiColors;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use irori_ui::settings_widgets::{CAPSULE_RADIUS, disclosure_row, group_panel, muted};

use super::{ReplayPanel, inset_bg};

impl ReplayPanel {
    fn keycap(label: impl Into<SharedString>, cx: &Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        div()
            .px_2()
            .py(px(1.5))
            .rounded(CAPSULE_RADIUS)
            .bg(inset_bg(cx))
            .border_1()
            .border_color(c.hairline)
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(c.fg)
            .child(label.into())
            .into_any_element()
    }

    fn key_label(
        key: impl Into<SharedString>,
        label: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        h_flex()
            .items_center()
            .gap_1()
            .child(Self::keycap(key, cx))
            .child(muted(label, cx).text_xs())
            .into_any_element()
    }

    fn active_clip_chord(&self, cx: &Context<Self>) -> Option<(SharedString, SharedString)> {
        let app = models(cx).settings.read(cx).app.clone();
        let kind = irori_ui::gamepad::model(cx)
            .and_then(|m| m.read(cx).controllers().first().map(|c| c.kind))
            .unwrap_or(irori_ui::gamepad::ControllerKind::Xbox);
        clip_chord_labels(&app, kind)
    }

    fn render_keyboard_slot(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.shortcut {
            ShortcutState::Portal { clip, screenshot } => {
                let mut row = h_flex().flex_wrap().justify_end().gap_x_3().gap_y_1();
                row = match clip {
                    Some(k) if !k.is_empty() => row.child(Self::key_label(
                        k.clone(),
                        t("settings.replay.shortcut_clip_short"),
                        cx,
                    )),
                    Some(_) => {
                        row.child(muted(t("settings.replay.shortcut_clip_ready"), cx).text_xs())
                    }
                    None => row
                        .child(muted(t("settings.replay.shortcut_clip_unassigned"), cx).text_xs()),
                };
                match screenshot {
                    Some(k) if !k.is_empty() => row
                        .child(Self::key_label(
                            k.clone(),
                            t("settings.replay.shortcut_screenshot_short"),
                            cx,
                        ))
                        .into_any_element(),
                    Some(_) => row
                        .child(muted(t("settings.replay.shortcut_screenshot_ready"), cx).text_xs())
                        .into_any_element(),
                    None => row.into_any_element(),
                }
            }
            ShortcutState::Grabbed { clip, screenshot } => h_flex()
                .flex_wrap()
                .justify_end()
                .gap_x_3()
                .gap_y_1()
                .child(Self::key_label(
                    clip.clone(),
                    t("settings.replay.shortcut_clip_short"),
                    cx,
                ))
                .child(Self::key_label(
                    screenshot.clone(),
                    t("settings.replay.shortcut_screenshot_short"),
                    cx,
                ))
                .into_any_element(),
            ShortcutState::Commands(binding) => {
                let intro = match binding.compositor {
                    Some(comp) => t_args(
                        "settings.replay.shortcut_commands_file",
                        &[("desktop", comp.name()), ("file", comp.config_file())],
                    ),
                    None => t("settings.replay.shortcut_commands_other"),
                };
                let lines = binding.lines.clone();
                let c = UiColors::of(cx);
                let mut copy_btn = CapsuleBtn::outline(
                    "replay-copy-binding",
                    if self.copied {
                        t("settings.common.copied")
                    } else {
                        t("settings.replay.copy_lines")
                    },
                );
                copy_btn.size = Size::XSmall;
                copy_btn.icon = Some(if self.copied {
                    IconName::Check
                } else {
                    IconName::Copy
                });
                copy_btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                    this.copy_binding(lines.clone(), w, cx);
                })));

                v_flex()
                    .w_full()
                    .gap_1p5()
                    .items_start()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(muted(intro, cx).text_xs().flex_1().min_w_0())
                            .child(copy_btn),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .p_2()
                            .rounded(cx.theme().radius)
                            .bg(inset_bg(cx))
                            .border_1()
                            .border_color(c.hairline)
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .children(
                                binding
                                    .lines
                                    .lines()
                                    .map(|line| div().min_w_0().child(line.to_string())),
                            ),
                    )
                    .into_any_element()
            }
            ShortcutState::Unavailable => muted(t("settings.replay.shortcut_unavailable"), cx)
                .text_xs()
                .into_any_element(),
            ShortcutState::Off => {
                let mut btn =
                    CapsuleBtn::outline("replay-shortcut", t("settings.replay.set_up_shortcuts"));
                btn.size = Size::XSmall;
                btn.icon = Some(IconName::Keyboard);
                btn.loading = self.asking;
                btn.disabled = self.asking;
                btn.on_click = Some(Box::new(
                    cx.listener(|this, _, _, cx| this.ask_for_shortcut(cx)),
                ));
                btn.into_any_element()
            }
        }
    }

    fn render_shortcuts_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let chord_el: AnyElement = match self.active_clip_chord(cx) {
            Some((guide, btn)) => h_flex()
                .items_center()
                .gap_1()
                .child(Self::keycap(guide, cx))
                .child(muted("+", cx).text_xs())
                .child(Self::keycap(btn, cx))
                .into_any_element(),
            None => muted(t("settings.github.not_set"), cx)
                .text_xs()
                .into_any_element(),
        };

        let is_commands = matches!(self.shortcut, ShortcutState::Commands(_));
        let kb_label = t("settings.controller_map.overview.col_keyboard");
        let keyboard_row: AnyElement = if is_commands {
            v_flex()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(c.hairline)
                .gap_1p5()
                .child(muted(kb_label, cx).text_xs())
                .child(self.render_keyboard_slot(cx))
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(c.hairline)
                .items_center()
                .justify_between()
                .gap_3()
                .child(muted(kb_label, cx).text_xs().flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .child(self.render_keyboard_slot(cx)),
                )
                .into_any_element()
        };

        v_flex()
            .debug_selector(|| "replay-shortcut-setup".into())
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        muted(t("settings.controller_map.overview.col_controller"), cx).text_xs(),
                    )
                    .flex_wrap()
                    .child(h_flex().gap_2().items_center().child(chord_el).child({
                        let mut btn = CapsuleBtn::ghost(
                            "clip-overlay-shortcuts",
                            t("settings.subtab.controller.overlay"),
                        );
                        btn.size = Size::XSmall;
                        btn.on_click = Some(Box::new(|_, _, cx| {
                            irori_ui::navigate(
                                irori_ui::Route::Settings("field:panel.overlay".into()),
                                cx,
                            )
                        }));
                        btn
                    })),
            )
            .child(keyboard_row)
            .child(
                h_flex()
                    .w_full()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(muted(t("settings.replay.quick_save_label"), cx).text_xs())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(muted(t("settings.replay.quick_save_tray"), cx).text_xs())
                            .child(Self::keycap("Ctrl+K", cx)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_shortcuts_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let title_row = h_flex()
            .items_center()
            .gap_1()
            .child(Self::card_title(
                IconName::Keyboard,
                t("settings.replay.ways"),
                cx,
            ))
            .child(irori_ui::tooltip::info_tip(
                "replay-shortcut-note",
                t("settings.replay.shortcut_screenshot_note"),
                cx,
            ));

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3()
                    .child(title_row)
                    .child(self.render_shortcuts_rows(cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_shortcuts_disclosure(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.ways_open;
        let summary_badge: Option<SharedString> = self
            .active_clip_chord(cx)
            .map(|(guide, btn)| format!("{guide}+{btn} · Ctrl+K").into());

        group_panel(cx)
            .child(disclosure_row(
                "replay-ways-disclosure",
                Some(IconName::Keyboard),
                t("settings.replay.ways"),
                summary_badge,
                open,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.ways_open = !this.ways_open;
                    cx.notify();
                }),
            ))
            .when(open, |card| {
                card.child(
                    div()
                        .px_4()
                        .pb_4()
                        .pt_3()
                        .border_t_1()
                        .border_color(UiColors::of(cx).hairline)
                        .child(self.render_shortcuts_rows(cx)),
                )
            })
            .into_any_element()
    }
}

/// Resolve the localized Guide + action button labels for the active clip chord
/// using the connected controller's glyph family (honoring user glyph overrides).
pub(super) fn clip_chord_labels(
    app: &irori_settings_schema::settings::AppSettings,
    kind: irori_ui::gamepad::ControllerKind,
) -> Option<(SharedString, SharedString)> {
    app.overlay
        .chord_button(OverlayChordAction::Clip)
        .and_then(irori_ui::gamepad::PadButton::from_any_id)
        .map(|btn| {
            let shown = irori_ui::gamepad::bindings::ButtonMap::from_prefs(&app.controller)
                .display_kind(kind);
            (
                SharedString::from(shown.button_label(irori_ui::gamepad::PadButton::Guide)),
                SharedString::from(shown.button_label(btn)),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::settings::AppSettings;
    use irori_ui::gamepad::ControllerKind;

    #[test]
    fn clip_chord_labels_follow_connected_controller_kind() {
        let app = AppSettings::default();
        let (xbox_guide, xbox_btn) =
            clip_chord_labels(&app, ControllerKind::Xbox).expect("default clip chord");
        let (ps_guide, ps_btn) =
            clip_chord_labels(&app, ControllerKind::PlayStation5).expect("default clip chord");
        let (nintendo_guide, nintendo_btn) =
            clip_chord_labels(&app, ControllerKind::Nintendo).expect("default clip chord");

        assert!(!xbox_guide.is_empty());
        assert!(!ps_guide.is_empty());
        assert!(!nintendo_guide.is_empty());
        assert_eq!(xbox_btn, "X");
        assert_eq!(ps_btn, "□");
        assert_eq!(nintendo_btn, "Y");
    }
}
