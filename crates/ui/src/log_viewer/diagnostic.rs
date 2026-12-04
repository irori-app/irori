//! Interactive 1-click diagnostic strip, missing-dependency chips, and Easy
//! mode launch summary card rendered above the log list in [`LogViewer`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use irori_services::troubleshoot::{Detail, Diagnosis, Fix, LaunchHint};

use super::LogViewer;
use crate::game_log::LogViewMode;
use crate::i18n::{t, t_args};
use crate::models;

fn headline_for(diag: &Diagnosis) -> SharedString {
    let Some(first) = diag.findings.first() else {
        return t("ui.logs.diagnostic_found");
    };
    match (&first.hint, first.detail.as_ref()) {
        (LaunchHint::MissingLibrary, Some(Detail::Libraries { dlls, .. }))
        | (LaunchHint::MissingLibrary, Some(Detail::ProgramLibraries { dlls }))
            if !dlls.is_empty() =>
        {
            t_args(
                "ui.logs.diagnostic_missing_deps",
                &[("detail", &dlls.join(", "))],
            )
        }
        (LaunchHint::MissingNativeLibrary, Some(Detail::NativeLibraries { libs, .. }))
            if !libs.is_empty() =>
        {
            t_args(
                "ui.logs.diagnostic_missing_deps",
                &[("detail", &libs.join(", "))],
            )
        }
        (LaunchHint::DotNet, _) => t("ui.logs.diagnostic_dotnet"),
        (LaunchHint::AntiCheat, Some(Detail::AntiCheat { names, .. })) if !names.is_empty() => {
            t_args(
                "ui.logs.diagnostic_detail",
                &[("detail", &names.join(", "))],
            )
        }
        (LaunchHint::WineserverMismatch, _) => t("ui.logs.diagnostic_wineserver"),
        (LaunchHint::Direct3D12 | LaunchHint::Wined3d, _) => t("ui.logs.diagnostic_graphics"),
        _ => t("ui.logs.diagnostic_found"),
    }
}

fn primary_fix_label(fix: &Fix, and_retry: bool) -> SharedString {
    match fix {
        Fix::Winetricks(verbs) => {
            let key = if and_retry {
                "ui.logs.fix_install_and_retry"
            } else {
                "ui.logs.fix_install_only"
            };
            t_args(key, &[("verbs", &verbs.join(", "))])
        }
        Fix::ApplyGamingProfile => t("ui.logs.fix_apply_gaming_profile"),
        Fix::EnableDxvk => t("ui.logs.fix_enable_dxvk"),
        Fix::EnableVkd3d => t("ui.logs.fix_enable_vkd3d"),
        Fix::UseFsync => t("ui.logs.fix_use_fsync"),
        Fix::StopWineserver => t("ui.logs.fix_stop_wineserver"),
        Fix::AntiCheatRuntimes => t("ui.logs.fix_anticheat"),
        Fix::SteamRuntime => t("ui.logs.fix_steam_runtime"),
        Fix::ClearTargetExe => t("ui.logs.fix_clear_target"),
        Fix::VerifyFiles => t("ui.logs.fix_verify_files"),
        Fix::OpenRedistUrl { label, .. } => {
            t_args("ui.logs.fix_download_redist", &[("name", label)])
        }
        Fix::InstallProtontricks(_) => t("ui.logs.fix_copy_protontricks"),
        Fix::NativeLibraryCommand(_)
        | Fix::VulkanDriver(_)
        | Fix::MapCount
        | Fix::PtraceScope(_) => t("ui.logs.fix_copy_command"),
        Fix::ProgramSettings => t("ui.logs.open_troubleshoot"),
    }
}

impl LogViewer {
    /// Easy-mode summary strip collapsing Irori's launch header and Wine
    /// `fixme:` noise while keeping 1-click access to the full header.
    pub(super) fn render_easy_summary(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.view_mode != LogViewMode::Easy {
            return None;
        }
        if self.launch_summary.header_lines == 0 && self.hidden_noise_count == 0 {
            return None;
        }
        let theme = cx.theme();
        let runtime_text = self.launch_summary.runtime.clone();
        let exit_code = self.diagnosis.as_ref().and_then(|d| d.exit_code);
        let noise = self.hidden_noise_count;
        let show_hdr = self.show_launch_header;

        Some(
            h_flex()
                .w_full()
                .px_3()
                .py_1p5()
                .gap_3()
                .flex_wrap()
                .items_center()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.6))
                .text_xs()
                .when_some(exit_code, |r, code| {
                    let col = if code == 0 {
                        theme.success
                    } else {
                        theme.danger
                    };
                    r.child(div().font_semibold().text_color(col).child(t_args(
                        "ui.logs.summary_exit",
                        &[("code", &code.to_string())],
                    )))
                })
                .when_some(runtime_text, |r, rt| {
                    r.child(div().text_color(theme.foreground).child(t_args(
                        "ui.logs.summary_runtime",
                        &[("runtime", rt.as_ref())],
                    )))
                })
                .when(noise > 0, |r| {
                    r.child(div().text_color(theme.muted_foreground).child(t_args(
                        "ui.logs.summary_noise_hidden",
                        &[("count", &noise.to_string())],
                    )))
                })
                .child(div().flex_1())
                .when(self.launch_summary.header_lines > 0, |r| {
                    r.child(
                        Button::new("lv-toggle-header")
                            .xsmall()
                            .ghost()
                            .label(if show_hdr {
                                t("ui.logs.hide_launch_header")
                            } else {
                                t("ui.logs.show_launch_header")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_launch_header = !this.show_launch_header;
                                this.refilter(cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    /// Rich 1-click diagnostic and missing-dependencies banner for game logs.
    pub(super) fn render_diagnostic_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let game_id = self.options.game_id.as_ref()?;
        let theme = cx.theme();

        if self.fix_succeeded {
            let gid = game_id.clone();
            return Some(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.success.opacity(0.45))
                    .bg(theme.success.opacity(0.1))
                    .child(Icon::new(IconName::Check).small().text_color(theme.success))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .child(t("ui.logs.fix_done")),
                    )
                    .child(
                        Button::new("lv-fix-relaunch")
                            .xsmall()
                            .primary()
                            .icon(IconName::Play)
                            .label(t("ui.logs.launch_game"))
                            .on_click(move |_, window, cx| {
                                crate::hooks::play_game(gid.clone(), window, cx);
                            }),
                    )
                    .into_any_element(),
            );
        }

        if self.diagnostic_dismissed {
            return None;
        }
        let diag = self.diagnosis.as_ref()?;
        if diag.findings.is_empty() {
            return None;
        }

        let headline = headline_for(diag);
        let evidence_line = diag.first_evidence_line();
        let primary_fix = diag
            .primary_auto_fix()
            .cloned()
            .or_else(|| diag.fixes.first().map(|o| o.fix.clone()));
        let is_applying = self.applying_fix.is_some();
        let live_step = if is_applying {
            models(cx)
                .statuses
                .read(cx)
                .get(game_id)
                .and_then(|s| s.context.clone())
        } else {
            None
        };
        let gid = game_id.clone();

        let mut card = v_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.danger.opacity(0.4))
            .bg(theme.danger.opacity(0.08));

        // Top row: headline + actions
        let mut top = h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(Icon::new(IconName::Wrench).small().text_color(theme.danger))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_medium()
                    .truncate()
                    .child(headline),
            );

        if is_applying {
            let status_lbl = live_step
                .map(SharedString::from)
                .unwrap_or_else(|| t("ui.logs.fix_installing"));
            top = top
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(status_lbl),
                )
                .child(
                    Button::new("lv-fix-cancel")
                        .xsmall()
                        .outline()
                        .label(t("ui.backups.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_fix(cx))),
                );
        } else {
            if let Some(fix) = primary_fix {
                let primary_lbl = primary_fix_label(&fix, true);
                let fix_primary = fix.clone();
                top = top.child(
                    Button::new("lv-fix-primary")
                        .xsmall()
                        .primary()
                        .label(primary_lbl)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_fix(fix_primary.clone(), true, window, cx);
                        })),
                );
                if matches!(fix, Fix::Winetricks(_)) {
                    let fix_only = fix.clone();
                    top = top.child(
                        Button::new("lv-fix-only")
                            .xsmall()
                            .outline()
                            .label(t("ui.logs.fix_install_only_short"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_fix(fix_only.clone(), false, window, cx);
                            })),
                    );
                }
                if fix != Fix::ApplyGamingProfile
                    && diag.fixes.iter().any(|o| o.fix == Fix::ApplyGamingProfile)
                {
                    top = top.child(
                        Button::new("lv-fix-gaming-profile")
                            .xsmall()
                            .outline()
                            .icon(IconName::Sparkles)
                            .label(t("ui.logs.fix_apply_gaming_profile"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_fix(Fix::ApplyGamingProfile, false, window, cx);
                            })),
                    );
                }
            }
            if let Some(line_idx) = evidence_line {
                top = top.child(
                    Button::new("lv-jump-evidence")
                        .xsmall()
                        .outline()
                        .label(t_args(
                            "ui.logs.jump_to_line",
                            &[("line", &(line_idx + 1).to_string())],
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.jump_to_line(line_idx, cx);
                        })),
                );
            }
            top = top
                .child(
                    Button::new("lv-troubleshoot")
                        .xsmall()
                        .ghost()
                        .label(t("ui.logs.open_troubleshoot"))
                        .on_click(move |_, window, cx| {
                            crate::hooks::open_troubleshooter(gid.clone(), window, cx);
                        }),
                )
                .child(
                    Button::new("lv-diag-dismiss")
                        .xsmall()
                        .ghost()
                        .icon(IconName::X)
                        .disabled(is_applying)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.diagnostic_dismissed = true;
                            cx.notify();
                        })),
                );
        }

        card = card.child(top);

        // Second row: missing vs already-installed dependency chips
        if !diag.missing_deps.is_empty() {
            let mut chips = h_flex().w_full().gap_1p5().flex_wrap().items_center();
            for dep in &diag.missing_deps {
                let (fg, bg, bd, label) = if dep.already_installed {
                    (
                        theme.success,
                        theme.success.opacity(0.12),
                        theme.success.opacity(0.35),
                        t_args(
                            "ui.logs.dep_installed_chip",
                            &[("label", dep.label), ("verb", dep.verb)],
                        ),
                    )
                } else {
                    (
                        theme.danger,
                        theme.danger.opacity(0.12),
                        theme.danger.opacity(0.35),
                        t_args(
                            "ui.logs.dep_missing_chip",
                            &[("trigger", &dep.trigger), ("verb", dep.verb)],
                        ),
                    )
                };
                chips = chips.child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(bd)
                        .bg(bg)
                        .text_xs()
                        .text_color(fg)
                        .child(label),
                );
            }
            card = card.child(chips);
        }

        Some(card.into_any_element())
    }
}
