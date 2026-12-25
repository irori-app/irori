//! Modal view for configuring and starting a Wine/Proton prefix backup.

use irori_services_backups::BackupsServiceExt as _;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div,
};
use irori_core::util::format_bytes;
use irori_runtime::prefix::PrefixBackupOptions;
use irori_services_backups::{PrefixBackupInspection, PrefixBackupRequest};

use super::{backup_filename, default_archive_dir};
use irori_ui::components::{Pill, PillTone, clamped_modal_height};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};
use irori_ui::style::max_h_scroll;
use irori_ui::theme::UiColors;

enum BackupStage {
    Loading,
    Ready(Box<PrefixBackupInspection>),
    Error(String),
}

pub(super) struct PrefixBackupDialog {
    focus: FocusHandle,
    prefix: PathBuf,
    display_name: Option<String>,
    stage: BackupStage,
    options: PrefixBackupOptions,
    stopping: bool,
    starting: bool,
}

impl Focusable for PrefixBackupDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PrefixBackupDialog {
    pub(super) fn new(
        prefix: PathBuf,
        display_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            focus,
            prefix,
            display_name,
            stage: BackupStage::Loading,
            options: PrefixBackupOptions::default(),
            stopping: false,
            starting: false,
        };
        this.load_inspection(window, cx);
        this
    }

    fn load_inspection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = BackupStage::Loading;
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let task = run(
            cx,
            async move { b.inspect_prefix_for_backup(&prefix).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.stopping = false;
                this.stage = match res {
                    Ok(info) => BackupStage::Ready(Box::new(info)),
                    Err(err) => BackupStage::Error(format!("{err:#}")),
                };
                cx.notify();
            }) {
                tracing::debug!("prefix backup dialog closed before inspect finished: {e:#}");
            }
        })
        .detach();
    }

    fn stop_running_wine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stopping || self.starting {
            return;
        }
        self.stopping = true;
        cx.notify();
        let b = backend(cx);
        let prefix = self.prefix.clone();
        let task = run(cx, async move { b.stop_prefix_for_backup(&prefix).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.stopping = false;
                if let Err(err) = res {
                    window.push_notification(
                        Notification::error(format!("{err:#}"))
                            .title(t("ui.prefix_backup.stop_failed")),
                        cx,
                    );
                    cx.notify();
                } else {
                    this.load_inspection(window, cx);
                }
            }) {
                tracing::debug!("prefix backup dialog closed before stop finished: {e:#}");
            }
        })
        .detach();
    }

    fn start_backup(&mut self, stop_running: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        let suggested_name = match &self.stage {
            BackupStage::Ready(info) => self
                .display_name
                .as_deref()
                .unwrap_or(info.name.as_str())
                .to_string(),
            _ => return,
        };
        let filename = backup_filename(&suggested_name);
        let rx = cx.prompt_for_new_path(&default_archive_dir(), Some(&filename));
        let prefix = self.prefix.clone();
        let options = self.options.clone();
        self.starting = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest_archive))) = rx.await else {
                if let Err(e) = this.update(cx, |this, cx| {
                    this.starting = false;
                    cx.notify();
                }) {
                    tracing::debug!("prefix backup dialog closed after picker cancel: {e:#}");
                }
                return;
            };
            let start_task = cx.update(|_, cx| {
                let b = backend(cx);
                let req = PrefixBackupRequest {
                    prefix: prefix.clone(),
                    dest_archive,
                    options,
                    stop_running,
                };
                run(cx, async move { b.start_prefix_backup(req).await })
            });
            let Ok(start_task) = start_task else {
                return;
            };
            let res = start_task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.starting = false;
                match res {
                    Ok(_) => {
                        window.close_dialog(cx);
                        window.push_notification(
                            Notification::info(t("ui.prefix_backup.started_body"))
                                .title(t("ui.prefix_backup.started_title")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("{err:#}"))
                                .title(t("ui.prefix_backup.start_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("prefix backup dialog closed after start: {e:#}");
            }
        })
        .detach();
    }

    fn render_ready(
        &self,
        info: &PrefixBackupInspection,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let estimated = info.estimate.estimated_bytes(&self.options);
        let busy = info.is_busy();
        let title_name: SharedString = self
            .display_name
            .clone()
            .unwrap_or_else(|| info.name.clone())
            .into();
        let path_text: SharedString = info.prefix.display().to_string().into();

        let summary_card = v_flex()
            .w_full()
            .gap_1p5()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary.opacity(0.35))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(title_name),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when_some(info.arch.clone(), |row, arch| {
                                row.child(Pill::tonal(arch.into(), PillTone::Neutral))
                            })
                            .child(Pill::tonal(
                                format_bytes(estimated).into(),
                                PillTone::Primary,
                            )),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .font_family(mono)
                    .text_color(c.muted)
                    .truncate()
                    .child(path_text),
            )
            .when(!info.games.is_empty(), |card| {
                let names: Vec<&str> = info.games.iter().map(|(_, t)| t.as_str()).collect();
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.muted)
                        .truncate()
                        .child(t_args(
                            "ui.prefix_backup.linked_games",
                            &[("games", &names.join(", "))],
                        )),
                )
            })
            .when(!info.external_symlinks.is_empty(), |card| {
                let count = info.external_symlinks.len();
                let key = if count == 1 {
                    "ui.prefix_backup.linked_folders_note_one"
                } else {
                    "ui.prefix_backup.linked_folders_note_other"
                };
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t_args(key, &[("count", &count.to_string())])),
                )
            });

        let install_detail = if info.estimate.install_dirs_bytes > 0 {
            t_args(
                "ui.prefix_backup.saves_size",
                &[("size", &format_bytes(info.estimate.install_dirs_bytes))],
            )
        } else {
            t("ui.prefix_backup.no_install_dirs")
        };
        let caches_detail = if info.estimate.caches_bytes > 0 {
            t_args(
                "ui.prefix_backup.saves_size",
                &[("size", &format_bytes(info.estimate.caches_bytes))],
            )
        } else {
            t("ui.prefix_backup.no_caches")
        };

        let locked = self.starting || self.stopping;
        let opts_card = v_flex()
            .w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.hairline)
            .overflow_hidden()
            .child(toggle_row(
                ToggleRowSpec {
                    id: "prefix-backup-skip-installs".into(),
                    label: t("ui.prefix_backup.skip_install_dirs"),
                    detail: install_detail,
                    checked: self.options.skip_install_dirs,
                    disabled: locked,
                    top_border: false,
                },
                cx.listener(|this, checked: &bool, _, cx| {
                    this.options.skip_install_dirs = *checked;
                    cx.notify();
                }),
                cx,
            ))
            .child(toggle_row(
                ToggleRowSpec {
                    id: "prefix-backup-skip-caches".into(),
                    label: t("ui.prefix_backup.skip_caches"),
                    detail: caches_detail,
                    checked: self.options.skip_caches,
                    disabled: locked,
                    top_border: true,
                },
                cx.listener(|this, checked: &bool, _, cx| {
                    this.options.skip_caches = *checked;
                    cx.notify();
                }),
                cx,
            ));

        let busy_banner = busy.then(|| self.render_running_banner(cx));

        let cta_label = if busy {
            t("ui.prefix_backup.stop_and_backup")
        } else {
            t("ui.prefix_backup.backup_cta")
        };

        let content = v_flex()
            .w_full()
            .gap_3()
            .child(summary_card)
            .children(busy_banner)
            .child(opts_card);

        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(max_h_scroll(
                "prefix-backup-scroll",
                clamped_modal_height(24.0, window),
                content,
            ))
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("prefix-backup-cancel")
                            .ghost()
                            .rounded_full()
                            .disabled(locked)
                            .label(t("ui.prefix_backup.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("prefix-backup-confirm")
                            .primary()
                            .rounded_full()
                            .icon(IconName::FileArchive)
                            .loading(self.starting)
                            .disabled(locked)
                            .label(cta_label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_backup(busy, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_running_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(c.warning.opacity(0.5))
            .bg(c.warning.opacity(0.10))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .text_color(c.warning)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.fg)
                            .child(t("ui.prefix_backup.running_warning")),
                    ),
            )
            .child(
                Button::new("prefix-backup-stop-wine")
                    .small()
                    .outline()
                    .rounded_full()
                    .loading(self.stopping)
                    .disabled(self.stopping || self.starting)
                    .label(t("ui.prefix_backup.stop_wine"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.stop_running_wine(window, cx);
                    })),
            )
            .into_any_element()
    }
}

impl Render for PrefixBackupDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let body = match &self.stage {
            BackupStage::Loading => h_flex()
                .items_center()
                .justify_center()
                .gap_2()
                .py_6()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("ui.prefix_backup.inspecting")),
                )
                .into_any_element(),
            BackupStage::Ready(info) => self.render_ready(info, window, cx),
            BackupStage::Error(msg) => v_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .p_3()
                        .rounded(cx.theme().radius)
                        .bg(c.danger.opacity(0.10))
                        .border_1()
                        .border_color(c.danger.opacity(0.4))
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .small()
                                .text_color(c.danger)
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().text_sm().child(msg.clone())),
                )
                .child(
                    DialogFooter::new().child(
                        Button::new("prefix-backup-error-close")
                            .ghost()
                            .rounded_full()
                            .label(t("ui.prefix_backup.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
                .into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .child(body)
    }
}

pub(super) struct ToggleRowSpec {
    pub(super) id: SharedString,
    pub(super) label: SharedString,
    pub(super) detail: SharedString,
    pub(super) checked: bool,
    pub(super) disabled: bool,
    pub(super) top_border: bool,
}

pub(super) fn toggle_row(
    spec: ToggleRowSpec,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let ToggleRowSpec {
        id,
        label,
        detail,
        checked,
        disabled,
        top_border,
    } = spec;
    let c = UiColors::of(cx);
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3()
        .py_2p5()
        .when(top_border, |r| r.border_t_1().border_color(c.hairline))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_sm()
                        .font_medium()
                        .truncate()
                        .child(label.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.muted)
                        .truncate()
                        .child(detail),
                ),
        )
        .child(
            div().flex_shrink_0().child(
                Switch::new(id)
                    .checked(checked)
                    .disabled(disabled)
                    .accessibility_label(label)
                    .on_change(on_change),
            ),
        )
        .into_any_element()
}
