//! Top verdict line (for app logs) and unified single-action Diagnostics card
//! (for games) rendered above the log viewer.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::link::Link;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div, px, rems,
};

use super::{LoadState, LogViewer};
use crate::fix::{self, CardAction};
use crate::i18n::{t, t_args};
use crate::models;
use crate::style::{TEXT_CONTRAST, legible};
use crate::surface::{hairline_color, icon_halo};

impl LogViewer {
    /// Renders the unified session health + context header card, followed by
    /// the 1-click game Diagnostics card whenever there is an active finding,
    /// fallback action, known fix, or undo.
    pub(super) fn render_top_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(strip) = self.render_verdict_strip(cx) {
            out.push(strip);
        }
        if let Some(card) = self.render_game_diagnostics_card(cx) {
            out.push(card);
        }
        out
    }

    fn render_verdict_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.state, LoadState::Loaded) {
            return None;
        }
        let theme = cx.theme();
        let border = hairline_color(cx);
        let (card_bg, radius, muted_fg, fg, magenta, success, danger, warning, mono) = (
            theme
                .secondary
                .opacity(if theme.mode.is_dark() { 0.55 } else { 0.72 }),
            theme.radius_lg,
            theme.muted_foreground,
            theme.foreground,
            theme.magenta,
            theme.success,
            theme.danger,
            theme.warning,
            theme.mono_font_family.clone(),
        );
        let v = self.verdict;
        let err_part = if v.errors == 1 {
            Some(t_args("ui.logs.verdict_error_one", &[("count", "1")]))
        } else if v.errors > 1 {
            Some(t_args(
                "ui.logs.verdict_errors",
                &[("count", &v.errors.to_string())],
            ))
        } else {
            None
        };
        let warn_part = if v.warnings == 1 {
            Some(t_args("ui.logs.verdict_warning_one", &[("count", "1")]))
        } else if v.warnings > 1 {
            Some(t_args(
                "ui.logs.verdict_warnings",
                &[("count", &v.warnings.to_string())],
            ))
        } else {
            None
        };
        let (icon, color, text): (IconName, Hsla, SharedString) = match (err_part, warn_part) {
            (Some(e), Some(w)) => (IconName::CircleX, danger, format!("{e} · {w}").into()),
            (Some(e), None) => (IconName::CircleX, danger, e),
            (None, Some(w)) => (IconName::TriangleAlert, warning, w),
            (None, None) => (IconName::Check, success, t("ui.logs.verdict_ok")),
        };

        let tinted_pill = |label: SharedString, tone: Hsla, use_mono: bool| {
            let text_col = legible(
                tone,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            );
            div()
                .px_2()
                .py(px(1.5))
                .rounded_full()
                .bg(tone.opacity(0.14))
                .border_1()
                .border_color(tone.opacity(0.32))
                .text_xs()
                .font_medium()
                .text_color(text_col)
                .when(use_mono, |d| d.font_family(mono.clone()))
                .child(label)
        };
        let neutral_pill = |label: SharedString, use_mono: bool| {
            div()
                .px_2()
                .py(px(1.5))
                .rounded_full()
                .bg(theme.background.opacity(0.55))
                .border_1()
                .border_color(border)
                .text_xs()
                .text_color(muted_fg)
                .when(use_mono, |d| d.font_family(mono.clone()))
                .child(label)
        };

        let runtime_pill = self
            .launch_summary
            .runtime
            .as_ref()
            .filter(|r| !r.trim().is_empty())
            .map(|r| tinted_pill(r.clone(), magenta, false));

        let exit_pill = self
            .diagnosis
            .as_ref()
            .and_then(|d| d.exit_code)
            .map(|code| {
                let label = t_args("ui.logs.exit_short", &[("code", &code.to_string())]);
                if code == 0 {
                    tinted_pill(label, success, true)
                } else {
                    tinted_pill(label, danger, true)
                }
            });

        let line_count = self.lines.len();
        let lines_pill = (line_count > 0).then(|| {
            neutral_pill(
                t_args(
                    "ui.logs.footer_total",
                    &[("count", &line_count.to_string())],
                ),
                false,
            )
        });

        Some(
            h_flex()
                .debug_selector(|| "log-verdict".into())
                .w_full()
                .px_4()
                .py_3()
                .gap_3()
                .flex_wrap()
                .items_center()
                .justify_between()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .gap_2p5()
                        .items_center()
                        .child(icon_halo(icon, color, rems(2.0), cx))
                        .child(div().text_sm().font_semibold().text_color(fg).child(text))
                        .children(runtime_pill)
                        .children(exit_pill)
                        .children(lines_pill),
                )
                .when(self.options.show_header_actions, |row| {
                    row.child(self.render_header_actions("lv", cx))
                })
                .into_any_element(),
        )
    }

    fn render_game_diagnostics_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let game_id = self.options.game_id.as_ref()?;
        let empty = irori_services::troubleshoot::Diagnosis::default();
        let diag = self.diagnosis.as_ref().unwrap_or(&empty);

        let has_findings = !diag.findings.is_empty();
        let failed_exit = diag.exit_code.is_some_and(|c| c != 0);
        let alt_wine = (has_findings || failed_exit)
            .then_some(self.alt_wine.as_ref())
            .flatten();
        let action = fix::card_action(diag, alt_wine, &self.pending_bundled);

        let has_card_content = has_findings
            || !action.is_none()
            || self.known_fix.is_some()
            || self.last_undo.is_some()
            || self.applying_fix;
        if !has_card_content {
            return None;
        }

        let theme = cx.theme();
        let accent = if has_findings || failed_exit {
            theme.danger
        } else {
            theme.info
        };
        let headline: SharedString = if has_findings {
            fix::diagnosis_headline(diag)
        } else if !self.pending_bundled.is_empty() {
            if self.pending_bundled.len() == 1 {
                t("ui.diagnostics.bundled_available_one")
            } else {
                t_args(
                    "ui.diagnostics.bundled_available",
                    &[("count", &self.pending_bundled.len().to_string())],
                )
            }
        } else if let Some(code) = diag.exit_code.filter(|&c| c != 0) {
            t_args("ui.diagnostics.exit_code", &[("code", &code.to_string())])
        } else {
            t("ui.diagnostics.ready")
        };

        let evidence = diag
            .findings
            .first()
            .and_then(|f| f.line())
            .map(|l| self.redact(l));
        let command_preview = match &action {
            CardAction::CopyCommand(cmd) => Some(cmd.clone()),
            _ => None,
        };
        let live_step = self.applying_fix.then(|| {
            models(cx)
                .statuses
                .read(cx)
                .get(game_id)
                .and_then(|s| s.context.clone())
                .map(SharedString::from)
                .unwrap_or_else(|| t("ui.logs.fix_installing"))
        });

        let community_note = self
            .known_fix
            .as_ref()
            .and_then(|kf| kf.notes.values().find(|n| !n.trim().is_empty()).cloned());
        let wiki_link = self
            .known_fix
            .as_ref()
            .and_then(|kf| kf.wiki_link.as_deref())
            .and_then(crate::web_url);

        let action_label = fix::card_action_label(&action);
        let action_for_click = action.clone();

        let mut left = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(headline),
            )
            .when_some(evidence, |col, ev| {
                col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .child(ev),
                )
            })
            .when_some(command_preview, |col, cmd| {
                col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .py_1()
                        .rounded(theme.radius)
                        .bg(theme.background)
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.foreground)
                        .child(cmd),
                )
            });

        if community_note.is_some() || wiki_link.is_some() {
            let note_text = community_note
                .map(SharedString::from)
                .unwrap_or_else(|| t("ui.diagnostics.community_tip"));
            left = left.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note_text)
                    .when_some(wiki_link, |row, link| {
                        row.child(
                            Link::new("diag-wiki-link")
                                .href(link)
                                .child(t("ui.diagnostics.open_wiki")),
                        )
                    }),
            );
        }

        if self.last_undo.is_some() && !self.applying_fix {
            left = left.child(
                h_flex().child(
                    Button::new("diag-undo-link")
                        .xsmall()
                        .ghost()
                        .rounded(gpui_kit::px(999.))
                        .label(t("ui.diagnostics.undo_last"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.undo_last_fix(window, cx);
                        })),
                ),
            );
        }

        let right: Option<AnyElement> = if let Some(step) = live_step {
            Some(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(step),
                    )
                    .child(
                        Button::new("lv-fix-cancel")
                            .small()
                            .outline()
                            .rounded(gpui_kit::px(999.))
                            .label(t("ui.backups.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_fix(cx))),
                    )
                    .into_any_element(),
            )
        } else {
            action_label.map(|lbl| {
                Button::new("lv-fix-primary")
                    .debug_selector(|| "lv-fix-primary".into())
                    .small()
                    .primary()
                    .rounded(gpui_kit::px(999.))
                    .icon(match action_for_click {
                        CardAction::CopyCommand(_) => IconName::Copy,
                        _ => IconName::Play,
                    })
                    .label(lbl)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_card_action(action_for_click.clone(), window, cx);
                    }))
                    .into_any_element()
            })
        };

        Some(
            h_flex()
                .debug_selector(|| "diagnostics-card".into())
                .w_full()
                .px_3()
                .py_2p5()
                .gap_3()
                .items_center()
                .flex_wrap()
                .rounded(theme.radius)
                .border_1()
                .border_color(accent.opacity(0.4))
                .bg(accent.opacity(0.08))
                .child(
                    Icon::new(if has_findings || failed_exit {
                        IconName::CircleX
                    } else {
                        IconName::Wrench
                    })
                    .small()
                    .text_color(accent),
                )
                .child(left)
                .children(right)
                .into_any_element(),
        )
    }
}
