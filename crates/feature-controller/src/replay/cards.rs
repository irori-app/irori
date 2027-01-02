//! Shared card primitives and `Video & Buffer` card for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use irori_services_media_tuning::replay::{bitrate_kbps, buffer_mib};
use irori_settings_schema::settings::ReplaySettings;
use irori_ui::UiColors;
use irori_ui::components::CapsuleBtn;
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;

use irori_ui::settings_widgets::{
    ClickHandler, ToggleHandler, group_panel, label_with_tooltip, muted,
};

use super::{ReplayPanel, inset_bg};

pub(super) struct ReplayFieldMeta {
    pub id: &'static str,
    pub label: SharedString,
    pub tip: Option<SharedString>,
    pub overridden: bool,
    pub right_note: Option<SharedString>,
}

pub(super) struct ReplayToggleOpts {
    pub id: &'static str,
    pub label: SharedString,
    pub tip: Option<SharedString>,
    pub checked: bool,
    pub disabled: bool,
    pub note: Option<SharedString>,
    pub overridden: bool,
}

fn override_reset_cluster(
    id: &'static str,
    show: bool,
    on_reset: ClickHandler,
    cx: &App,
) -> Option<AnyElement> {
    show.then(|| {
        let mut reset_btn = CapsuleBtn::new(
            ElementId::Name(format!("replay-reset-{id}").into()),
            irori_ui::components::CapsuleBtnVariant::Ghost,
        );
        reset_btn.size = Size::XSmall;
        reset_btn.icon = Some(IconName::RotateCcw);
        reset_btn.tooltip = Some(t("settings.field.use_default"));
        reset_btn.on_click = Some(on_reset);
        h_flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(cx.theme().warning),
            )
            .child(reset_btn)
            .into_any_element()
    })
}

fn render_field_header(
    meta: ReplayFieldMeta,
    show_override: bool,
    global_highlight: bool,
    on_reset: ClickHandler,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let theme = cx.theme();
    let tip_pair = meta.tip.map(|t| (SharedString::from(meta.id), t));

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .when(global_highlight, |d| {
            d.px_2()
                .py_1()
                .rounded(theme.radius)
                .bg(c.warning.opacity(0.08))
                .border_l_2()
                .border_color(c.warning)
        })
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(label_with_tooltip(meta.label, tip_pair, c.muted))
                .children(override_reset_cluster(meta.id, show_override, on_reset, cx)),
        )
        .when_some(meta.right_note, |row, note| {
            row.child(
                div()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(c.muted)
                    .flex_shrink_0()
                    .child(note),
            )
        })
        .into_any_element()
}

fn duration_scale(settings: &ReplaySettings, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let storage = match settings.storage.as_str() {
        "disk" => t("settings.option.replay_storage.disk"),
        _ => t("settings.option.replay_storage.ram"),
    };
    let estimate = ReplayPanel::format_size(buffer_mib(settings));
    // Graduations on the configured retention interval, independent of recorder state.
    let ticks = settings.seconds.clamp(10, 45);
    v_flex()
        .w_full()
        .gap_2()
        .p_3()
        .debug_selector(|| "replay-buffer-indicator".into())
        .rounded(cx.theme().radius_lg)
        .bg(inset_bg(cx))
        .border_1()
        .border_color(c.hairline)
        .child(
            h_flex()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(ReplayPanel::format_duration(settings.seconds)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.info)
                        .child(format!("~{estimate} · {storage}")),
                ),
        )
        .child(
            h_flex()
                .gap_0p5()
                .w_full()
                .items_center()
                .children((0..=ticks).map(|index| {
                    let major = index % 5 == 0 || index == ticks;
                    div()
                        .flex_1()
                        .rounded_full()
                        .h(px(if major { 22. } else { 10. }))
                        .bg(if major { c.info } else { c.info.opacity(0.55) })
                })),
        )
        .into_any_element()
}

fn render_toggle_row(
    opts: ReplayToggleOpts,
    show_override: bool,
    global_highlight: bool,
    on_toggle: ToggleHandler,
    on_reset: ClickHandler,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let tip_pair = opts.tip.map(|t| (SharedString::from(opts.id), t));

    h_flex()
        .w_full()
        .pt_2p5()
        .border_t_1()
        .border_color(c.hairline)
        .items_center()
        .justify_between()
        .gap_3()
        .when(global_highlight, |d| {
            d.px_2()
                .pb_1p5()
                .rounded(cx.theme().radius)
                .bg(c.warning.opacity(0.08))
                .border_l_2()
                .border_color(c.warning)
        })
        .when(opts.disabled, |d| d.opacity(0.55))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(label_with_tooltip(opts.label, tip_pair, c.muted))
                        .children(override_reset_cluster(opts.id, show_override, on_reset, cx)),
                )
                .when_some(opts.note, |col, text| col.child(muted(text, cx).text_xs())),
        )
        .child(
            Switch::new(ElementId::Name(format!("replay-sw-{}", opts.id).into()))
                .checked(opts.checked && !opts.disabled)
                .disabled(opts.disabled)
                .on_click(move |next, window, cx| on_toggle(next, window, cx)),
        )
        .into_any_element()
}

impl ReplayPanel {
    pub(super) fn card_title(
        icon: IconName,
        title: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let tone = match icon {
            IconName::Clapperboard => c.warning,
            IconName::HardDrive => c.success,
            _ => c.info,
        };
        h_flex()
            .gap_2()
            .items_center()
            .child(icon_halo(icon, tone, gpui_kit::rems(1.9), cx))
            .child(div().text_base().font_semibold().child(title))
            .into_any_element()
    }

    pub(super) fn field_header(
        &self,
        meta: ReplayFieldMeta,
        on_reset: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.field_header_in(meta, move |this, _, cx| on_reset(this, cx), cx)
    }

    pub(super) fn field_header_in(
        &self,
        meta: ReplayFieldMeta,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_override = meta.overridden;
        let highlight = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings
            && show_override;
        render_field_header(
            meta,
            show_override,
            highlight,
            Box::new(cx.listener(move |this, _, w, cx| on_reset(this, w, cx))),
            cx,
        )
    }

    pub(super) fn choice_field<T: Clone + PartialEq + ToString + 'static>(
        &self,
        mut meta: ReplayFieldMeta,
        id: &'static str,
        options: Vec<(T, SharedString)>,
        (current, default_val): (&T, T),
        apply: fn(&mut ReplaySettings, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = cx.weak_entity();
        let selected = options.iter().position(|(value, _)| value == current);
        let label = selected
            .map(|i| options[i].1.clone())
            .unwrap_or_else(|| current.to_string().into());
        let picker = Button::new(id)
            .small()
            .outline()
            .accessibility_label(meta.label.clone())
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (index, (value, title)) in options.iter().enumerate() {
                    let panel = panel.clone();
                    let value = value.clone();
                    let item = PopupMenuItem::new(title.clone()).checked(selected == Some(index));
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |this, cx| {
                                this.update_replay(|r| apply(r, value.clone()), cx)
                            });
                        }
                    }));
                }
                menu
            });
        let note = meta.right_note.take();
        h_flex()
            .w_full()
            .pt_3()
            .gap_2()
            .flex_wrap()
            .justify_between()
            .items_center()
            .border_t_1()
            .border_color(UiColors::of(cx).hairline)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(gpui_kit::rems(8.))
                    .gap_0p5()
                    .child(self.field_header(
                        meta,
                        move |this, cx| {
                            this.update_replay(|r| apply(r, default_val.clone()), cx);
                        },
                        cx,
                    ))
                    .when_some(note, |col, note| col.child(muted(note, cx).text_xs())),
            )
            .child(
                div()
                    .debug_selector(move || id.into())
                    .when(id == "replay-qual", |d| d.track_focus(&self.quality_anchor))
                    .child(picker),
            )
            .into_any_element()
    }

    pub(super) fn toggle_row(
        &self,
        opts: ReplayToggleOpts,
        on_toggle: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        on_reset: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_override = opts.overridden;
        let highlight = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings
            && show_override;
        render_toggle_row(
            opts,
            show_override,
            highlight,
            Box::new(cx.listener(move |this, next: &bool, _, cx| on_toggle(this, *next, cx))),
            Box::new(cx.listener(move |this, _, _, cx| on_reset(this, cx))),
            cx,
        )
    }

    pub(super) fn render_video_buffer_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bitrate_label = format!("{} Mbit/s", bitrate_kbps(&settings.quality) / 1000).into();
        let def_hdr = defaults.hdr;
        let hdr_h264_blocked = settings.codec == "h264";
        let hdr_gpu_unsupported = matches!(
            &self.recorder,
            Some(Some((_, info))) if !info.codecs.is_empty() && !info.supports_hdr_for(&settings.codec)
        );
        let hdr_note = if hdr_h264_blocked {
            Some(t("settings.replay.hdr_not_h264"))
        } else if hdr_gpu_unsupported {
            Some(t("settings.replay.hdr_no_encoder"))
        } else {
            None
        };

        group_panel(cx)
            .child(
                v_flex()
                    .w_full()
                    .p_4()
                    .gap_3p5()
                    .child(Self::card_title(
                        IconName::Clapperboard,
                        t("settings.replay.card.video"),
                        cx,
                    ))
                    .child(duration_scale(settings, cx))
                    .child(
                        self.choice_field(
                            ReplayFieldMeta {
                                id: "seconds",
                                label: t("settings.field.replay_seconds.label"),
                                tip: Some(t("settings.field.replay_seconds.tip")),
                                overridden: settings.seconds != defaults.seconds,
                                right_note: None,
                            },
                            "replay-len",
                            [15, 30, 60, 120, 300, 600]
                                .into_iter()
                                .map(|value| (value, Self::format_duration(value).into()))
                                .collect(),
                            (&settings.seconds, defaults.seconds),
                            |r, v| r.seconds = v,
                            cx,
                        ),
                    )
                    .child(self.choice_field(
                        ReplayFieldMeta {
                            id: "quality",
                            label: t("settings.field.replay_quality.label"),
                            tip: Some(t("settings.field.replay_quality.tip")),
                            overridden: settings.quality != defaults.quality,
                            right_note: Some(bitrate_label),
                        },
                        "replay-qual",
                        vec![
                            ("medium".into(), t("settings.replay.quality_short.medium")),
                            ("high".into(), t("settings.replay.quality_short.high")),
                            (
                                "very_high".into(),
                                t("settings.replay.quality_short.very_high"),
                            ),
                            ("ultra".into(), t("settings.replay.quality_short.ultra")),
                        ],
                        (&settings.quality, defaults.quality.clone()),
                        |r, v| r.quality = v,
                        cx,
                    ))
                    .child(
                        self.choice_field(
                            ReplayFieldMeta {
                                id: "fps",
                                label: t("settings.field.replay_fps.label"),
                                tip: None,
                                overridden: settings.fps != defaults.fps,
                                right_note: None,
                            },
                            "replay-fps",
                            [30, 60, 120, 144]
                                .into_iter()
                                .map(|value| (value, format!("{value} FPS").into()))
                                .collect(),
                            (&settings.fps, defaults.fps),
                            |r, v| r.fps = v,
                            cx,
                        ),
                    )
                    .child(self.choice_field(
                        ReplayFieldMeta {
                            id: "resolution",
                            label: t("settings.field.replay_resolution.label"),
                            tip: Some(t("settings.field.replay_resolution.help")),
                            overridden: settings.resolution != defaults.resolution,
                            right_note: None,
                        },
                        "replay-res",
                        vec![
                            ("native".into(), t("settings.replay.res_short.native")),
                            ("1280x720".into(), "720p".into()),
                            ("1920x1080".into(), "1080p".into()),
                            ("2560x1440".into(), "1440p".into()),
                            ("3840x2160".into(), "4K".into()),
                        ],
                        (&settings.resolution, defaults.resolution.clone()),
                        |r, v| r.resolution = v,
                        cx,
                    ))
                    .child(self.choice_field(
                        ReplayFieldMeta {
                            id: "codec",
                            label: t("settings.field.replay_codec.label"),
                            tip: Some(t("settings.field.replay_codec.help")),
                            overridden: settings.codec != defaults.codec,
                            right_note: None,
                        },
                        "replay-codec",
                        vec![
                            ("auto".into(), t("settings.replay.codec_short.auto")),
                            ("h264".into(), "H.264".into()),
                            ("hevc".into(), "HEVC".into()),
                            ("av1".into(), "AV1".into()),
                        ],
                        (&settings.codec, defaults.codec.clone()),
                        |r, v| r.codec = v,
                        cx,
                    ))
                    .child(self.toggle_row(
                        ReplayToggleOpts {
                            id: "hdr",
                            label: t("settings.field.replay_hdr.label"),
                            tip: Some(t("settings.field.replay_hdr.tip")),
                            checked: settings.hdr,
                            disabled: hdr_h264_blocked || hdr_gpu_unsupported,
                            note: hdr_note,
                            overridden: settings.hdr != defaults.hdr,
                        },
                        |this, v, cx| this.update_replay(|r| r.hdr = v, cx),
                        move |this, cx| this.update_replay(|r| r.hdr = def_hdr, cx),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
