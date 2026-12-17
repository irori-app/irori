//! Shared card primitives and `Video & Buffer` card for [`ReplayPanel`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};
use irori_core::settings::ReplaySettings;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, ClickHandler, ToggleHandler, group_panel, label_with_tooltip, muted,
};

use super::{ReplayPanel, inset_bg};

struct FieldHeaderSpec {
    id: &'static str,
    label: SharedString,
    tip: Option<SharedString>,
    show_override: bool,
    global_highlight: bool,
    right_note: Option<SharedString>,
    on_reset: ClickHandler,
}

struct ToggleRowSpec {
    id: &'static str,
    label: SharedString,
    tip: Option<SharedString>,
    checked: bool,
    disabled: bool,
    note: Option<SharedString>,
    show_override: bool,
    global_highlight: bool,
    on_toggle: ToggleHandler,
    on_reset: ClickHandler,
}

fn render_field_header(spec: FieldHeaderSpec, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tip_pair = spec.tip.map(|t| (SharedString::from(spec.id), t));
    let on_reset = spec.on_reset;

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .when(spec.global_highlight, |d| {
            d.px_2()
                .py_1()
                .rounded(theme.radius)
                .bg(theme.warning.opacity(0.08))
                .border_l_2()
                .border_color(theme.warning)
        })
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(label_with_tooltip(
                    spec.label,
                    tip_pair,
                    theme.muted_foreground,
                ))
                .when(spec.show_override, |r| {
                    r.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(theme.warning))
                        .child(
                            Button::new(ElementId::Name(
                                format!("replay-reset-{}", spec.id).into(),
                            ))
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::RotateCcw)
                            .tooltip(t("settings.field.use_default"))
                            .on_click(move |ev, window, cx| on_reset(ev, window, cx)),
                        )
                }),
        )
        .when_some(spec.right_note, |row, note| {
            row.child(
                div()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground)
                    .flex_shrink_0()
                    .child(note),
            )
        })
        .into_any_element()
}

fn render_pill_rail(
    id_prefix: &'static str,
    options: Vec<(SharedString, bool, ClickHandler)>,
    cx: &App,
) -> AnyElement {
    let mut rail = h_flex()
        .w_full()
        .flex_wrap()
        .gap_0p5()
        .p(px(2.0))
        .rounded(cx.theme().radius_lg)
        .bg(inset_bg(cx))
        .border_1()
        .border_color(hairline_color(cx));

    for (ix, (label, active, on_click)) in options.into_iter().enumerate() {
        rail = rail.child(
            div().flex_1().min_w(px(48.0)).child(
                Button::new(ElementId::Name(format!("{id_prefix}-{ix}").into()))
                    .w_full()
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .selected(active)
                    .label(label)
                    .on_click(move |ev, window, cx| on_click(ev, window, cx)),
            ),
        );
    }
    rail.into_any_element()
}

fn render_toggle_row(spec: ToggleRowSpec, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let tip_pair = spec.tip.map(|t| (SharedString::from(spec.id), t));
    let on_reset = spec.on_reset;
    let on_toggle = spec.on_toggle;

    h_flex()
        .w_full()
        .pt_2p5()
        .border_t_1()
        .border_color(hairline_color(cx))
        .items_center()
        .justify_between()
        .gap_3()
        .when(spec.global_highlight, |d| {
            d.px_2()
                .pb_1p5()
                .rounded(theme.radius)
                .bg(theme.warning.opacity(0.08))
                .border_l_2()
                .border_color(theme.warning)
        })
        .when(spec.disabled, |d| d.opacity(0.55))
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
                        .child(label_with_tooltip(
                            spec.label,
                            tip_pair,
                            theme.muted_foreground,
                        ))
                        .when(spec.show_override, |r| {
                            r.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(theme.warning))
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("replay-reset-{}", spec.id).into(),
                                    ))
                                    .ghost()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .tooltip(t("settings.field.use_default"))
                                    .on_click(move |ev, window, cx| on_reset(ev, window, cx)),
                                )
                        }),
                )
                .when_some(spec.note, |col, text| col.child(muted(text, cx).text_xs())),
        )
        .child(
            Switch::new(ElementId::Name(format!("replay-sw-{}", spec.id).into()))
                .checked(spec.checked && !spec.disabled)
                .disabled(spec.disabled)
                .on_click(move |next, window, cx| on_toggle(next, window, cx)),
        )
        .into_any_element()
}

impl ReplayPanel {
    pub(super) fn card_title(title: SharedString, cx: &Context<Self>) -> AnyElement {
        div()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(title)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn field_header(
        &self,
        id: &'static str,
        label: SharedString,
        tip: Option<SharedString>,
        overridden: bool,
        right_note: Option<SharedString>,
        on_reset: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.field_header_in(
            id,
            label,
            tip,
            overridden,
            right_note,
            move |this, _, cx| on_reset(this, cx),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn field_header_in(
        &self,
        id: &'static str,
        label: SharedString,
        tip: Option<SharedString>,
        overridden: bool,
        right_note: Option<SharedString>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_override = self.show_changed_markers(cx) && overridden;
        let global_highlight = self.game.is_none() && show_override;
        render_field_header(
            FieldHeaderSpec {
                id,
                label,
                tip,
                show_override,
                global_highlight,
                right_note,
                on_reset: Box::new(
                    cx.listener(move |this, _, window, cx| on_reset(this, window, cx)),
                ),
            },
            cx,
        )
    }

    pub(super) fn pill_rail<T: Clone + PartialEq + 'static>(
        &self,
        id_prefix: &'static str,
        options: Vec<(T, SharedString)>,
        current: &T,
        on_pick: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = options
            .into_iter()
            .map(|(val, label)| {
                let active = *current == val;
                let cb = on_pick.clone();
                let click: ClickHandler =
                    Box::new(cx.listener(move |this, _, _, cx| cb(this, val.clone(), cx)));
                (label, active, click)
            })
            .collect();
        render_pill_rail(id_prefix, items, cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn toggle_row(
        &self,
        id: &'static str,
        label: SharedString,
        tip: Option<SharedString>,
        checked: bool,
        disabled: bool,
        note: Option<SharedString>,
        overridden: bool,
        on_toggle: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        on_reset: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let show_override = self.show_changed_markers(cx) && overridden;
        let global_highlight = self.game.is_none() && show_override;
        render_toggle_row(
            ToggleRowSpec {
                id,
                label,
                tip,
                checked,
                disabled,
                note,
                show_override,
                global_highlight,
                on_toggle: Box::new(
                    cx.listener(move |this, next: &bool, _, cx| on_toggle(this, *next, cx)),
                ),
                on_reset: Box::new(cx.listener(move |this, _, _, cx| on_reset(this, cx))),
            },
            cx,
        )
    }

    pub(super) fn render_video_buffer_card(
        &self,
        settings: &ReplaySettings,
        defaults: &ReplaySettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bitrate_label: SharedString = match settings.quality.as_str() {
            "medium" => "10 Mbit/s".into(),
            "high" => "20 Mbit/s".into(),
            "ultra" => "60 Mbit/s".into(),
            _ => "35 Mbit/s".into(),
        };

        let def_seconds = defaults.seconds;
        let def_quality = defaults.quality.clone();
        let def_fps = defaults.fps;
        let def_res = defaults.resolution.clone();
        let def_codec = defaults.codec.clone();
        let def_hdr = defaults.hdr;

        let hdr_h264_blocked = settings.codec == "h264";
        let hdr_gpu_unsupported = matches!(
            &self.recorder,
            Some(Some((_, info))) if !info.codecs.is_empty() && !info.supports_hdr_for(&settings.codec)
        );
        let hdr_disabled = hdr_h264_blocked || hdr_gpu_unsupported;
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
                    .child(Self::card_title(t("settings.replay.card.video"), cx))
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "seconds",
                                t("settings.field.replay_seconds.label"),
                                Some(t("settings.field.replay_seconds.tip")),
                                settings.seconds != defaults.seconds,
                                None,
                                move |this, cx| this.update_replay(|r| r.seconds = def_seconds, cx),
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-len",
                                vec![
                                    (15u32, "15s".into()),
                                    (30, "30s".into()),
                                    (60, "1m".into()),
                                    (120, "2m".into()),
                                    (300, "5m".into()),
                                    (600, "10m".into()),
                                ],
                                &settings.seconds,
                                |this, v, cx| this.update_replay(|r| r.seconds = v, cx),
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "quality",
                                t("settings.field.replay_quality.label"),
                                Some(t("settings.field.replay_quality.tip")),
                                settings.quality != defaults.quality,
                                Some(bitrate_label),
                                move |this, cx| {
                                    let q = def_quality.clone();
                                    this.update_replay(|r| r.quality = q, cx);
                                },
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-qual",
                                vec![
                                    (
                                        "medium".to_string(),
                                        t("settings.replay.quality_short.medium"),
                                    ),
                                    ("high".to_string(), t("settings.replay.quality_short.high")),
                                    (
                                        "very_high".to_string(),
                                        t("settings.replay.quality_short.very_high"),
                                    ),
                                    (
                                        "ultra".to_string(),
                                        t("settings.replay.quality_short.ultra"),
                                    ),
                                ],
                                &settings.quality,
                                |this, v, cx| this.update_replay(|r| r.quality = v, cx),
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "fps",
                                t("settings.field.replay_fps.label"),
                                None,
                                settings.fps != defaults.fps,
                                Some("FPS".into()),
                                move |this, cx| this.update_replay(|r| r.fps = def_fps, cx),
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-fps",
                                vec![
                                    (30u32, "30".into()),
                                    (60, "60".into()),
                                    (120, "120".into()),
                                    (144, "144".into()),
                                ],
                                &settings.fps,
                                |this, v, cx| this.update_replay(|r| r.fps = v, cx),
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "resolution",
                                t("settings.field.replay_resolution.label"),
                                Some(t("settings.field.replay_resolution.help")),
                                settings.resolution != defaults.resolution,
                                None,
                                move |this, cx| {
                                    let res = def_res.clone();
                                    this.update_replay(|r| r.resolution = res, cx);
                                },
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-res",
                                vec![
                                    ("native".to_string(), t("settings.replay.res_short.native")),
                                    ("1280x720".to_string(), "720p".into()),
                                    ("1920x1080".to_string(), "1080p".into()),
                                    ("2560x1440".to_string(), "1440p".into()),
                                    ("3840x2160".to_string(), "4K".into()),
                                ],
                                &settings.resolution,
                                |this, v, cx| this.update_replay(|r| r.resolution = v, cx),
                                cx,
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(self.field_header(
                                "codec",
                                t("settings.field.replay_codec.label"),
                                Some(t("settings.field.replay_codec.help")),
                                settings.codec != defaults.codec,
                                None,
                                move |this, cx| {
                                    let c = def_codec.clone();
                                    this.update_replay(|r| r.codec = c, cx);
                                },
                                cx,
                            ))
                            .child(self.pill_rail(
                                "replay-codec",
                                vec![
                                    ("auto".to_string(), t("settings.replay.codec_short.auto")),
                                    ("h264".to_string(), "H.264".into()),
                                    ("hevc".to_string(), "HEVC".into()),
                                    ("av1".to_string(), "AV1".into()),
                                ],
                                &settings.codec,
                                |this, v, cx| this.update_replay(|r| r.codec = v, cx),
                                cx,
                            )),
                    )
                    .child(self.toggle_row(
                        "hdr",
                        t("settings.field.replay_hdr.label"),
                        Some(t("settings.field.replay_hdr.tip")),
                        settings.hdr,
                        hdr_disabled,
                        hdr_note,
                        settings.hdr != defaults.hdr,
                        |this, v, cx| this.update_replay(|r| r.hdr = v, cx),
                        move |this, cx| this.update_replay(|r| r.hdr = def_hdr, cx),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
