//! `Capture & Audio` and `Storage & Behavior` cards for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_core::settings::ReplaySettings;
use irori_services::Recorder;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell, group_panel, muted};

use super::ReplayPanel;

impl ReplayPanel {
    pub(super) fn render_capture_audio_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let def_capture = defaults.capture.clone();
        let def_monitor = defaults.monitor.clone();
        let def_audio = defaults.audio.clone();

        let is_flatpak = matches!(self.recorder, Some(Some((Recorder::Flatpak, _))));
        let detected_monitors: Vec<(String, String)> = match &self.recorder {
            Some(Some((_, info))) => info.monitors.clone(),
            _ => Vec::new(),
        };
        let no_app_audio = matches!(
            &self.recorder,
            Some(Some((_, info))) if info.app_audio == Some(false)
        );

        let show_monitor_picker = settings.capture == "screen"
            && (detected_monitors.len() > 1
                || !settings.monitor.trim().is_empty()
                || self.custom_monitor_open);
        let monitor_section: Option<AnyElement> = if show_monitor_picker {
            let selected = settings.monitor.trim().to_string();
            let custom_selected = !selected.is_empty()
                && !detected_monitors.iter().any(|(name, _)| name == &selected);
            let show_custom_input = self.custom_monitor_open || custom_selected;

            let mut chips = h_flex().flex_wrap().gap_1p5().child(
                Button::new("replay-mon-auto")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .selected(selected.is_empty() && !self.custom_monitor_open)
                    .label(t("settings.field.replay_monitor.placeholder"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.custom_monitor_open = false;
                        this.monitor_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        this.update_replay(|r| r.monitor.clear(), cx);
                    })),
            );
            for (ix, (name, size)) in detected_monitors.into_iter().enumerate() {
                let active = selected == name && !self.custom_monitor_open;
                let mon_name = name.clone();
                chips = chips.child(
                    Button::new(ElementId::Name(format!("replay-mon-{ix}").into()))
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .selected(active)
                        .label(format!("{name} · {size}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.custom_monitor_open = false;
                            this.monitor_input.update(cx, |s, cx| {
                                s.set_value(mon_name.clone(), window, cx);
                            });
                            let chosen = mon_name.clone();
                            this.update_replay(|r| r.monitor = chosen, cx);
                        })),
                );
            }
            chips = chips.child(
                Button::new("replay-mon-custom")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .selected(show_custom_input)
                    .label(t("settings.prefix_profile.custom"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.custom_monitor_open = !this.custom_monitor_open;
                        cx.notify();
                    })),
            );

            Some(
                v_flex()
                    .w_full()
                    .pt_3()
                    .border_t_1()
                    .border_color(hairline_color(cx))
                    .gap_2()
                    .child(self.field_header_in(
                        "monitor",
                        t("settings.field.replay_monitor.label"),
                        Some(t("settings.field.replay_monitor.help")),
                        settings.monitor != defaults.monitor,
                        None,
                        move |this, window, cx| {
                            let m = def_monitor.clone();
                            this.custom_monitor_open = false;
                            this.monitor_input
                                .update(cx, |s, cx| s.set_value(m.clone(), window, cx));
                            this.update_replay(|r| r.monitor = m, cx);
                        },
                        cx,
                    ))
                    .child(chips)
                    .when(show_custom_input, |col| {
                        col.child(
                            capsule_input_shell(cx)
                                .w_full()
                                .child(Input::new(&self.monitor_input).small().appearance(false)),
                        )
                    })
                    .into_any_element(),
            )
        } else if settings.capture == "portal" {
            Some(
                muted(t("settings.replay.portal_note"), cx)
                    .text_xs()
                    .into_any_element(),
            )
        } else {
            None
        };

        let audio_opts = [
            ("desktop", t("settings.replay.audio_short.desktop")),
            (
                "desktop_and_mic",
                t("settings.replay.audio_short.desktop_and_mic"),
            ),
            ("game", t("settings.replay.audio_short.game")),
            ("none", t("settings.preview.off")),
        ];
        let audio_grid = v_flex()
            .w_full()
            .gap_1p5()
            .child(self.audio_row(&audio_opts[0..2], &settings.audio, 0, cx))
            .child(self.audio_row(&audio_opts[2..4], &settings.audio, 2, cx));

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3p5()
                    .child(Self::card_title(t("settings.replay.card.capture"), cx))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "capture",
                                t("settings.field.replay_capture.label"),
                                Some(t("settings.field.replay_capture.tip")),
                                settings.capture != defaults.capture,
                                None,
                                move |this, cx| {
                                    let c = def_capture.clone();
                                    this.update_replay(|r| r.capture = c, cx);
                                },
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-cap",
                                vec![
                                    (
                                        "screen".to_string(),
                                        t("settings.option.replay_capture.screen"),
                                    ),
                                    (
                                        "portal".to_string(),
                                        t("settings.option.replay_capture.portal"),
                                    ),
                                ],
                                &settings.capture,
                                |this, v, cx| this.update_replay(|r| r.capture = v, cx),
                                cx,
                            ))
                            .when(is_flatpak && settings.capture == "screen", |col| {
                                col.child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .pt_0p5()
                                        .child(
                                            muted(t("settings.replay.flatpak_kms_hint"), cx)
                                                .text_xs()
                                                .flex_1()
                                                .min_w_0(),
                                        )
                                        .child(
                                            Button::new("replay-switch-portal")
                                                .ghost()
                                                .xsmall()
                                                .rounded(CAPSULE_RADIUS)
                                                .label(t("settings.replay.use_ask_desktop"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.update_replay(
                                                        |r| r.capture = "portal".into(),
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                            }),
                    )
                    .children(monitor_section)
                    .child(
                        v_flex()
                            .w_full()
                            .pt_3()
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .gap_1p5()
                            .child(self.field_header(
                                "audio",
                                t("settings.field.replay_audio.label"),
                                Some(t("settings.field.replay_audio.tip")),
                                settings.audio != defaults.audio,
                                None,
                                move |this, cx| {
                                    let a = def_audio.clone();
                                    this.update_replay(|r| r.audio = a, cx);
                                },
                                cx,
                            ))
                            .child(audio_grid)
                            .when(no_app_audio && settings.audio == "game", |col| {
                                col.child(muted(t("settings.replay.no_app_audio"), cx).text_xs())
                            }),
                    ),
            )
            .into_any_element()
    }

    fn audio_row(
        &self,
        items: &[(&'static str, SharedString)],
        current: &str,
        base_ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex().w_full().gap_1p5();
        for (offset, (val, label)) in items.iter().enumerate() {
            let active = current == *val;
            let chosen = (*val).to_string();
            row = row.child(
                div().flex_1().min_w_0().child(
                    Button::new(ElementId::Name(
                        format!("replay-audio-{}", base_ix + offset).into(),
                    ))
                    .w_full()
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .selected(active)
                    .label(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let a = chosen.clone();
                        this.update_replay(|r| r.audio = a, cx);
                    })),
                ),
            );
        }
        row.into_any_element()
    }

    pub(super) fn render_storage_behavior_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mib = irori_services::replay::buffer_mib(settings);
        let high_ram = settings.storage != "disk" && mib >= 1024;
        let warning_fg = legible(theme.warning, &[theme.secondary], TEXT_CONTRAST, cx);

        let def_storage = defaults.storage.clone();
        let def_folder = defaults.folder.clone();
        let def_cursor = defaults.cursor;
        let def_restart = defaults.restart;
        let def_journal = defaults.journal;

        let tradeoff = if settings.storage == "disk" {
            t("settings.replay.storage_saves_ram")
        } else {
            t("settings.replay.storage_no_wear")
        };

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3()
                    .child(Self::card_title(t("settings.replay.card.storage"), cx))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "storage",
                                t("settings.field.replay_storage.label"),
                                Some(t("settings.field.replay_storage.tip")),
                                settings.storage != defaults.storage,
                                Some(tradeoff),
                                move |this, cx| {
                                    let s = def_storage.clone();
                                    this.update_replay(|r| r.storage = s, cx);
                                },
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-storage",
                                vec![
                                    ("ram".to_string(), t("settings.option.replay_storage.ram")),
                                    ("disk".to_string(), t("settings.option.replay_storage.disk")),
                                ],
                                &settings.storage,
                                |this, v, cx| this.update_replay(|r| r.storage = v, cx),
                                cx,
                            ))
                            .when(high_ram, |col| {
                                col.child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .pt_0p5()
                                        .child(div().text_xs().text_color(warning_fg).child(
                                            t_args(
                                                "settings.replay.high_ram_warning",
                                                &[("size", &Self::format_size(mib))],
                                            ),
                                        ))
                                        .child(
                                            Button::new("replay-switch-disk")
                                                .ghost()
                                                .xsmall()
                                                .rounded(CAPSULE_RADIUS)
                                                .label(t("settings.replay.switch_to_disk"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.update_replay(
                                                        |r| r.storage = "disk".into(),
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header_in(
                                "folder",
                                t("settings.field.replay_folder.label"),
                                Some(t("settings.field.replay_folder.tip")),
                                settings.folder != defaults.folder,
                                None,
                                move |this, window, cx| {
                                    let f = def_folder.clone();
                                    this.folder_input
                                        .update(cx, |s, cx| s.set_value(f.clone(), window, cx));
                                    this.update_replay(|r| r.folder = f, cx);
                                },
                                cx,
                            ))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_1p5()
                                    .items_center()
                                    .child(capsule_input_shell(cx).flex_1().min_w_0().child(
                                        Input::new(&self.folder_input).small().appearance(false),
                                    ))
                                    .child(
                                        Button::new("replay-browse-folder")
                                            .outline()
                                            .small()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::FolderOpen)
                                            .label(t("settings.backup.choose_folder"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.browse_folder(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .child(self.toggle_row(
                                "cursor",
                                t("settings.field.replay_cursor.label"),
                                Some(t("settings.field.replay_cursor.tip")),
                                settings.cursor,
                                false,
                                None,
                                settings.cursor != defaults.cursor,
                                |this, v, cx| this.update_replay(|r| r.cursor = v, cx),
                                move |this, cx| this.update_replay(|r| r.cursor = def_cursor, cx),
                                cx,
                            ))
                            .child(self.toggle_row(
                                "restart",
                                t("settings.field.replay_restart.label"),
                                Some(t("settings.field.replay_restart.help")),
                                settings.restart,
                                false,
                                None,
                                settings.restart != defaults.restart,
                                |this, v, cx| this.update_replay(|r| r.restart = v, cx),
                                move |this, cx| this.update_replay(|r| r.restart = def_restart, cx),
                                cx,
                            ))
                            .child(self.toggle_row(
                                "journal",
                                t("settings.field.replay_journal.label"),
                                Some(t("settings.field.replay_journal.help")),
                                settings.journal,
                                false,
                                None,
                                settings.journal != defaults.journal,
                                |this, v, cx| this.update_replay(|r| r.journal = v, cx),
                                move |this, cx| this.update_replay(|r| r.journal = def_journal, cx),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
}
