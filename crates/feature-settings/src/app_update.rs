//! Settings > About: whether a newer Irori is out, who updates this install,
//! "Check now", install channel, last-checked time, release notes, and for
//! installs no package manager updates, installing the update at the next
//! restart (`irori_services::self_update`).

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_core::util::unix_now;
use irori_services::app_update::release_page;
use irori_services::{AppUpdateStatus, InstallKind, SelfInstall, SelfUpdateChannel};
use irori_ui::components::{BrandMark, ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};
use irori_ui::models::models;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

pub use irori_ui::app_update::{
    can_install, can_run_in_terminal, install_update, restart_into_update, run_update_in_terminal,
};

use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_panel, neutral_pill_tag};

pub struct AppUpdatePanel {
    /// Why the last "Check now" failed.
    error: Option<String>,
    copied: bool,
    copied_version: bool,
    copy_reset: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AppUpdatePanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let model = models(cx).app_update.clone();
        let settings = models(cx).settings.clone();
        Self {
            error: None,
            copied: false,
            copied_version: false,
            copy_reset: None,
            _subscriptions: vec![
                cx.observe(&model, |_, _, cx| cx.notify()),
                cx.observe(&settings, |_, _, cx| cx.notify()),
            ],
        }
    }

    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move { b.check_app_update().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.error = result.err().map(|e| format!("{e:#}"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn copy_text(
        &mut self,
        text: String,
        version: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        (self.copied, self.copied_version) = (!version, version);
        cx.notify();
        self.copy_reset = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                (this.copied, this.copied_version, this.copy_reset) = (false, false, None);
                cx.notify();
            });
        }));
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        install_update(cx);
        cx.notify();
    }

    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        restart_into_update(window, cx).detach();
    }

    #[cfg(test)]
    pub(crate) fn trigger_restart_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restart(window, cx);
    }
}

/// Short label showing how this copy of Irori was installed.
fn channel_label(status: &AppUpdateStatus) -> SharedString {
    match &status.kind {
        InstallKind::Flatpak | InstallKind::FlatpakBundle => "Flatpak".into(),
        InstallKind::SystemPackage(Some(pm)) => pm.name().into(),
        InstallKind::SystemPackage(None) => t("settings.about.update.channel.system"),
        InstallKind::Nix => "Nix".into(),
        InstallKind::Source => t("settings.about.update.channel.source"),
        InstallKind::Packaged(_) => t("settings.about.update.channel.packaged"),
        InstallKind::Homebrew => "Homebrew".into(),
        InstallKind::Scoop => "Scoop".into(),
        InstallKind::Winget => "winget".into(),
        InstallKind::Manual => match status.self_update_channel {
            Some(SelfUpdateChannel::AppImage) => {
                if irori_core::paths::is_portable() {
                    format!(
                        "AppImage ({})",
                        t("settings.about.update.channel.windows_portable")
                    )
                    .into()
                } else {
                    "AppImage".into()
                }
            }
            Some(SelfUpdateChannel::Tarball) => t("settings.about.update.channel.tarball"),
            Some(SelfUpdateChannel::MacApp) => "macOS".into(),
            Some(SelfUpdateChannel::WindowsZip) => t("settings.about.update.channel.windows_zip"),
            Some(SelfUpdateChannel::WindowsPortable) => {
                t("settings.about.update.channel.windows_portable")
            }
            Some(SelfUpdateChannel::WindowsSetup) => {
                t("settings.about.update.channel.windows_setup")
            }
            None => t("settings.about.update.channel.manual"),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusTone {
    Normal,
    Warning,
    Danger,
}

/// The sentence and semantic tone for this install's update state, computed
/// together so color and text can never disagree.
fn status_presentation(
    status: &AppUpdateStatus,
    error: Option<&str>,
) -> (SharedString, StatusTone) {
    match &status.kind {
        InstallKind::Nix => return (t("settings.about.update.system"), StatusTone::Normal),
        InstallKind::Packaged(text) => return (text.clone().into(), StatusTone::Normal),
        InstallKind::Source => return (t("settings.about.update.source"), StatusTone::Normal),
        _ => {}
    }
    match &status.install {
        SelfInstall::Downloading { percent: Some(p) } => {
            return (
                t_args(
                    "settings.about.update.downloading_percent",
                    &[("percent", &p.to_string())],
                ),
                StatusTone::Normal,
            );
        }
        SelfInstall::Downloading { percent: None } => {
            return (t("settings.about.update.downloading"), StatusTone::Normal);
        }
        SelfInstall::Ready { version } => {
            return (
                t_args("settings.about.update.ready", &[("version", version)]),
                StatusTone::Normal,
            );
        }
        _ => {}
    }
    if status.checking {
        return (t("settings.about.update.checking"), StatusTone::Normal);
    }
    let localize_err = |e: &str| {
        if e.trim() == "Could not reach GitHub" {
            t("settings.about.update.unreachable_github")
        } else {
            e.to_owned().into()
        }
    };
    if let SelfInstall::Failed { error } = &status.install {
        let e = localize_err(error);
        return (
            t_args("settings.about.update.install_failed", &[("error", &e)]),
            StatusTone::Danger,
        );
    }
    if let SelfInstall::RolledBack { version } = &status.install {
        return (
            t_args(
                "settings.about.update.rolled_back",
                &[("version", version), ("current", &status.current)],
            ),
            StatusTone::Warning,
        );
    }
    if let Some(error) = error {
        let e = localize_err(error);
        return (
            t_args("settings.about.update.failed", &[("error", &e)]),
            StatusTone::Danger,
        );
    }
    let text = match (&status.available, status.kind.update_command()) {
        (Some(r), Some(command)) => t_args(
            "settings.about.update.available_command",
            &[("version", &r.version), ("command", command)],
        ),
        (Some(r), None) => t_args(
            "settings.about.update.available",
            &[("version", &r.version)],
        ),
        (None, _) if status.checked_at.is_some() => t("settings.about.update.up_to_date"),
        (None, _) => match &status.kind {
            InstallKind::Flatpak => t("settings.about.update.flatpak"),
            InstallKind::FlatpakBundle => t("settings.about.update.flatpak_bundle"),
            InstallKind::SystemPackage(_) => t("settings.about.update.system"),
            _ => t("settings.about.update.not_checked"),
        },
    };
    (text, StatusTone::Normal)
}

/// URL of the release notes most relevant to `status`, or `None` for source builds.
fn notes_url(status: &AppUpdateStatus) -> Option<String> {
    if status.kind == InstallKind::Source {
        return None;
    }
    let version = match &status.install {
        SelfInstall::Ready { version } => Some(version.as_str()),
        _ => status
            .available
            .as_ref()
            .map(|r| r.version.as_str())
            .or(match &status.install {
                SelfInstall::RolledBack { version } => Some(version.as_str()),
                _ => None,
            }),
    };
    Some(match version {
        Some(v) => status
            .available
            .as_ref()
            .filter(|r| r.version == v)
            .map(|r| r.url.clone())
            .unwrap_or_else(|| release_page(v)),
        None => release_page(&status.current),
    })
}

impl AppUpdatePanel {
    fn confirm(&self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let status = models(cx).app_update.read(cx).status.clone();
        let title = t(key);
        let detail = match (
            &status.install,
            status.kind.update_command(),
            &status.available,
        ) {
            (_, Some(command), _) => command.into(),
            (SelfInstall::Ready { version }, _, _) => {
                t_args("settings.about.update.ready", &[("version", version)])
            }
            (_, _, Some(release)) => t_args(
                "settings.about.update.available",
                &[("version", &release.version)],
            ),
            _ => return,
        };
        let panel = cx.entity();
        open_confirm_modal(
            ConfirmModalSpec::new(
                "about-update",
                IconName::Download,
                title.clone(),
                detail,
                t("settings.common.cancel"),
                title,
            ),
            std::rc::Rc::new(move |w, cx| {
                if models(cx).app_update.read(cx).status != status {
                    return;
                }
                panel.update(cx, |this, cx| match key {
                    "settings.about.update.restart" => this.restart(w, cx),
                    "settings.about.update.install" => this.install(cx),
                    "settings.about.update.run_in_terminal" => run_update_in_terminal(w, cx),
                    _ => unreachable!("unknown update action"),
                });
            }),
            window,
            cx,
        );
    }

    fn restart_btn(&self, restarting: bool, cx: &mut Context<Self>) -> Button {
        Button::new("app-update-restart")
            .debug_selector(|| "app-update-restart".into())
            .primary()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RotateCw)
            .label(t("settings.about.update.restart"))
            .loading(restarting)
            .disabled(restarting)
            .on_click(cx.listener(|this, _, window, cx| {
                this.confirm("settings.about.update.restart", window, cx)
            }))
    }

    fn command_pill(
        &self,
        command: &'static str,
        big: bool,
        run_in_terminal: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let c = UiColors::of(cx);
        let (icon, key) = if self.copied {
            (IconName::Check, "settings.common.copied")
        } else {
            (IconName::Copy, "settings.about.update.copy_command")
        };
        let on_copy =
            cx.listener(move |this, _, w, cx| this.copy_text(command.into(), false, w, cx));
        let copy_btn = Button::new("app-update-copy")
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(icon);
        let copy_btn = if big && !run_in_terminal {
            copy_btn.primary().label(t(key))
        } else {
            copy_btn
                .ghost()
                .compact()
                .accessibility_label(t(key))
                .tooltip(t(key))
        }
        .on_click(on_copy);
        let code = div()
            .min_w_0()
            .truncate()
            .font_family(cx.theme().mono_font_family.clone())
            .text_xs()
            .text_color(if big { c.fg } else { c.muted })
            .when(big, |d| d.flex_1())
            .child(command);
        h_flex()
            .items_center()
            .rounded_full()
            .bg(c.bg)
            .border_1()
            .border_color(irori_ui::surface::hairline_strong(cx))
            .gap_2()
            .when(big, |b| {
                b.w_full().justify_between().pl_3().pr_1p5().py_1p5()
            })
            .when(!big, |b| b.max_w_full().pl_2p5().pr_1().py_0p5())
            .child(code)
            .child(copy_btn)
            .when(big && run_in_terminal, |b| {
                b.child(
                    Button::new("app-update-run-terminal")
                        .debug_selector(|| "app-update-run-terminal".into())
                        .xsmall()
                        .primary()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Terminal)
                        .label(t("settings.about.update.run_in_terminal"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm("settings.about.update.run_in_terminal", window, cx)
                        })),
                )
            })
    }

    fn header_actions(
        &self,
        status: &AppUpdateStatus,
        channel: &str,
        notes_url: Option<String>,
        downloading: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let ver_text = format!("Irori {} ({channel})", env!("CARGO_PKG_VERSION"));
        let copy_v =
            cx.listener(move |this, _, w, cx| this.copy_text(ver_text.clone(), true, w, cx));
        let (v_icon, v_tip) = if self.copied_version {
            (IconName::Check, "settings.common.copied")
        } else {
            (IconName::Copy, "settings.about.copy_version")
        };
        let version_btn = Button::new("about-copy-version")
            .debug_selector(|| "about-copy-version".into())
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(v_icon)
            .label(format!("v{}", env!("CARGO_PKG_VERSION")))
            .tooltip(t(v_tip))
            .on_click(copy_v);

        let mut header_actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(version_btn);
        if let Some(url) = notes_url {
            header_actions = header_actions.child(
                Button::new("app-update-notes")
                    .debug_selector(|| "app-update-notes".into())
                    .outline()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::ExternalLink)
                    .label(t("settings.about.update.release_notes"))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        if status.kind.can_check_manually() {
            header_actions = header_actions.child(
                Button::new("app-update-check")
                    .debug_selector(|| "app-update-check".into())
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::RefreshCw)
                    .label(t(if self.error.is_some() {
                        "settings.common.retry"
                    } else {
                        "settings.about.update.check_now"
                    }))
                    .loading(status.checking)
                    .disabled(status.checking || downloading)
                    .on_click(cx.listener(|this, _, window, cx| this.check(window, cx))),
            );
        }

        header_actions
    }
}

impl Render for AppUpdatePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = models(cx).app_update.read(cx);
        let status = model.status.clone();
        let restarting = model.restarting;
        let (text, tone) = status_presentation(&status, self.error.as_deref());
        let downloading_percent = match status.install {
            SelfInstall::Downloading { percent } => Some(percent),
            _ => None,
        };
        let command = status.kind.update_command();
        let show_command_strip = command.is_some()
            && (status.available.is_some()
                || matches!(
                    status.kind,
                    InstallKind::Flatpak | InstallKind::SystemPackage(_)
                ));
        let notes_url = notes_url(&status);

        let mut actions = h_flex().flex_wrap().items_center().gap_2().flex_shrink_0();
        if let Some(release) = &status.available
            && status.kind.can_check_manually()
            && command.is_none()
        {
            let url = release.url.clone();
            let installable = can_install(&status);
            actions = match &status.install {
                SelfInstall::Ready { .. } if installable => {
                    actions.child(self.restart_btn(restarting, cx))
                }
                install if installable => {
                    let downloading = matches!(install, SelfInstall::Downloading { .. });
                    actions.child(
                        Button::new("app-update-install")
                            .debug_selector(|| "app-update-install".into())
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Download)
                            .label(t("settings.about.update.install"))
                            .loading(downloading)
                            .disabled(downloading)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm("settings.about.update.install", window, cx)
                            })),
                    )
                }
                _ => actions,
            };
            let download = Button::new("app-update-download")
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::ExternalLink)
                .label(t("settings.about.update.download"))
                .on_click(move |_, _, cx| cx.open_url(&url));
            actions = actions.child(if installable {
                download.outline()
            } else {
                download.primary()
            });
        } else if matches!(status.install, SelfInstall::Ready { .. }) {
            actions = actions.child(self.restart_btn(restarting, cx));
        }
        let run_in_terminal = can_run_in_terminal(&status);
        if let Some(cmd) = command.filter(|_| show_command_strip && status.available.is_none()) {
            actions = actions.child(self.command_pill(cmd, false, false, cx));
        }
        let prominent_bar = command
            .filter(|_| show_command_strip && status.available.is_some())
            .map(|cmd| self.command_pill(cmd, true, run_in_terminal, cx));
        let display_text = if prominent_bar.is_some()
            && tone == StatusTone::Normal
            && !status.checking
            && downloading_percent.is_none()
            && !matches!(status.install, SelfInstall::Ready { .. })
            && let Some(r) = &status.available
        {
            t_args(
                "settings.about.update.available",
                &[("version", &r.version)],
            )
        } else {
            text
        };

        let channel = channel_label(&status);
        let header_actions = self.header_actions(
            &status,
            &channel,
            notes_url,
            downloading_percent.is_some(),
            cx,
        );
        let c = UiColors::of(cx);
        let text_color = match tone {
            StatusTone::Danger => legible(c.danger, &[c.muted_bg, c.secondary], TEXT_CONTRAST, cx),
            StatusTone::Warning => {
                legible(c.warning, &[c.muted_bg, c.secondary], TEXT_CONTRAST, cx)
            }
            StatusTone::Normal => c.fg,
        };
        let last_checked = status
            .kind
            .can_check_manually()
            .then_some(())
            .and_then(|()| {
                status.checked_at.map(|at| {
                    t_args(
                        "settings.about.update.last_checked",
                        &[("when", &irori_ui::dates::relative_time(at, unix_now()))],
                    )
                })
            });

        let is_ready = matches!(status.install, SelfInstall::Ready { .. });
        let is_avail = status.available.is_some() && !is_ready && tone == StatusTone::Normal;
        let up_to_date =
            status.available.is_none() && status.checked_at.is_some() && tone == StatusTone::Normal;
        let dot_color = match tone {
            StatusTone::Danger => c.danger,
            StatusTone::Warning => c.warning,
            StatusTone::Normal if is_ready || up_to_date => c.success,
            StatusTone::Normal if is_avail || downloading_percent.is_some() => c.primary,
            StatusTone::Normal => c.muted,
        };
        let (strip_bg, strip_bdr) = match tone {
            StatusTone::Danger => (c.danger.opacity(0.08), c.danger.opacity(0.28)),
            StatusTone::Warning => (c.warning.opacity(0.08), c.warning.opacity(0.28)),
            StatusTone::Normal if is_ready => (c.success.opacity(0.10), c.success.opacity(0.32)),
            StatusTone::Normal if is_avail || downloading_percent.is_some() => {
                (c.primary.opacity(0.10), c.primary.opacity(0.32))
            }
            StatusTone::Normal => (
                c.bg.opacity(if cx.theme().mode.is_dark() {
                    0.52
                } else {
                    0.58
                }),
                c.hairline,
            ),
        };
        let channel_pill = h_flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(c.bg)
            .border_1()
            .border_color(c.hairline)
            .text_xs()
            .text_color(c.muted)
            .child(Icon::new(IconName::Package).xsmall())
            .child(channel);
        let hero_top = h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(17.))
                    .items_center()
                    .gap_3()
                    .child(BrandMark::new(rems(2.5)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_base().font_semibold().child("Irori"))
                                    .child(channel_pill)
                                    .child(neutral_pill_tag("GPL-3.0-or-later", cx)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .child(t("settings.about.tagline")),
                            ),
                    ),
            )
            .child(header_actions);
        let status_row = h_flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().size_2().rounded_full().bg(dot_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .text_color(text_color)
                            .child(display_text),
                    ),
            )
            .when_some(last_checked, |row, checked| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child(format!("· {checked}")),
                )
            });

        let (auto_check_on, highlight_on) = {
            let app = &models(cx).settings.read(cx).app;
            (app.check_for_app_updates, app.ui.highlight_changed_settings)
        };
        let auto_check_supported = status.kind.checks();
        let auto_check_changed =
            auto_check_on != crate::changed_defaults::default_app().check_for_app_updates;
        let auto_check_reset = auto_check_changed.then(|| {
            Button::new("reset-iroriCheckForAppUpdates")
                .debug_selector(|| "reset-iroriCheckForAppUpdates".into())
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .accessibility_label(t("settings.field.use_default"))
                .tooltip(t("settings.field.use_default"))
                .on_click(|_, _, cx| {
                    let def = crate::changed_defaults::default_app().check_for_app_updates;
                    irori_ui::backend(cx)
                        .settings
                        .update_app(|s| s.check_for_app_updates = def);
                })
                .into_any_element()
        });
        let auto_check_row = div().w_full().border_t_1().border_color(c.hairline).child(
            field_row(
                RowState {
                    label: t("settings.field.check_for_app_updates.label"),
                    help: t("settings.field.check_for_app_updates.help"),
                    tooltip: Some((
                        SharedString::new_static("iroriCheckForAppUpdates"),
                        t("settings.field.check_for_app_updates.tip"),
                    )),
                    reset: auto_check_reset,
                    changed_from_default: highlight_on && auto_check_changed,
                    ..RowState::default()
                },
                Switch::new("field-iroriCheckForAppUpdates")
                    .checked(auto_check_on)
                    .disabled(!auto_check_supported)
                    .accessibility_label(t("settings.field.check_for_app_updates.label"))
                    .on_change(|on: &bool, _, cx| {
                        let on = *on;
                        irori_ui::backend(cx)
                            .settings
                            .update_app(|s| s.check_for_app_updates = on);
                    })
                    .into_any_element(),
                cx,
            )
            .id("row-iroriCheckForAppUpdates")
            .debug_selector(|| "row-iroriCheckForAppUpdates".into()),
        );

        group_panel(cx)
            .child(hero_top)
            .child(
                v_flex()
                    .gap_2p5()
                    .px_4()
                    .py_2p5()
                    .border_t_1()
                    .border_color(strip_bdr)
                    .bg(strip_bg)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(status_row)
                            .child(actions),
                    )
                    .when_some(downloading_percent, |col, percent| {
                        col.child(irori_ui::motion::gliding_progress(
                            "app-update-progress",
                            percent.map(f32::from),
                        ))
                    })
                    .children(prominent_bar),
            )
            .child(auto_check_row)
    }
}

#[cfg(test)]
mod tests;
