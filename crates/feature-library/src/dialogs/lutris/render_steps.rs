use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_scripts::{ProgramKind, WineMatch};
use irori_services::scripts::autosetup_store_name;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, navigate};

use super::render::{mono_block, muted, section};
use super::{LutrisDialog, Pending};

fn consent_mono_section(
    title: SharedString,
    id: &'static str,
    lines: Vec<String>,
    cx: &App,
) -> AnyElement {
    section(title, cx)
        .child(mono_block(id, lines, cx))
        .into_any_element()
}

impl LutrisDialog {
    fn render_wine_line(&self, cx: &App) -> Option<AnyElement> {
        let pick = self.wine.as_ref()?;
        let text = match &pick.matched {
            Some(WineMatch::Close { requested, .. }) => t_args(
                "library.lutris.consent.wine_close",
                &[("requested", requested), ("build", &pick.build.name)],
            ),
            Some(WineMatch::NotAvailable { requested }) => t_args(
                "library.lutris.consent.wine_missing",
                &[("requested", requested), ("build", &pick.build.name)],
            ),
            _ => t_args(
                "library.lutris.consent.wine",
                &[("build", &pick.build.name)],
            ),
        };
        Some(muted(text, cx).into_any_element())
    }

    pub(super) fn render_consent(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(plan) = &self.consent else {
            return div().into_any_element();
        };
        let total: u64 = plan.downloads.iter().filter_map(|d| d.size).sum();
        let mut body = v_flex()
            .gap_4()
            .child(div().text_sm().child(t("library.lutris.consent.intro")));
        // First: the list scrolls, and this is what the user most needs to read.
        if plan.needs_shell_ack() {
            let lines = plan
                .shell_commands
                .iter()
                .flat_map(|c| {
                    let mut l = vec![format!(
                        "# {}",
                        t_args(
                            "library.lutris.consent.shell_step",
                            &[("step", &c.step.to_string())]
                        )
                    )];
                    l.extend(c.command.lines().map(str::to_string));
                    if c.resolved != c.command {
                        l.push(format!("# {}", t("library.lutris.consent.shell_resolved")));
                        l.extend(c.resolved.lines().map(str::to_string));
                    }
                    l
                })
                .collect();
            body = body.child(
                section(t("library.lutris.consent.shell"), cx)
                    .child(Alert::warning(
                        "lutris-shell-warning",
                        t("library.lutris.consent.shell_warning"),
                    ))
                    .child(mono_block("lutris-shell", lines, cx))
                    .child(
                        Checkbox::new("lutris-shell-ack")
                            .label(t("library.lutris.consent.shell_ack"))
                            .checked(self.checks.shell_acknowledged)
                            .on_click(cx.listener(|this, v: &bool, _, cx| {
                                this.checks.shell_acknowledged = *v;
                                cx.notify();
                            })),
                    ),
            );
        }
        if cfg!(target_os = "linux") {
            body = body.child(self.render_sandbox_choice(cx));
        }
        if !plan.downloads.is_empty() {
            let hosts: Vec<String> = {
                let mut h: Vec<String> = plan.downloads.iter().map(|d| d.host.clone()).collect();
                h.sort();
                h.dedup();
                h
            };
            body = body.child(
                section(t("library.lutris.consent.downloads"), cx).child(muted(
                    t_args(
                        "library.lutris.consent.downloads_body",
                        &[
                            ("count", &plan.downloads.len().to_string()),
                            ("hosts", &hosts.join(", ")),
                            ("size", &format_bytes(total)),
                        ],
                    ),
                    cx,
                )),
            );
        }
        if !plan.outside_writes.is_empty() {
            let rows: Vec<AnyElement> = plan
                .outside_writes
                .iter()
                .enumerate()
                .map(|(ix, w)| {
                    let label = t_args(
                        "library.lutris.consent.write",
                        &[("path", &w.path), ("command", &w.command)],
                    );
                    if w.resolved.is_some() {
                        Checkbox::new(ElementId::Name(format!("lutris-write-{ix}").into()))
                            .label(label)
                            .checked(self.checks.outside.get(ix).copied().unwrap_or(false))
                            .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                if let Some(b) = this.checks.outside.get_mut(ix) {
                                    *b = *v;
                                }
                                cx.notify();
                            }))
                            .into_any_element()
                    } else {
                        v_flex()
                            .child(div().text_sm().min_w_0().child(label))
                            .child(muted(t("library.lutris.consent.write_later"), cx))
                            .into_any_element()
                    }
                })
                .collect();
            body = body.child(
                section(t("library.lutris.consent.writes"), cx)
                    .child(muted(t("library.lutris.consent.writes_hint"), cx))
                    .children(rows),
            );
        }
        if let Some(game) = &plan.game {
            let line = format!("{} {}", game.program, game.args)
                .trim_end()
                .to_string();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.game"),
                "lutris-game",
                vec![line],
                cx,
            ));
        }
        if !plan.env.is_empty() {
            let lines = plan
                .env
                .iter()
                .map(|e| match e.step {
                    Some(step) => format!("{step}. {}={}", e.key, e.value),
                    None => format!("{}={}", e.key, e.value),
                })
                .collect();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.env"),
                "lutris-env",
                lines,
                cx,
            ));
        }
        if !plan.dll_overrides.is_empty() {
            let lines = plan
                .dll_overrides
                .iter()
                .map(|o| format!("{}={}", o.dll, o.mode))
                .collect();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.dll_overrides"),
                "lutris-dll-overrides",
                lines,
                cx,
            ));
        }
        if !plan.programs.is_empty() {
            let lines = plan
                .programs
                .iter()
                .map(|p| {
                    let kind = match p.kind {
                        ProgramKind::Native => t("library.lutris.consent.kind_program"),
                        ProgramKind::Wine => "Wine".into(),
                        ProgramKind::Dosbox => "DOSBox".into(),
                    };
                    format!("{}. [{kind}] {} {}", p.step, p.program, p.args)
                        .trim_end()
                        .to_string()
                })
                .collect();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.programs"),
                "lutris-programs",
                lines,
                cx,
            ));
        }
        if !plan.registry.is_empty() {
            let lines = plan
                .registry
                .iter()
                .map(|r| format!("{}\\{} = {} ({})", r.path, r.key, r.value, r.kind.name()))
                .collect();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.registry"),
                "lutris-registry",
                lines,
                cx,
            ));
        }
        if !plan.winetricks.is_empty() {
            let verbs: Vec<String> = plan
                .winetricks
                .iter()
                .flat_map(|w| w.verbs.clone())
                .collect();
            body = body.child(consent_mono_section(
                t("library.lutris.consent.winetricks"),
                "lutris-winetricks",
                vec![verbs.join(" ")],
                cx,
            ));
        }
        if let Some(a) = plan.autosetups.first() {
            body = body.child(Alert::warning(
                "lutris-autosetup",
                t_args(
                    "library.lutris.failed.store",
                    &[("store", autosetup_store_name(a.store))],
                ),
            ));
        }
        body = body.children(self.render_wine_line(cx));
        v_flex()
            .id("lutris-consent")
            .max_h(rems(30.))
            .overflow_y_scroll()
            .child(body)
            .into_any_element()
    }

    /// Whether the script's programs, and the game it installs, run in a
    /// sandbox: without the network, without the home folder, or both.
    fn render_sandbox_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let sandbox = self.checks.sandbox;
        section(t("library.lutris.consent.sandbox"), cx)
            .child(muted(t("library.lutris.consent.sandbox_hint"), cx))
            .child(
                Checkbox::new("lutris-sandbox-network")
                    .label(t("library.lutris.consent.sandbox_network"))
                    .checked(sandbox.no_network)
                    .on_click(cx.listener(|this, v: &bool, _, cx| {
                        this.checks.sandbox.no_network = *v;
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("lutris-sandbox-home")
                    .label(t("library.lutris.consent.sandbox_home"))
                    .checked(sandbox.no_home)
                    .on_click(cx.listener(|this, v: &bool, _, cx| {
                        this.checks.sandbox.no_home = *v;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pending = self.pending.as_ref()?;
        let body = match pending {
            Pending::Menu {
                request, selected, ..
            } => v_flex()
                .gap_2()
                .child(
                    div().text_sm().font_medium().child(
                        request
                            .description
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("library.lutris.prompt.menu")),
                    ),
                )
                .child(
                    RadioGroup::vertical("lutris-menu")
                        .children(request.options.iter().map(|o| o.label.clone()))
                        .selected_index(*selected)
                        .on_change(cx.listener(|this, ix: &usize, _, cx| {
                            if let Some(Pending::Menu { selected, .. }) = &mut this.pending {
                                *selected = Some(*ix);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("lutris-menu-continue")
                            .primary()
                            .small()
                            .label(t("library.lutris.prompt.continue"))
                            .disabled(selected.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.answer_menu(cx))),
                    ),
                ),
            Pending::File { request, .. } => v_flex()
                .gap_2()
                .child(
                    div().text_sm().font_medium().child(
                        request
                            .prompt
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| {
                                t_args("library.lutris.prompt.file", &[("file", &request.file_id)])
                            }),
                    ),
                )
                .when_some(request.filename.clone(), |d, name| {
                    d.child(muted(
                        t_args("library.lutris.prompt.expected", &[("name", &name)]),
                        cx,
                    ))
                })
                .child(self.prompt_buttons(cx)),
            Pending::Disc { request, retry, .. } => v_flex()
                .gap_2()
                .child(
                    div().text_sm().font_medium().child(
                        request
                            .message
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("library.lutris.prompt.disc")),
                    ),
                )
                .child(muted(
                    t_args(
                        "library.lutris.prompt.disc_needs",
                        &[("file", &request.requires)],
                    ),
                    cx,
                ))
                .when(*retry, |d| {
                    d.child(Alert::warning(
                        "lutris-disc-retry",
                        t_args(
                            "library.lutris.prompt.disc_retry",
                            &[("file", &request.requires)],
                        ),
                    ))
                })
                .child(self.prompt_buttons(cx)),
        };
        Some(
            div()
                .p_3()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().ring)
                .child(body)
                .into_any_element(),
        )
    }

    fn prompt_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .justify_end()
            .child(
                Button::new("lutris-prompt-choose")
                    .primary()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label(t("library.lutris.prompt.choose"))
                    .on_click(cx.listener(|this, _, window, cx| this.answer_path(window, cx))),
            )
            .into_any_element()
    }

    pub(super) fn render_progress(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.running else {
            return div().into_any_element();
        };
        let (rolling_back, step, download, log) = {
            let p = run.progress.lock();
            let log = if self.show_details {
                p.log.iter().cloned().collect()
            } else {
                Vec::new()
            };
            (p.rolling_back, p.step.clone(), p.download.clone(), log)
        };
        let headline: SharedString = if rolling_back {
            t("library.lutris.progress.rolling_back")
        } else if self.finishing {
            t("library.lutris.progress.adding")
        } else {
            match &step {
                Some(step) => t_args(
                    "library.lutris.progress.step",
                    &[
                        ("step", &step.number.to_string()),
                        ("total", &step.total.to_string()),
                    ],
                ),
                None => t("library.lutris.progress.preparing"),
            }
        };
        let detail = step.as_ref().map(|s| {
            s.description
                .clone()
                .unwrap_or_else(|| s.command.to_string())
        });
        let log_file = run.log_file.display().to_string();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(Spinner::new().small())
                    .child(div().text_sm().font_medium().min_w_0().child(headline)),
            )
            .when_some(detail.filter(|_| !rolling_back), |d, detail| {
                d.child(muted(detail.into(), cx))
            })
            .when_some(download, |d, dl| {
                let percent = dl
                    .total
                    .filter(|t| *t > 0)
                    .map(|t| (dl.done as f32 / t as f32 * 100.).min(100.));
                let amount = match dl.total {
                    Some(total) => t_args(
                        "library.lutris.progress.download_of",
                        &[
                            ("file", &dl.file_id),
                            ("done", &format_bytes(dl.done)),
                            ("total", &format_bytes(total)),
                        ],
                    ),
                    None => t_args(
                        "library.lutris.progress.download",
                        &[("file", &dl.file_id), ("done", &format_bytes(dl.done))],
                    ),
                };
                d.child(
                    v_flex()
                        .gap_1()
                        .child(
                            Progress::new("lutris-download")
                                .value(percent.unwrap_or(0.))
                                .loading(percent.is_none()),
                        )
                        .child(muted(amount, cx)),
                )
            })
            .children(self.render_prompt(cx))
            .child(
                h_flex().child(
                    Button::new("lutris-details")
                        .ghost()
                        .small()
                        .icon(IconName::ScrollText)
                        .label(if self.show_details {
                            t("library.lutris.progress.hide_details")
                        } else {
                            t("library.lutris.progress.show_details")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_details = !this.show_details;
                            cx.notify();
                        })),
                ),
            )
            .when(self.show_details, |d| {
                d.child(mono_block("lutris-log", log, cx)).child(muted(
                    t_args("library.lutris.progress.log_file", &[("path", &log_file)]),
                    cx,
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> AnyElement {
        let title = self
            .script()
            .map(|s| s.info.name.clone())
            .unwrap_or_default();
        let complete = self.done.as_ref().and_then(|d| d.1.clone());
        v_flex()
            .gap_2()
            .items_center()
            .py_4()
            .child(
                Icon::new(IconName::CircleCheck)
                    .large()
                    .text_color(cx.theme().success),
            )
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t_args("library.lutris.done.title", &[("title", &title)])),
            )
            .when_some(complete, |d, text| d.child(div().text_sm().child(text)))
            .into_any_element()
    }

    pub(super) fn render_failed(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(failure) = &self.failure else {
            return div().into_any_element();
        };
        let alert = if failure.cancelled {
            Alert::info("lutris-failed", failure.message.clone())
                .title(t("library.lutris.failed.cancelled_title"))
        } else if failure.unfinished.is_some() {
            Alert::warning("lutris-failed", failure.message.clone())
                .title(t("library.lutris.failed.unfinished_title"))
        } else {
            Alert::error("lutris-failed", failure.message.clone())
                .title(t("library.lutris.failed.title"))
        };
        let log = self
            .running
            .as_ref()
            .map(|r| r.log_file.display().to_string());
        v_flex()
            .gap_3()
            .child(alert)
            .when(failure.unfinished.is_some(), |d| {
                d.child(
                    h_flex().child(
                        Button::new("lutris-choose-program")
                            .primary()
                            .icon(IconName::FolderOpen)
                            .label(t("library.lutris.failed.choose_program"))
                            .loading(self.finishing)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_program(window, cx)),
                            ),
                    ),
                )
            })
            .when(failure.store.is_some(), |d| {
                d.child(
                    h_flex().child(
                        Button::new("lutris-go-accounts")
                            .icon(IconName::LogIn)
                            .label(t("library.lutris.native.open_accounts"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                navigate(Route::Stores, cx);
                            }),
                    ),
                )
            })
            .when_some(log, |d, log| {
                d.child(muted(
                    t_args("library.lutris.progress.log_file", &[("path", &log)]),
                    cx,
                ))
            })
            .into_any_element()
    }
}
