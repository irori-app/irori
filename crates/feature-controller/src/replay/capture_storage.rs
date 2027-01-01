//! `Capture & Audio` and `Storage & Behavior` cards for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_services_media_tuning::Recorder;
use irori_services_media_tuning::replay::is_connector;
use irori_settings_schema::settings::ReplaySettings;
use irori_ui::UiColors;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{capsule_input_shell, group_panel, muted};

use super::ReplayPanel;
use super::cards::{ReplayFieldMeta, ReplayToggleOpts};

impl ReplayPanel {
    pub(crate) fn edit_monitor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (settings, _) = self.current_and_defaults(cx);
        self.monitor_input.update(cx, |s, cx| {
            s.set_value(settings.monitor, window, cx);
            s.focus(window, cx);
        });
        self.custom_monitor_open = true;
        cx.notify();
    }

    pub(crate) fn save_monitor(&mut self, cx: &mut Context<Self>) {
        let value = self.monitor_input.read(cx).value().trim().to_owned();
        if self.custom_monitor_open && is_connector(&value) {
            self.custom_monitor_open = false;
            self.update_replay(|r| r.monitor = value, cx);
            cx.notify();
        }
    }

    pub(crate) fn cancel_monitor(&mut self, cx: &mut Context<Self>) {
        self.custom_monitor_open = false;
        cx.notify();
    }

    fn monitor_picker(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut monitors: Vec<(String, SharedString)> = vec![(
            String::new(),
            t("settings.field.replay_monitor.placeholder"),
        )];
        if let Some(Some((_, info))) = &self.recorder {
            monitors.extend(
                info.monitors
                    .iter()
                    .map(|(name, size)| (name.clone(), format!("{name} · {size}").into())),
            );
        }
        let mut custom =
            CapsuleBtn::outline("replay-mon-custom", t("settings.prefix_profile.custom"));
        custom.size = Size::XSmall;
        custom.debug_id = Some("replay-mon-custom".into());
        custom.icon = Some(IconName::Pencil);
        custom.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.edit_monitor(w, cx)),
        ));
        let settings_row = self.choice_field(
            ReplayFieldMeta {
                id: "monitor",
                label: t("settings.field.replay_monitor.label"),
                tip: Some(t("settings.field.replay_monitor.help")),
                overridden: settings.monitor != defaults.monitor,
                right_note: None,
            },
            "replay-monitor",
            monitors,
            (&settings.monitor, defaults.monitor.clone()),
            |r, value| r.monitor = value,
            cx,
        );
        if !self.custom_monitor_open {
            return v_flex()
                .gap_2()
                .child(settings_row)
                .child(h_flex().justify_end().child(custom))
                .into_any_element();
        }
        let draft = self.monitor_input.read(cx).value();
        let valid = is_connector(draft.trim());
        let mut save = CapsuleBtn::primary("replay-mon-save", t("settings.common.save"));
        save.size = Size::XSmall;
        save.debug_id = Some("replay-mon-save".into());
        save.disabled = !valid;
        save.on_click = Some(Box::new(
            cx.listener(|this, _, _, cx| this.save_monitor(cx)),
        ));
        let mut cancel = CapsuleBtn::ghost("replay-mon-cancel", t("settings.common.cancel"));
        cancel.size = Size::XSmall;
        cancel.debug_id = Some("replay-mon-cancel".into());
        cancel.on_click = Some(Box::new(
            cx.listener(|this, _, _, cx| this.cancel_monitor(cx)),
        ));
        v_flex()
            .w_full()
            .pt_3()
            .gap_2()
            .border_t_1()
            .border_color(UiColors::of(cx).hairline)
            .child(
                div()
                    .text_sm()
                    .child(t("settings.field.replay_monitor.label")),
            )
            .child(
                capsule_input_shell(cx)
                    .child(Input::new(&self.monitor_input).small().appearance(false)),
            )
            .when(!valid && !draft.trim().is_empty(), |col| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(UiColors::of(cx).danger_fg)
                        .child(t("settings.replay.custom_monitor_placeholder")),
                )
            })
            .child(h_flex().justify_end().gap_2().child(cancel).child(save))
            .into_any_element()
    }

    pub(super) fn render_capture_audio_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_flatpak = matches!(self.recorder, Some(Some((Recorder::Flatpak, _))));
        let no_app_audio = matches!(
            &self.recorder,
            Some(Some((_, info))) if info.app_audio == Some(false)
        );

        let monitor_section = match settings.capture.as_str() {
            "screen" => Some(self.monitor_picker(settings, defaults, cx)),
            "portal" => Some(
                muted(t("settings.replay.portal_note"), cx)
                    .text_xs()
                    .into_any_element(),
            ),
            _ => None,
        };

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3p5()
                    .child(Self::card_title(
                        IconName::Volume2,
                        t("settings.replay.card.capture"),
                        cx,
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_start()
                            .gap_3()
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_grow(1.)
                                    .flex_basis(gpui_kit::rems(14.))
                                    .gap_1p5()
                                    .child(self.choice_field(
                                        ReplayFieldMeta {
                                            id: "capture",
                                            label: t("settings.field.replay_capture.label"),
                                            tip: Some(t("settings.field.replay_capture.tip")),
                                            overridden: settings.capture != defaults.capture,
                                            right_note: None,
                                        },
                                        "replay-cap",
                                        vec![
                                            (
                                                "screen".into(),
                                                t("settings.option.replay_capture.screen"),
                                            ),
                                            (
                                                "portal".into(),
                                                t("settings.option.replay_capture.portal"),
                                            ),
                                        ],
                                        (&settings.capture, defaults.capture.clone()),
                                        |r, v| r.capture = v,
                                        cx,
                                    ))
                                    .when(is_flatpak && settings.capture == "screen", |col| {
                                        let mut switch_btn = CapsuleBtn::ghost(
                                            "replay-switch-portal",
                                            t("settings.replay.use_ask_desktop"),
                                        );
                                        switch_btn.size = Size::XSmall;
                                        switch_btn.on_click =
                                            Some(Box::new(cx.listener(|this, _, _, cx| {
                                                this.update_replay(
                                                    |r| r.capture = "portal".into(),
                                                    cx,
                                                );
                                            })));
                                        col.child(
                                            h_flex()
                                                .w_full()
                                                .flex_wrap()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .pt_0p5()
                                                .child(
                                                    muted(
                                                        t("settings.replay.flatpak_kms_hint"),
                                                        cx,
                                                    )
                                                    .text_xs()
                                                    .flex_1()
                                                    .min_w_0(),
                                                )
                                                .child(switch_btn),
                                        )
                                    }),
                            )
                            .children(monitor_section.map(|m| {
                                div()
                                    .min_w_0()
                                    .flex_grow(1.)
                                    .flex_basis(gpui_kit::rems(14.))
                                    .child(m)
                            })),
                    )
                    .child(self.choice_field(
                        ReplayFieldMeta {
                            id: "audio",
                            label: t("settings.field.replay_audio.label"),
                            tip: Some(t("settings.field.replay_audio.tip")),
                            overridden: settings.audio != defaults.audio,
                            right_note: None,
                        },
                        "replay-audio",
                        vec![
                            ("desktop".into(), t("settings.replay.audio_short.desktop")),
                            (
                                "desktop_and_mic".into(),
                                t("settings.replay.audio_short.desktop_and_mic"),
                            ),
                            ("game".into(), t("settings.replay.audio_short.game")),
                            ("none".into(), t("settings.option.replay_audio.none")),
                        ],
                        (&settings.audio, defaults.audio.clone()),
                        |r, v| r.audio = v,
                        cx,
                    ))
                    .when(no_app_audio && settings.audio == "game", |col| {
                        col.child(muted(t("settings.replay.no_app_audio"), cx).text_xs())
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_storage_behavior_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mib = irori_services_media_tuning::replay::buffer_mib(settings);
        let high_ram = settings.storage != "disk" && mib >= 1024;
        let def_folder = defaults.folder.clone();
        let (def_cursor, def_restart, def_journal) =
            (defaults.cursor, defaults.restart, defaults.journal);

        let tradeoff = if settings.storage == "disk" {
            t("settings.replay.storage_saves_ram")
        } else {
            t("settings.replay.storage_no_wear")
        };

        let mut browse_btn =
            CapsuleBtn::outline("replay-browse-folder", t("settings.backup.choose_folder"));
        browse_btn.icon = Some(IconName::FolderOpen);
        browse_btn.on_click = Some(Box::new(cx.listener(|this, _, w, cx| {
            this.browse_folder(w, cx);
        })));

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3()
                    .child(Self::card_title(
                        IconName::HardDrive,
                        t("settings.replay.card.storage"),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.choice_field(
                                ReplayFieldMeta {
                                    id: "storage",
                                    label: t("settings.field.replay_storage.label"),
                                    tip: Some(t("settings.field.replay_storage.tip")),
                                    overridden: settings.storage != defaults.storage,
                                    right_note: Some(tradeoff),
                                },
                                "replay-storage",
                                vec![
                                    ("ram".into(), t("settings.option.replay_storage.ram")),
                                    ("disk".into(), t("settings.option.replay_storage.disk")),
                                ],
                                (&settings.storage, defaults.storage.clone()),
                                |r, v| r.storage = v,
                                cx,
                            ))
                            .when(high_ram, |col| {
                                let mut switch_disk = CapsuleBtn::ghost(
                                    "replay-switch-disk",
                                    t("settings.replay.switch_to_disk"),
                                );
                                switch_disk.debug_id = Some("replay-switch-disk".into());
                                switch_disk.size = Size::XSmall;
                                switch_disk.on_click =
                                    Some(Box::new(cx.listener(|this, _, _, cx| {
                                        this.update_replay(|r| r.storage = "disk".into(), cx);
                                    })));
                                col.child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .pt_0p5()
                                        .child(div().text_xs().text_color(c.warn_fg).child(t_args(
                                            "settings.replay.high_ram_warning",
                                            &[("size", &Self::format_size(mib))],
                                        )))
                                        .child(switch_disk),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header_in(
                                ReplayFieldMeta {
                                    id: "folder",
                                    label: t("settings.field.replay_folder.label"),
                                    tip: Some(t("settings.field.replay_folder.tip")),
                                    overridden: settings.folder != defaults.folder,
                                    right_note: None,
                                },
                                move |this, w, cx| {
                                    let f = def_folder.clone();
                                    this.folder_input
                                        .update(cx, |s, cx| s.set_value(f.clone(), w, cx));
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
                                    .child(browse_btn),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_0p5()
                            .child(self.toggle_row(
                                ReplayToggleOpts {
                                    id: "cursor",
                                    label: t("settings.field.replay_cursor.label"),
                                    tip: Some(t("settings.field.replay_cursor.tip")),
                                    checked: settings.cursor,
                                    disabled: false,
                                    note: None,
                                    overridden: settings.cursor != defaults.cursor,
                                },
                                |this, v, cx| this.update_replay(|r| r.cursor = v, cx),
                                move |this, cx| this.update_replay(|r| r.cursor = def_cursor, cx),
                                cx,
                            ))
                            .child(self.toggle_row(
                                ReplayToggleOpts {
                                    id: "restart",
                                    label: t("settings.field.replay_restart.label"),
                                    tip: Some(t("settings.field.replay_restart.help")),
                                    checked: settings.restart,
                                    disabled: false,
                                    note: None,
                                    overridden: settings.restart != defaults.restart,
                                },
                                |this, v, cx| this.update_replay(|r| r.restart = v, cx),
                                move |this, cx| this.update_replay(|r| r.restart = def_restart, cx),
                                cx,
                            ))
                            .child(self.toggle_row(
                                ReplayToggleOpts {
                                    id: "journal",
                                    label: t("settings.field.replay_journal.label"),
                                    tip: Some(t("settings.field.replay_journal.help")),
                                    checked: settings.journal,
                                    disabled: false,
                                    note: None,
                                    overridden: settings.journal != defaults.journal,
                                },
                                |this, v, cx| this.update_replay(|r| r.journal = v, cx),
                                move |this, cx| this.update_replay(|r| r.journal = def_journal, cx),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
}
