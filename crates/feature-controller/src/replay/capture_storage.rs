//! `Capture & Audio` and `Storage & Behavior` cards for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Selectable as _, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, div,
};
use irori_core::settings::ReplaySettings;
use irori_services_media_tuning::Recorder;
use irori_ui::UiColors;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::{t, t_args};

use irori_ui::settings_widgets::{CAPSULE_RADIUS, capsule_input_shell, group_panel, muted};

use super::ReplayPanel;
use super::cards::{ReplayFieldMeta, ReplayToggleOpts};

impl ReplayPanel {
    pub(super) fn render_capture_audio_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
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

            let mut auto_btn = CapsuleBtn::outline(
                "replay-mon-auto",
                t("settings.field.replay_monitor.placeholder"),
            );
            auto_btn.size = Size::XSmall;
            auto_btn.toggled = Some(selected.is_empty() && !self.custom_monitor_open);
            auto_btn.on_click = Some(Box::new(cx.listener(|this, _, w, cx| {
                this.custom_monitor_open = false;
                this.monitor_input
                    .update(cx, |s, cx| s.set_value(String::new(), w, cx));
                this.update_replay(|r| r.monitor.clear(), cx);
            })));

            let mut custom_btn =
                CapsuleBtn::outline("replay-mon-custom", t("settings.prefix_profile.custom"));
            custom_btn.size = Size::XSmall;
            custom_btn.toggled = Some(show_custom_input);
            custom_btn.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                this.custom_monitor_open = !this.custom_monitor_open;
                cx.notify();
            })));

            let chips =
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .child(auto_btn)
                    .children(detected_monitors.into_iter().enumerate().map(
                        |(ix, (name, size))| {
                            let active = selected == name && !self.custom_monitor_open;
                            let mon_name = name.clone();
                            let mut btn = CapsuleBtn::new(
                                ElementId::Name(format!("replay-mon-{ix}").into()),
                                irori_ui::components::CapsuleBtnVariant::Outline,
                            );
                            btn.size = Size::XSmall;
                            btn.label = Some(format!("{name} · {size}").into());
                            btn.toggled = Some(active);
                            btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                                this.custom_monitor_open = false;
                                this.monitor_input
                                    .update(cx, |s, cx| s.set_value(mon_name.clone(), w, cx));
                                let chosen = mon_name.clone();
                                this.update_replay(|r| r.monitor = chosen, cx);
                            })));
                            btn
                        },
                    ))
                    .child(custom_btn);

            Some(
                v_flex()
                    .w_full()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .gap_2()
                    .child(self.field_header_in(
                        ReplayFieldMeta {
                            id: "monitor",
                            label: t("settings.field.replay_monitor.label"),
                            tip: Some(t("settings.field.replay_monitor.help")),
                            overridden: settings.monitor != defaults.monitor,
                            right_note: None,
                        },
                        move |this, w, cx| {
                            let m = def_monitor.clone();
                            this.custom_monitor_open = false;
                            this.monitor_input
                                .update(cx, |s, cx| s.set_value(m.clone(), w, cx));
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
                            .child(self.rail_field(
                                ReplayFieldMeta {
                                    id: "capture",
                                    label: t("settings.field.replay_capture.label"),
                                    tip: Some(t("settings.field.replay_capture.tip")),
                                    overridden: settings.capture != defaults.capture,
                                    right_note: None,
                                },
                                "replay-cap",
                                vec![
                                    ("screen".into(), t("settings.option.replay_capture.screen")),
                                    ("portal".into(), t("settings.option.replay_capture.portal")),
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
                                        this.update_replay(|r| r.capture = "portal".into(), cx);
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
                                            muted(t("settings.replay.flatpak_kms_hint"), cx)
                                                .text_xs()
                                                .flex_1()
                                                .min_w_0(),
                                        )
                                        .child(switch_btn),
                                )
                            }),
                    )
                    .children(monitor_section)
                    .child(
                        v_flex()
                            .w_full()
                            .pt_3()
                            .border_t_1()
                            .border_color(c.hairline)
                            .gap_1p5()
                            .child(self.field_header(
                                ReplayFieldMeta {
                                    id: "audio",
                                    label: t("settings.field.replay_audio.label"),
                                    tip: Some(t("settings.field.replay_audio.tip")),
                                    overridden: settings.audio != defaults.audio,
                                    right_note: None,
                                },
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
        h_flex()
            .w_full()
            .gap_1p5()
            .children(items.iter().enumerate().map(|(offset, (val, label))| {
                let chosen = (*val).to_string();
                div().flex_1().min_w_0().child(
                    Button::new(ElementId::Name(
                        format!("replay-audio-{}", base_ix + offset).into(),
                    ))
                    .w_full()
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .selected(current == *val)
                    .label(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let a = chosen.clone();
                        this.update_replay(|r| r.audio = a, cx);
                    })),
                )
            }))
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
                    .child(Self::card_title(t("settings.replay.card.storage"), cx))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.rail_field(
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
