//! Top verdict line (for app logs) and unified single-action Diagnostics card
//! (for games) rendered above the log viewer.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::link::Link;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div,
};

use super::{LoadState, LogViewer};
use crate::fix::{self, CardAction};
use crate::i18n::{t, t_args};
use crate::models;

impl LogViewer {
    /// Renders either the game Diagnostics card (when there is an active finding,
    /// fallback action, community tip, or undo) or a concise 1-line session verdict.
    pub(super) fn render_top_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(card) = self.render_game_diagnostics_card(cx) {
            return Some(card);
        }
        self.render_verdict_strip(cx)
    }

    fn render_verdict_strip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !matches!(self.state, LoadState::Loaded) {
            return None;
        }
        let theme = cx.theme();
        let v = self.verdict;
        let (icon, color, text) = if v.errors > 0 && v.warnings > 0 {
            (
                IconName::CircleX,
                theme.danger,
                t_args(
                    "ui.logs.verdict_errors_warnings",
                    &[
                        ("errors", &v.errors.to_string()),
                        ("warnings", &v.warnings.to_string()),
                    ],
                ),
            )
        } else if v.errors > 0 {
            let key = if v.errors == 1 {
                "ui.logs.verdict_error_one"
            } else {
                "ui.logs.verdict_errors"
            };
            (
                IconName::CircleX,
                theme.danger,
                t_args(key, &[("count", &v.errors.to_string())]),
            )
        } else if v.warnings > 0 {
            let key = if v.warnings == 1 {
                "ui.logs.verdict_warning_one"
            } else {
                "ui.logs.verdict_warnings"
            };
            (
                IconName::TriangleAlert,
                theme.warning,
                t_args(key, &[("count", &v.warnings.to_string())]),
            )
        } else {
            (IconName::Check, theme.success, t("ui.logs.verdict_ok"))
        };

        Some(
            h_flex()
                .debug_selector(|| "log-verdict".into())
                .w_full()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded(theme.radius)
                .border_1()
                .border_color(color.opacity(0.35))
                .bg(color.opacity(0.08))
                .child(Icon::new(icon).small().text_color(color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_medium()
                        .text_color(theme.foreground)
                        .truncate()
                        .child(text),
                )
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
            t_args(
                "ui.diagnostics.bundled_available",
                &[("count", &self.pending_bundled.len().to_string())],
            )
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
