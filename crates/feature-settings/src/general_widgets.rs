//! General settings widgets: compact achievement card detail chips with a
//! live mini-toast preview.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_core::settings::AchievementToastPrefs;
use irori_ui::components::label_with_tooltip;
use irori_ui::i18n::t;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::widgets::CAPSULE_RADIUS;

#[derive(Clone, Copy)]
struct DetailChip {
    id: &'static str,
    label_key: &'static str,
    get: fn(&AchievementToastPrefs) -> bool,
    set: fn(&mut AchievementToastPrefs, bool),
}

const DETAIL_CHIPS: &[DetailChip] = &[
    DetailChip {
        id: "ach-chip-game",
        label_key: "settings.achievement_details.game",
        get: |p| p.show_game,
        set: |p, on| p.show_game = on,
    },
    DetailChip {
        id: "ach-chip-description",
        label_key: "settings.achievement_details.description",
        get: |p| p.show_description,
        set: |p, on| p.show_description = on,
    },
    DetailChip {
        id: "ach-chip-rarity",
        label_key: "settings.achievement_details.rarity",
        get: |p| p.show_rarity,
        set: |p, on| p.show_rarity = on,
    },
    DetailChip {
        id: "ach-chip-progress",
        label_key: "settings.achievement_details.progress",
        get: |p| p.show_progress,
        set: |p, on| p.show_progress = on,
    },
    DetailChip {
        id: "ach-chip-points",
        label_key: "settings.achievement_details.points",
        get: |p| p.show_points,
        set: |p, on| p.show_points = on,
    },
];

/// Compact row of translucent capsule toggle chips controlling which extra
/// lines appear on an achievement card, paired with a live mini toast preview.
pub(crate) struct AchievementDetailsPanel {
    _sub: Subscription,
}

impl AchievementDetailsPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for AchievementDetailsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (notices_on, prefs) = {
            let app = &models(cx).settings.read(cx).app;
            (app.achievement_notices, app.achievement_toast.clone())
        };
        let c = UiColors::of(cx);
        let (hover_bg, radius_lg) = (cx.theme().secondary_hover, cx.theme().radius_lg);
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

        let chips = h_flex()
            .id("panel-achievement-details")
            .debug_selector(|| "panel-achievement-details".into())
            .flex_wrap()
            .gap_1p5()
            .children(DETAIL_CHIPS.iter().map(|chip| {
                let on = (chip.get)(&prefs);
                let (set, id) = (chip.set, chip.id);
                h_flex()
                    .id(ElementId::Name(id.into()))
                    .debug_selector(move || id.into())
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
                    .child(t(chip.label_key))
                    .on_click(move |_, _, cx| {
                        backend(cx)
                            .settings
                            .update_app(|s| set(&mut s.achievement_toast, !on));
                    })
            }));

        let wire_bar = |w: f32, h: f32, color| {
            div()
                .w(rems(w))
                .max_w_full()
                .h(rems(h))
                .rounded_full()
                .bg(color)
        };
        let preview = h_flex()
            .w_full()
            .max_w(rems(22.))
            .px_3()
            .py_2()
            .gap_2p5()
            .items_center()
            .rounded(radius_lg)
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .size_8()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(c.primary.opacity(0.16))
                    .border_1()
                    .border_color(c.primary.opacity(0.4))
                    .child(Icon::new(IconName::Trophy).small().text_color(active_fg)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_1()
                    .when(prefs.show_game, |col| {
                        col.child(wire_bar(5.5, 0.22, c.muted.opacity(0.35)))
                    })
                    .child(wire_bar(9.5, 0.32, c.fg.opacity(0.75)))
                    .when(prefs.show_description, |col| {
                        col.child(wire_bar(12., 0.22, c.muted.opacity(0.28)))
                    })
                    .when(prefs.show_progress, |col| {
                        col.child(
                            div()
                                .w_full()
                                .h(rems(0.18))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(c.muted.opacity(0.2))
                                .child(
                                    div()
                                        .w(rems(8.))
                                        .max_w_full()
                                        .h_full()
                                        .rounded_full()
                                        .bg(c.primary.opacity(0.8)),
                                ),
                        )
                    }),
            )
            .when(prefs.show_rarity || prefs.show_points, |row| {
                row.child(
                    v_flex()
                        .flex_shrink_0()
                        .items_end()
                        .gap_1()
                        .when(prefs.show_rarity, |col| {
                            col.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(c.primary.opacity(0.14))
                                    .text_xs()
                                    .text_color(active_fg)
                                    .child("4.2%"),
                            )
                        })
                        .when(prefs.show_points, |col| {
                            col.child(div().text_xs().text_color(c.muted).child("50 G"))
                        }),
                )
            });

        v_flex()
            .w_full()
            .gap_2p5()
            .child(heading)
            .child(chips)
            .child(preview)
            .child(retro_link)
    }
}
