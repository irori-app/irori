use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::util::format_bytes;
use irori_scripts::{Consent, ProgramKind, WineMatch};
use irori_services_prefixes::scripts::autosetup_store_name;
use irori_ui::components::PillTone;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, navigate};

use crate::dialogs::{CapsuleBtnExt as _, ghost_btn, muted_xs, outline_btn, primary_btn};

use super::render::{banner, hero, mono_block, sec};
use super::{LutrisDialog, Pending};

fn consent_check(
    id: impl Into<ElementId>,
    label: SharedString,
    checked: bool,
    cx: &mut Context<LutrisDialog>,
    on_toggle: impl Fn(&mut LutrisDialog, bool) + 'static,
) -> AnyElement {
    Checkbox::new(id)
        .label(label)
        .checked(checked)
        .on_click(cx.listener(move |t, v: &bool, _, cx| {
            on_toggle(t, *v);
            cx.notify();
        }))
        .into_any_element()
}

fn shell_lines(plan: &Consent) -> Vec<String> {
    plan.shell_commands
        .iter()
        .flat_map(|c| {
            let step = t_args(
                "library.lutris.consent.shell_step",
                &[("step", &c.step.to_string())],
            );
            let mut l = vec![format!("# {step}")];
            l.extend(c.command.lines().map(str::to_string));
            if c.resolved != c.command {
                l.push(format!("# {}", t("library.lutris.consent.shell_resolved")));
                l.extend(c.resolved.lines().map(str::to_string));
            }
            l
        })
        .collect()
}

fn consent_mono_items(plan: &Consent) -> [(&'static str, SharedString, Vec<String>); 6] {
    let fmt_cmd = |p: &str, a: &str| format!("{p} {a}").trim_end().to_string();
    let game = plan
        .game
        .iter()
        .map(|g| fmt_cmd(&g.program, &g.args))
        .collect();
    let env = plan
        .env
        .iter()
        .map(|e| match e.step {
            Some(s) => format!("{s}. {}={}", e.key, e.value),
            None => format!("{}={}", e.key, e.value),
        })
        .collect();
    let dll = plan
        .dll_overrides
        .iter()
        .map(|o| format!("{}={}", o.dll, o.mode))
        .collect();
    let progs = plan
        .programs
        .iter()
        .map(|p| {
            let kind = match p.kind {
                ProgramKind::Native => t("library.lutris.consent.kind_program"),
                ProgramKind::Wine => "Wine".into(),
                ProgramKind::Dosbox => "DOSBox".into(),
            };
            format!("{}. [{kind}] {}", p.step, fmt_cmd(&p.program, &p.args))
        })
        .collect();
    let reg = plan
        .registry
        .iter()
        .map(|r| format!("{}\\{} = {} ({})", r.path, r.key, r.value, r.kind.name()))
        .collect();
    let tricks = (!plan.winetricks.is_empty())
        .then(|| {
            plan.winetricks
                .iter()
                .flat_map(|w| w.verbs.clone())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .into_iter()
        .collect();
    [
        ("lutris-game", t("library.lutris.consent.game"), game),
        ("lutris-env", t("library.lutris.consent.env"), env),
        (
            "lutris-dll-overrides",
            t("library.lutris.consent.dll_overrides"),
            dll,
        ),
        (
            "lutris-programs",
            t("library.lutris.consent.programs"),
            progs,
        ),
        ("lutris-registry", t("library.lutris.consent.registry"), reg),
        (
            "lutris-winetricks",
            t("library.lutris.consent.winetricks"),
            tricks,
        ),
    ]
}

impl LutrisDialog {
    fn render_wine_line(&self, cx: &App) -> Option<AnyElement> {
        let pick = self.s.wine.as_ref()?;
        let msg = match &pick.matched {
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
        Some(muted_xs(msg, cx).into_any_element())
    }

    pub(super) fn render_consent(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(plan) = &self.s.consent else {
            return div().into_any_element();
        };
        let mut sections: Vec<AnyElement> = vec![
            div()
                .text_sm()
                .child(t("library.lutris.consent.intro"))
                .into_any_element(),
        ];
        if plan.needs_shell_ack() {
            let warn = banner(
                "lutris-shell-warning",
                IconName::TriangleAlert,
                PillTone::Warning,
                t("library.lutris.consent.shell_warning"),
                cx,
            );
            let ack = consent_check(
                "lutris-shell-ack",
                t("library.lutris.consent.shell_ack"),
                self.s.checks.shell_acknowledged,
                cx,
                |t, v| t.s.checks.shell_acknowledged = v,
            );
            sections.push(sec(
                t("library.lutris.consent.shell"),
                None,
                true,
                true,
                vec![warn, mono_block("lutris-shell", shell_lines(plan), cx), ack],
            ));
        }
        if cfg!(target_os = "linux") {
            let sb = self.s.checks.sandbox;
            let net = consent_check(
                "lutris-sandbox-network",
                t("library.lutris.consent.sandbox_network"),
                sb.no_network,
                cx,
                |t, v| t.s.checks.sandbox.no_network = v,
            );
            let home = consent_check(
                "lutris-sandbox-home",
                t("library.lutris.consent.sandbox_home"),
                sb.no_home,
                cx,
                |t, v| t.s.checks.sandbox.no_home = v,
            );
            sections.push(sec(
                t("library.lutris.consent.sandbox"),
                Some(t("library.lutris.consent.sandbox_hint")),
                false,
                true,
                vec![net, home],
            ));
        }
        if !plan.downloads.is_empty() {
            let total: u64 = plan.downloads.iter().filter_map(|d| d.size).sum();
            let mut hosts: Vec<String> = plan.downloads.iter().map(|d| d.host.clone()).collect();
            hosts.sort();
            hosts.dedup();
            let body = t_args(
                "library.lutris.consent.downloads_body",
                &[
                    ("count", &plan.downloads.len().to_string()),
                    ("hosts", &hosts.join(", ")),
                    ("size", &format_bytes(total)),
                ],
            );
            sections.push(sec(
                t("library.lutris.consent.downloads"),
                None,
                false,
                true,
                vec![muted_xs(body, cx).into_any_element()],
            ));
        }
        if !plan.outside_writes.is_empty() {
            let rows = plan
                .outside_writes
                .iter()
                .enumerate()
                .map(|(ix, w)| {
                    let label = t_args(
                        "library.lutris.consent.write",
                        &[("path", &w.path), ("command", &w.command)],
                    );
                    if w.resolved.is_some() {
                        consent_check(
                            ("lutris-write", ix),
                            label,
                            self.s.checks.outside.get(ix).copied().unwrap_or(false),
                            cx,
                            move |t, v| {
                                if let Some(b) = t.s.checks.outside.get_mut(ix) {
                                    *b = v;
                                }
                            },
                        )
                    } else {
                        v_flex()
                            .child(div().text_sm().min_w_0().child(label))
                            .child(muted_xs(t("library.lutris.consent.write_later"), cx))
                            .into_any_element()
                    }
                })
                .collect();
            sections.push(sec(
                t("library.lutris.consent.writes"),
                Some(t("library.lutris.consent.writes_hint")),
                false,
                true,
                rows,
            ));
        }
        for (id, title, lines) in consent_mono_items(plan) {
            if !lines.is_empty() {
                sections.push(sec(
                    title,
                    None,
                    false,
                    true,
                    vec![mono_block(id, lines, cx)],
                ));
            }
        }
        if let Some(a) = plan.autosetups.first() {
            sections.push(banner(
                "lutris-autosetup",
                IconName::TriangleAlert,
                PillTone::Warning,
                t_args(
                    "library.lutris.failed.store",
                    &[("store", autosetup_store_name(a.store))],
                ),
                cx,
            ));
        }
        sections.extend(self.render_wine_line(cx));
        v_flex()
            .id("lutris-consent")
            .max_h(rems(30.))
            .overflow_y_scroll()
            .gap_3()
            .children(sections)
            .into_any_element()
    }

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut extras: Vec<AnyElement> = Vec::new();
        let (title, menu_selected) = match self.s.pending.as_ref()? {
            Pending::Menu {
                request, selected, ..
            } => {
                extras.push(
                    RadioGroup::vertical("lutris-menu")
                        .children(request.options.iter().map(|o| o.label.clone()))
                        .selected_index(*selected)
                        .on_change(cx.listener(|t, ix: &usize, _, cx| {
                            if let Some(Pending::Menu { selected, .. }) = &mut t.s.pending {
                                *selected = Some(*ix);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                let title = request
                    .description
                    .clone()
                    .map(SharedString::from)
                    .unwrap_or_else(|| t("library.lutris.prompt.menu"));
                (title, Some(*selected))
            }
            Pending::File { request, .. } => {
                if let Some(name) = &request.filename {
                    extras.push(
                        muted_xs(
                            t_args("library.lutris.prompt.expected", &[("name", name)]),
                            cx,
                        )
                        .into_any_element(),
                    );
                }
                let title = request
                    .prompt
                    .clone()
                    .map(SharedString::from)
                    .unwrap_or_else(|| {
                        t_args("library.lutris.prompt.file", &[("file", &request.file_id)])
                    });
                (title, None)
            }
            Pending::Disc { request, retry, .. } => {
                extras.push(
                    muted_xs(
                        t_args(
                            "library.lutris.prompt.disc_needs",
                            &[("file", &request.requires)],
                        ),
                        cx,
                    )
                    .into_any_element(),
                );
                if *retry {
                    extras.push(banner(
                        "lutris-disc-retry",
                        IconName::TriangleAlert,
                        PillTone::Warning,
                        t_args(
                            "library.lutris.prompt.disc_retry",
                            &[("file", &request.requires)],
                        ),
                        cx,
                    ));
                }
                let title = request
                    .message
                    .clone()
                    .map(SharedString::from)
                    .unwrap_or_else(|| t("library.lutris.prompt.disc"));
                (title, None)
            }
        };
        let action: AnyElement = match menu_selected {
            Some(sel) => primary_btn(
                "lutris-menu-continue",
                t("library.lutris.prompt.continue"),
                cx.listener(|t, _, _, cx| t.answer_menu(cx)),
            )
            .with_disabled(sel.is_none())
            .into_any_element(),
            None => primary_btn(
                "lutris-prompt-choose",
                t("library.lutris.prompt.choose"),
                cx.listener(|t, _, w, cx| t.answer_path(w, cx)),
            )
            .with_icon(IconName::FolderOpen)
            .into_any_element(),
        };
        let theme = cx.theme();
        Some(
            v_flex()
                .gap_2()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.ring)
                .child(div().text_sm().font_medium().child(title))
                .children(extras)
                .child(h_flex().justify_end().child(action))
                .into_any_element(),
        )
    }

    pub(super) fn render_progress(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = &self.s.running else {
            return div().into_any_element();
        };
        let (rolling_back, step, download, log) = {
            let p = run.progress.lock();
            let log = if self.s.show_details {
                p.log.iter().cloned().collect()
            } else {
                Vec::new()
            };
            (p.rolling_back, p.step.clone(), p.download.clone(), log)
        };
        let headline = if rolling_back {
            t("library.lutris.progress.rolling_back")
        } else if self.s.finishing {
            t("library.lutris.progress.adding")
        } else if let Some(s) = &step {
            t_args(
                "library.lutris.progress.step",
                &[
                    ("step", &s.number.to_string()),
                    ("total", &s.total.to_string()),
                ],
            )
        } else {
            t("library.lutris.progress.preparing")
        };
        let detail = step.as_ref().map(|s| {
            s.description
                .clone()
                .unwrap_or_else(|| s.command.to_string())
        });
        let log_file = run.log_file.display().to_string();
        let details_lbl = if self.s.show_details {
            t("library.lutris.progress.hide_details")
        } else {
            t("library.lutris.progress.show_details")
        };
        let details_btn = ghost_btn(
            "lutris-details",
            details_lbl,
            cx.listener(|t, _, _, cx| {
                t.s.show_details = !t.s.show_details;
                cx.notify();
            }),
        )
        .with_icon(IconName::ScrollText);
        let dl_block = download.map(|dl| {
            let pct = dl
                .total
                .filter(|t| *t > 0)
                .map(|t| (dl.done as f32 / t as f32 * 100.).min(100.));
            let amount = match dl.total {
                Some(tot) => t_args(
                    "library.lutris.progress.download_of",
                    &[
                        ("file", &dl.file_id),
                        ("done", &format_bytes(dl.done)),
                        ("total", &format_bytes(tot)),
                    ],
                ),
                None => t_args(
                    "library.lutris.progress.download",
                    &[("file", &dl.file_id), ("done", &format_bytes(dl.done))],
                ),
            };
            v_flex()
                .gap_1()
                .child(
                    Progress::new("lutris-download")
                        .value(pct.unwrap_or(0.))
                        .loading(pct.is_none()),
                )
                .child(muted_xs(amount, cx))
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(Spinner::new().small())
                    .child(div().text_sm().font_medium().min_w_0().child(headline)),
            )
            .when_some(detail.filter(|_| !rolling_back), |d, det| {
                d.child(muted_xs(det.into(), cx))
            })
            .children(dl_block)
            .children(self.render_prompt(cx))
            .child(h_flex().child(details_btn))
            .when(self.s.show_details, |d| {
                d.child(mono_block("lutris-log", log, cx)).child(muted_xs(
                    t_args("library.lutris.progress.log_file", &[("path", &log_file)]),
                    cx,
                ))
            })
            .into_any_element()
    }

    pub(super) fn render_done(&self, _: &mut Context<Self>) -> AnyElement {
        let title = self
            .script()
            .map(|s| s.info.name.clone())
            .unwrap_or_default();
        hero(
            None,
            IconName::CircleCheck,
            PillTone::Success,
            t_args("library.lutris.done.title", &[("title", &title)]),
            self.s
                .done
                .as_ref()
                .and_then(|d| d.1.clone())
                .map(SharedString::from),
        )
        .into_any_element()
    }

    pub(super) fn render_failed(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(failure) = &self.s.failure else {
            return div().into_any_element();
        };
        let (icon, tone, title) = if failure.cancelled {
            (
                IconName::Info,
                PillTone::Info,
                t("library.lutris.failed.cancelled_title"),
            )
        } else if failure.unfinished.is_some() {
            (
                IconName::TriangleAlert,
                PillTone::Warning,
                t("library.lutris.failed.unfinished_title"),
            )
        } else {
            (
                IconName::CircleAlert,
                PillTone::Danger,
                t("library.lutris.failed.title"),
            )
        };
        let mut card = hero(
            Some("lutris-failed"),
            icon,
            tone,
            title,
            Some(failure.message.clone()),
        );
        if failure.unfinished.is_some() {
            card.actions.push(
                primary_btn(
                    "lutris-choose-program",
                    t("library.lutris.failed.choose_program"),
                    cx.listener(|t, _, w, cx| t.choose_program(w, cx)),
                )
                .with_icon(IconName::FolderOpen)
                .with_loading(self.s.finishing)
                .into_any_element(),
            );
        }
        if failure.store.is_some() {
            card.actions.push(
                outline_btn(
                    "lutris-go-accounts",
                    t("library.lutris.native.open_accounts"),
                    |_, w, cx| {
                        w.close_dialog(cx);
                        navigate(Route::Stores, cx);
                    },
                )
                .with_icon(IconName::LogIn)
                .into_any_element(),
            );
        }
        if let Some(log) = self
            .s
            .running
            .as_ref()
            .map(|r| r.log_file.display().to_string())
        {
            let line = muted_xs(
                t_args("library.lutris.progress.log_file", &[("path", &log)]),
                cx,
            );
            card.footer = Some(div().px_4().py_2().child(line).into_any_element());
        }
        card.into_any_element()
    }
}
