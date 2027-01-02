//! Shared achievement HUD configuration panel (`AchievementDetailsPanel`)
//! rendered inside Settings -> General (and reusable from Big Picture).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px, rems, transparent_black,
};
use irori_settings_schema::{
    AchievementToastMode, AchievementToastPlace, AchievementToastPrefs, AchievementToastSound,
};
use irori_ui::components::label_with_tooltip;
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::achievement_toast::{
    Toast, ToastRenderOpts, preview_game_id, render_achievement_toast_card,
    sample_burst_achievements, sample_common_achievement, sample_rare_achievement,
};
use crate::achievement_toast_pose::Pose;

const CAPSULE_RADIUS: gpui_kit::Pixels = px(999.0);

type ChipSpec = (
    &'static str,
    &'static str,
    fn(&AchievementToastPrefs) -> bool,
    fn(&mut AchievementToastPrefs, bool),
);

const DETAIL_CHIPS: &[ChipSpec] = &[
    (
        "ach-chip-game",
        "settings.achievement_details.game",
        |p| p.show_game,
        |p, v| p.show_game = v,
    ),
    (
        "ach-chip-description",
        "settings.achievement_details.description",
        |p| p.show_description,
        |p, v| p.show_description = v,
    ),
    (
        "ach-chip-rarity",
        "settings.achievement_details.rarity",
        |p| p.show_rarity,
        |p, v| p.show_rarity = v,
    ),
    (
        "ach-chip-progress",
        "settings.achievement_details.progress",
        |p| p.show_progress,
        |p, v| p.show_progress = v,
    ),
    (
        "ach-chip-points",
        "settings.achievement_details.points",
        |p| p.show_points,
        |p, v| p.show_points = v,
    ),
    (
        "ach-chip-group",
        "settings.achievement_details.group",
        |p| p.show_group,
        |p, v| p.show_group = v,
    ),
    (
        "ach-chip-kind",
        "settings.achievement_details.kind",
        |p| p.show_kind,
        |p, v| p.show_kind = v,
    ),
];

const MODE_OPTIONS: &[(AchievementToastMode, &str, &str)] = &[
    (
        AchievementToastMode::Detailed,
        "ach-mode-detailed",
        "settings.achievement_details.mode_detailed",
    ),
    (
        AchievementToastMode::Compact,
        "ach-mode-compact",
        "settings.achievement_details.mode_compact",
    ),
];

const SOUND_OPTIONS: &[(AchievementToastSound, &str, &str)] = &[
    (
        AchievementToastSound::PackOrChime,
        "ach-sound-pack",
        "settings.achievement_details.sound_pack",
    ),
    (
        AchievementToastSound::Chime,
        "ach-sound-chime",
        "settings.achievement_details.sound_chime",
    ),
    (
        AchievementToastSound::Off,
        "ach-sound-off",
        "settings.achievement_details.sound_off",
    ),
];

const PLACE_ROWS: &[[(AchievementToastPlace, &str, &str); 3]] = &[
    [
        (
            AchievementToastPlace::TopLeft,
            "ach-place-tl",
            "settings.achievement_details.place_top_left",
        ),
        (
            AchievementToastPlace::TopCenter,
            "ach-place-tc",
            "settings.achievement_details.place_top_center",
        ),
        (
            AchievementToastPlace::TopRight,
            "ach-place-tr",
            "settings.achievement_details.place_top_right",
        ),
    ],
    [
        (
            AchievementToastPlace::BottomLeft,
            "ach-place-bl",
            "settings.achievement_details.place_bottom_left",
        ),
        (
            AchievementToastPlace::BottomCenter,
            "ach-place-bc",
            "settings.achievement_details.place_bottom_center",
        ),
        (
            AchievementToastPlace::BottomRight,
            "ach-place-br",
            "settings.achievement_details.place_bottom_right",
        ),
    ],
];

/// Achievement HUD settings panel with live 1:1 V2 preview, density toggle,
/// detail chips, 6-position anchor picker, sound selector, and live test triggers.
pub struct AchievementDetailsPanel {
    preview_rare: bool,
    _sub: Subscription,
}

impl AchievementDetailsPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            preview_rare: false,
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }

    fn render_preview(
        &self,
        prefs: &AchievementToastPrefs,
        c: UiColors,
        active_fg: Hsla,
        hover_bg: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sample = if self.preview_rare {
            sample_rare_achievement(
                &t("ui.achievement_toast.sample_rare_name"),
                &t("ui.achievement_toast.sample_rare_desc"),
                &t("ui.achievement_toast.sample_rare_group"),
            )
        } else {
            sample_common_achievement(
                &t("settings.pref.example_achievement"),
                &t("settings.pref.example_detail"),
                &t("ui.achievement_toast.sample_group"),
            )
        };
        let toast = Toast::new(&sample, "Blood West", Some((12, 40)), prefs);
        let card = render_achievement_toast_card(
            &toast,
            ToastRenderOpts {
                id: "achievement-sample",
                waiting: 0,
                pose: Pose::RESTING,
                place: prefs.place,
                reduce_transparency: irori_ui::theme::reduce_transparency(cx),
                preview_frame: true,
                viewport_width_px: None,
            },
            window,
            cx,
        )
        .debug_selector(|| "achievement-sample".into());

        let rarity_pill = h_flex()
            .p(px(2.0))
            .rounded_full()
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .gap_0p5()
            .children(
                [
                    (
                        false,
                        "ach-preview-common",
                        "settings.achievement_details.preview_common",
                    ),
                    (
                        true,
                        "ach-preview-rare",
                        "settings.achievement_details.preview_rare",
                    ),
                ]
                .into_iter()
                .map(|(is_rare, id, key)| {
                    let selected = self.preview_rare == is_rare;
                    div()
                        .id(ElementId::Name(id.into()))
                        .role(gpui_kit::Role::Button)
                        .aria_label(t(key))
                        .aria_toggled(selected.into())
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .text_xs()
                        .when(selected, |d| {
                            d.bg(c.primary.opacity(0.18))
                                .text_color(active_fg)
                                .font_medium()
                        })
                        .when(!selected, |d| {
                            d.text_color(c.muted)
                                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
                        })
                        .child(t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.preview_rare = is_rare;
                            cx.notify();
                        }))
                }),
            );

        let tests = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(test_btn(
                "ach-test-common",
                Some(IconName::Trophy),
                "settings.achievement_details.test_common",
                |cx| {
                    let a = sample_common_achievement(
                        &t("settings.pref.example_achievement"),
                        &t("settings.pref.example_detail"),
                        &t("ui.achievement_toast.sample_group"),
                    );
                    irori_ui::hooks::show_unlocks(preview_game_id(), vec![a], cx);
                },
            ))
            .child(test_btn(
                "ach-test-rare",
                Some(IconName::Sparkles),
                "settings.achievement_details.test_rare",
                |cx| {
                    let a = sample_rare_achievement(
                        &t("ui.achievement_toast.sample_rare_name"),
                        &t("ui.achievement_toast.sample_rare_desc"),
                        &t("ui.achievement_toast.sample_rare_group"),
                    );
                    irori_ui::hooks::show_unlocks(preview_game_id(), vec![a], cx);
                },
            ))
            .child(test_btn(
                "ach-test-burst",
                None,
                "settings.achievement_details.test_burst",
                |cx| {
                    let list = sample_burst_achievements(
                        &t("settings.pref.example_achievement"),
                        &t("settings.pref.example_detail"),
                        &t("ui.achievement_toast.sample_rare_name"),
                        &t("ui.achievement_toast.sample_rare_desc"),
                        &t("ui.achievement_toast.sample_group"),
                    );
                    irori_ui::hooks::show_unlocks(preview_game_id(), list, cx);
                },
            ));

        v_flex()
            .w_full()
            .gap_2()
            .child(card)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(rarity_pill)
                    .child(tests),
            )
            .into_any_element()
    }
}

fn test_btn(
    id: &'static str,
    icon: Option<IconName>,
    label_key: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let btn = Button::new(id)
        .debug_selector(move || id.into())
        .xsmall()
        .rounded(CAPSULE_RADIUS)
        .label(t(label_key))
        .on_click(move |_, _, cx| on_click(cx));
    match icon {
        Some(ic) => btn.outline().icon(ic).into_any_element(),
        None => btn.ghost().into_any_element(),
    }
}

#[derive(Clone, Copy)]
struct SegStyle {
    c: UiColors,
    active_fg: Hsla,
    hover_bg: Hsla,
}

fn segment_button(
    id: &'static str,
    label_key: &'static str,
    selected: bool,
    style: SegStyle,
    cx: &App,
    on_click: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let SegStyle {
        c,
        active_fg,
        hover_bg,
    } = style;
    div()
        .id(ElementId::Name(id.into()))
        .debug_selector(move || id.into())
        .role(gpui_kit::Role::Button)
        .aria_label(t(label_key))
        .aria_toggled(selected.into())
        .keyboard_focusable(cx)
        .cursor_pointer()
        .flex_1()
        .w_0()
        .py_1()
        .px_2()
        .rounded_full()
        .border_1()
        .text_xs()
        .text_center()
        .truncate()
        .when(selected, |d| {
            d.bg(c.primary.opacity(0.16))
                .border_color(c.primary.opacity(0.55))
                .text_color(active_fg)
                .font_medium()
        })
        .when(!selected, |d| {
            d.border_color(transparent_black())
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .child(t(label_key))
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}

fn labeled_group(label_key: &'static str, c: UiColors, body: AnyElement) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_medium()
                .text_color(c.muted)
                .child(t(label_key)),
        )
        .child(body)
        .into_any_element()
}

fn pill_container(c: UiColors, children: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .w_full()
        .max_w(rems(22.5))
        .p(px(2.0))
        .gap_1()
        .rounded_full()
        .bg(c.bg)
        .border_1()
        .border_color(c.hairline)
        .children(children)
        .into_any_element()
}

fn render_chips(
    prefs: &AchievementToastPrefs,
    c: UiColors,
    active_fg: Hsla,
    hover_bg: Hsla,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id("panel-achievement-details")
        .debug_selector(|| "panel-achievement-details".into())
        .flex_wrap()
        .gap_1p5()
        .children(DETAIL_CHIPS.iter().map(|&(id, key, get, set)| {
            let on = get(prefs);
            h_flex()
                .id(ElementId::Name(id.into()))
                .debug_selector(move || id.into())
                .role(gpui_kit::Role::Button)
                .aria_label(t(key))
                .aria_toggled(on.into())
                .keyboard_focusable(cx)
                .cursor_pointer()
                .items_center()
                .gap_1()
                .px_2p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .when(on, |d| {
                    d.bg(c.primary.opacity(0.16))
                        .border_color(c.primary.opacity(0.55))
                        .text_color(active_fg)
                        .font_medium()
                        .child(Icon::new(IconName::Check).xsmall().text_color(active_fg))
                })
                .when(!on, |d| {
                    d.bg(c.bg)
                        .border_color(c.hairline)
                        .text_color(c.muted)
                        .hover(move |s| s.bg(hover_bg).text_color(c.fg))
                })
                .child(t(key))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .settings
                        .update_app(|s| set(&mut s.achievement_toast, !on));
                })
        }))
        .into_any_element()
}

fn render_controls(
    prefs: &AchievementToastPrefs,
    c: UiColors,
    active_fg: Hsla,
    hover_bg: Hsla,
    cx: &App,
) -> AnyElement {
    let style = SegStyle {
        c,
        active_fg,
        hover_bg,
    };
    let mode_row = labeled_group(
        "settings.achievement_details.mode",
        c,
        pill_container(
            c,
            MODE_OPTIONS
                .iter()
                .map(|&(mode, id, key)| {
                    segment_button(id, key, prefs.mode == mode, style, cx, move |cx| {
                        backend(cx)
                            .settings
                            .update_app(|s| s.achievement_toast.mode = mode);
                    })
                })
                .collect(),
        ),
    );
    let place_grid = labeled_group(
        "settings.achievement_details.place",
        c,
        v_flex()
            .w_full()
            .max_w(rems(22.5))
            .p_1p5()
            .gap_1()
            .rounded(rems(0.65))
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .children(PLACE_ROWS.iter().map(|row| {
                h_flex()
                    .w_full()
                    .gap_1()
                    .children(row.iter().map(|&(place, id, key)| {
                        segment_button(id, key, prefs.place == place, style, cx, move |cx| {
                            backend(cx)
                                .settings
                                .update_app(|s| s.achievement_toast.place = place);
                        })
                    }))
            }))
            .into_any_element(),
    );
    let sound_row = labeled_group(
        "settings.achievement_details.sound",
        c,
        pill_container(
            c,
            SOUND_OPTIONS
                .iter()
                .map(|&(sound, id, key)| {
                    segment_button(id, key, prefs.sound == sound, style, cx, move |cx| {
                        backend(cx)
                            .settings
                            .update_app(|s| s.achievement_toast.sound = sound);
                    })
                })
                .collect(),
        ),
    );
    let native_row = h_flex()
        .w_full()
        .max_w(rems(22.5))
        .items_center()
        .justify_between()
        .gap_3()
        .child(label_with_tooltip(
            t("settings.achievement_details.over_native"),
            Some((
                SharedString::new_static("achievement-over-native"),
                t("settings.achievement_details.over_native_help"),
            )),
            cx,
        ))
        .child(
            Switch::new("ach-over-native-overlays")
                .checked(prefs.over_native_overlays)
                .on_change(|checked, _, cx| {
                    backend(cx).settings.update_app(|s| {
                        s.achievement_toast.over_native_overlays = *checked;
                    });
                }),
        );

    v_flex()
        .w_full()
        .gap_3()
        .child(mode_row)
        .child(place_grid)
        .child(sound_row)
        .child(native_row)
        .into_any_element()
}

impl Render for AchievementDetailsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (notices_on, prefs) = {
            let app = &models(cx).settings.read(cx).app;
            (app.achievement_notices, app.achievement_toast.clone())
        };
        let c = UiColors::of(cx);
        let hover_bg = cx.theme().secondary_hover;
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

        let retro_link = h_flex()
            .w_full()
            .when(notices_on, |r| {
                r.pt_2().border_t_1().border_color(c.hairline)
            })
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.achievement_details.retro_hint")),
            )
            .child(
                Button::new("achievement-retroachievements-link")
                    .debug_selector(|| "achievement-retroachievements-link".into())
                    .ghost()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::ExternalLink)
                    .label(t("settings.achievement_details.retro_link"))
                    .on_click(|_, _, cx| navigate(Route::Emulators, cx)),
            );

        if !notices_on {
            return v_flex().w_full().child(retro_link);
        }

        let heading = label_with_tooltip(
            t("settings.field.panel_achievement_details.label"),
            Some((
                SharedString::new_static("panel.achievement-details"),
                t("settings.field.achievement_toast_line.help"),
            )),
            cx,
        );

        v_flex()
            .w_full()
            .gap_3()
            .child(heading)
            .child(render_chips(&prefs, c, active_fg, hover_bg, cx))
            .child(self.render_preview(&prefs, c, active_fg, hover_bg, window, cx))
            .child(render_controls(&prefs, c, active_fg, hover_bg, cx))
            .child(retro_link)
    }
}
