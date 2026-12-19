//! Individual achievement cards and DLC/set headings inside the virtualized list.

use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, rems,
};
use irori_core::achievement_sets::SetProgress;
use irori_core::{Achievement, AchievementKind};
use irori_ui::components::{Pill, PillTone, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::{ROW_REMS, RarityTier, SET_REMS};
use crate::load::format_day;
use crate::page::GamePage;
use crate::page::ui::{pill_shell, progress_bar, trunc_sm, trunc_xs, xs};

pub(super) const ICON_REMS: f32 = 2.6;

fn kind_badge(kind: AchievementKind) -> (SharedString, PillTone) {
    match kind {
        AchievementKind::Progression => (t("game.achievements.kind_progression"), PillTone::Info),
        AchievementKind::WinCondition => {
            (t("game.achievements.kind_win_condition"), PillTone::Success)
        }
        AchievementKind::Missable => (t("game.achievements.kind_missable"), PillTone::Danger),
    }
}

impl GamePage {
    pub(super) fn render_achievement_row(
        &self,
        row: usize,
        a: &Achievement,
        icon_px: u32,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unlocked = a.is_unlocked();
        let hardcore = a.hardcore_unlocked_at.is_some();
        let unearnable = a.is_unearnable();
        let covered = !self.achievement_reveal.shows(a);
        let c = UiColors::of(cx);
        let (is_dark, mono) = {
            let t = cx.theme();
            (t.mode.is_dark(), t.mono_font_family.clone())
        };
        let hover_bg = irori_ui::surface::hover_wash(cx);

        let icon_url = if unlocked || a.image_locked.is_empty() {
            &a.image_unlocked
        } else {
            &a.image_locked
        };
        let image = (!icon_url.is_empty() && !covered)
            .then(|| art_img(icon_url, icon_px, true, cx))
            .flatten();

        let icon_box = div()
            .size(rems(ICON_REMS))
            .flex_shrink_0()
            .relative()
            .rounded(rems(0.5))
            .overflow_hidden()
            .bg(if unlocked {
                c.primary.opacity(0.16)
            } else {
                c.fg.opacity(0.08)
            })
            .border_1()
            .border_color(if hardcore {
                c.primary.opacity(0.80)
            } else if unlocked {
                c.primary.opacity(0.45)
            } else {
                c.hairline
            })
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(!unlocked, |i| i.grayscale(true)),
                ),
                None => d.flex().items_center().justify_center().child(
                    Icon::new(if unlocked {
                        IconName::Trophy
                    } else {
                        IconName::Lock
                    })
                    .small()
                    .text_color(if unlocked { c.primary } else { c.muted }),
                ),
            })
            .when(!unlocked, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0p5()
                        .right_0p5()
                        .p_0p5()
                        .rounded_full()
                        .bg(gpui_kit::black().opacity(0.75))
                        .child(
                            Icon::new(IconName::Lock)
                                .xsmall()
                                .text_color(gpui_kit::white().opacity(0.88)),
                        ),
                )
            });

        let (name, description) = if covered {
            (
                t("game.achievements.hidden_name").to_string(),
                t("game.achievements.hidden_description").to_string(),
            )
        } else {
            (a.name.clone(), a.description.clone())
        };
        let kind_pill = (!covered).then_some(a.kind).flatten().map(kind_badge);
        let progress = a
            .progress
            .filter(|p| p.is_finite() && !unlocked && !covered && !unearnable)
            .map(|p| p.clamp(0.0, 1.0));
        let rarity_pill = (a.rarity > 0.0).then(|| {
            Pill::tonal(
                format!("{:.1}%", a.rarity).into(),
                PillTone::Custom(RarityTier::classify(a.rarity).color(cx)),
            )
            .mono()
        });
        let points = (a.points > 0).then(|| {
            let key = if a.points == 1 {
                "game.achievements.worth_one"
            } else {
                "game.achievements.worth_other"
            };
            t_args(key, &[("points", &a.points.to_string())])
        });
        let status: Option<SharedString> = if unlocked {
            Some(
                a.unlock_time()
                    .filter(|d| !d.is_empty())
                    .map(|d| {
                        t_args(
                            "game.achievements.unlocked_at",
                            &[("date", &format_day(d, now))],
                        )
                    })
                    .unwrap_or_else(|| t("game.achievements.unlocked")),
            )
        } else if unearnable {
            Some(t("game.achievements.needs_dlc"))
        } else {
            None
        };
        let meta_line: Option<SharedString> = match (points, status) {
            (Some(p), Some(s)) => Some(format!("{p} · {s}").into()),
            (p, s) => p.or(s),
        };
        let id = a.id.clone();

        div()
            .w_full()
            .h(rems(ROW_REMS))
            .pb_1p5()
            .child(
                h_flex()
                    .id(("achievement-row", row))
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .gap_3()
                    .px_3p5()
                    .py_2()
                    .items_center()
                    .rounded(rems(0.75))
                    .bg(c.bg.opacity(if is_dark { 0.42 } else { 0.65 }))
                    .border_1()
                    .border_color(if unlocked {
                        c.primary.opacity(0.28)
                    } else {
                        c.hairline
                    })
                    .hover(move |s| s.bg(hover_bg))
                    .when(covered, |r| {
                        r.cursor_pointer()
                            .keyboard_focusable(cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.achievement_reveal.ids.insert(id.clone());
                                cx.notify();
                            }))
                    })
                    .child(icon_box)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .min_w_0()
                                    .items_center()
                                    .child(
                                        trunc_sm(
                                            name,
                                            if unlocked { c.fg } else { c.fg.opacity(0.84) },
                                        )
                                        .font_bold(),
                                    )
                                    .when(hardcore, |d| {
                                        let tip = t("game.achievements.hardcore_badge");
                                        d.child(
                                            pill_shell(
                                                c.primary.opacity(0.16),
                                                c.primary.opacity(0.45),
                                            )
                                            .id(("ach-hc", row))
                                            .flex_shrink_0()
                                            .size(rems(1.2))
                                            .justify_center()
                                            .tooltip(move |w, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    tip.clone(),
                                                )
                                                .build(w, cx)
                                            })
                                            .child(
                                                Icon::new(IconName::Flame)
                                                    .xsmall()
                                                    .text_color(c.primary),
                                            ),
                                        )
                                    })
                                    .when_some(kind_pill, |d, (label, tone)| {
                                        d.child(Pill::tonal(label, tone))
                                    }),
                            )
                            .when(!description.trim().is_empty(), |col| {
                                col.child(trunc_xs(description, c.muted))
                            })
                            .children(progress.map(|p| {
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .pt_0p5()
                                    .child(
                                        div().w(rems(8.)).child(
                                            Progress::new(("achievement-progress", row))
                                                .value(p * 100.0),
                                        ),
                                    )
                                    .child(
                                        xs(format!("{}%", (p * 100.0).round() as u32), c.muted)
                                            .font_family(mono.clone()),
                                    )
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .max_w(rems(13.))
                            .items_end()
                            .gap_1()
                            .children(rarity_pill)
                            .children(meta_line.map(|line| trunc_xs(line, c.muted))),
                    ),
            )
            .into_any_element()
    }
}

/// The heading of a set: its name, whether it is a DLC's, and its progress.
pub(super) fn render_set_heading(
    row: usize,
    set: &SetProgress,
    now: i64,
    cx: &mut Context<GamePage>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let is_dark = cx.theme().mode.is_dark();
    let name: SharedString = match &set.group {
        Some(g) if !g.name.trim().is_empty() => g.name.clone().into(),
        _ => t("game.achievements.set_other"),
    };
    let is_dlc = set.group.as_ref().is_some_and(|g| g.dlc_app_id.is_some());
    let badge = if set.unearnable() {
        Some((t("game.achievements.set_not_owned"), PillTone::Neutral))
    } else {
        is_dlc.then(|| (t("game.achievements.set_dlc"), PillTone::Info))
    };
    let complete = set.complete();
    let fraction = if set.total == 0 {
        0.0
    } else {
        set.unlocked as f32 / set.total as f32
    };
    let bar_color = if complete {
        c.success
    } else if set.unearnable() {
        c.muted
    } else {
        c.primary
    };
    let status = match set.completed_at() {
        Some(at) => t_args(
            "game.achievements.set_completed_at",
            &[("date", &format_day(at, now))],
        ),
        None => SharedString::from(format!("{}/{}", set.unlocked, set.total)),
    };
    div()
        .w_full()
        .h(rems(SET_REMS))
        .pb_1p5()
        .child(
            h_flex()
                .id(("achievement-set", row))
                .w_full()
                .h_full()
                .gap_3()
                .px_3p5()
                .items_center()
                .rounded(rems(0.65))
                .bg(c.secondary.opacity(if is_dark { 0.65 } else { 0.80 }))
                .border_1()
                .border_color(c.hairline)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().text_xs().font_bold().truncate().child(name))
                        .when_some(badge, |d, (label, tone)| d.child(Pill::tonal(label, tone))),
                )
                .child(
                    trunc_xs(status, if complete { c.success } else { c.muted })
                        .flex_shrink_0()
                        .max_w(rems(14.))
                        .font_semibold(),
                )
                .child(
                    progress_bar(fraction, rems(0.32), c.fg.opacity(0.14), bar_color)
                        .flex_shrink_0()
                        .w(rems(5.5)),
                ),
        )
        .into_any_element()
}

/// Device pixels of an icon `rems` wide.
pub(super) fn icon_px(window: &Window, rems: f32) -> u32 {
    let px: f32 = (window.rem_size() * rems * window.scale_factor())
        .ceil()
        .into();
    px as u32
}
