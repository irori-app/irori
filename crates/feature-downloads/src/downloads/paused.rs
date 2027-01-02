//! Paused transfers keep their last byte counts without reporting a live rate.
use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{AnyElement, IntoElement, ParentElement as _, Styled as _, div};
use irori_core::{InstallProgress, util::format_bytes};
use irori_ui::components::BackdropInk;
use irori_ui::i18n::{t, t_args};

pub(super) fn summary(
    paused_progress: Option<InstallProgress>,
    ink: BackdropInk,
    has_backdrop: bool,
    cx: &gpui_kit::App,
) -> AnyElement {
    let theme = cx.theme();
    let left_status = h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .text_sm()
        .font_medium()
        .text_color(ink.muted)
        .child(Icon::new(IconName::CirclePause).small())
        .child(div().truncate().child(t("manage.downloads.current.paused")));
    if let Some(p) = paused_progress
        && let Some(pct) = p.percent
    {
        let paused_pct_color = if has_backdrop {
            ink.text.opacity(0.85)
        } else {
            theme.foreground.opacity(0.8)
        };
        let mut right_parts: Vec<AnyElement> = vec![
            div()
                .font_family(theme.mono_font_family.clone())
                .font_bold()
                .text_color(paused_pct_color)
                .child(format!("{pct:.0}%"))
                .into_any_element(),
        ];
        match (p.bytes_done, p.bytes_total) {
            (Some(d), Some(total)) if total > 0 => {
                right_parts.push(div().text_color(ink.muted).child("·").into_any_element());
                right_parts.push(
                    h_flex()
                        .items_baseline()
                        .gap_1()
                        .child(
                            div()
                                .font_semibold()
                                .text_color(ink.muted)
                                .child(format_bytes(d)),
                        )
                        .child(
                            div()
                                .font_medium()
                                .text_color(ink.muted.opacity(0.75))
                                .child(format!("/ {}", format_bytes(total))),
                        )
                        .into_any_element(),
                );
                if total > d {
                    right_parts.push(div().text_color(ink.muted).child("·").into_any_element());
                    right_parts.push(
                        div()
                            .font_medium()
                            .text_color(ink.muted.opacity(0.75))
                            .child(t_args(
                                "manage.downloads.pill.left",
                                &[("time", &format_bytes(total - d))],
                            ))
                            .into_any_element(),
                    );
                }
            }
            (Some(d), _) if d > 0 => {
                right_parts.push(div().text_color(ink.muted).child("·").into_any_element());
                right_parts.push(
                    div()
                        .font_semibold()
                        .text_color(ink.muted)
                        .child(format_bytes(d))
                        .into_any_element(),
                );
            }
            _ => {}
        }
        v_flex()
            .gap_2()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_baseline()
                    .justify_between()
                    .gap_4()
                    .child(left_status)
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_baseline()
                            .gap_1p5()
                            .text_sm()
                            .children(right_parts),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .opacity(0.45)
                    .child(Progress::new("current-progress-paused").value(pct)),
            )
            .into_any_element()
    } else {
        left_status.into_any_element()
    }
}
