use super::*;
use gpui_kit::AnyElement;
use irori_services::games::SnapshotFailure;

fn toggle_item(items: &mut Vec<String>, code: String) {
    if let Some(i) = items.iter().position(|s| *s == code) {
        items.remove(i);
        return;
    }
    if let Some((key, _)) = code.split_once('=') {
        items.retain(|s| {
            s.split_once('=')
                .is_none_or(|(k, _)| !k.eq_ignore_ascii_case(key))
        });
    }
    items.push(code);
}

impl WinetricksPanel {
    pub(super) fn filter_history(&mut self) {
        if let Catalog::Ready(verbs) = &self.catalog {
            self.installed.retain(|item| {
                !item.contains('=')
                    && !verbs.iter().any(|verb| {
                        verb.category == VerbCategory::Settings
                            && verb.name.eq_ignore_ascii_case(item)
                    })
            });
        }
    }

    fn plan(&self, prefix: PathBuf, verbs: Vec<String>, profile: Option<String>) -> ComponentPlan {
        let settings = match &self.catalog {
            Catalog::Ready(catalog) => catalog
                .iter()
                .filter(|v| {
                    v.category == VerbCategory::Settings
                        && verbs.iter().any(|code| code.eq_ignore_ascii_case(&v.name))
                })
                .map(|v| v.name.clone())
                .collect(),
            _ => Vec::new(),
        };
        ComponentPlan {
            prefix,
            verbs,
            profile,
            settings,
        }
    }

    pub fn profile_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let profile = self.target_profile(cx);
        let missing = missing_verbs(&profile.verbs, &self.installed);
        let done = profile.verbs.len() - missing.len();
        let c = UiColors::of(cx);
        let total = profile.verbs.len();
        let mut bar = h_flex().gap_1();
        for i in 0..total.min(32) {
            bar = bar.child(div().h_1().flex_1().rounded_full().bg(
                if i * total < done * total.min(32) {
                    c.success
                } else {
                    c.hairline
                },
            ));
        }
        group_panel(cx)
            .rounded_xl()
            .gap_3()
            .p_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(IconName::Layers).small())
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("settings.field.prefix_profile.label")),
                    ),
            )
            .child(self.picker.clone())
            .when(self.path.is_some(), |v| {
                v.child(muted(format!("{} · {done} / {total}", profile.name), cx))
                    .child(bar)
            })
            .child(
                Button::new("winetricks-apply-profile")
                    .debug_selector(|| "winetricks-apply-profile".into())
                    .primary()
                    .rounded_full()
                    .w_full()
                    .icon(IconName::Sparkles)
                    .tooltip(if missing.is_empty() {
                        t_args(
                            "settings.winetricks.profile_applied_chip",
                            &[("profile", &profile.name)],
                        )
                    } else {
                        t_args(
                            "settings.winetricks.apply_profile_chip",
                            &[
                                ("profile", &profile.name),
                                ("missing", &missing.len().to_string()),
                            ],
                        )
                    })
                    .label(t(if missing.is_empty() {
                        "settings.winetricks.installed"
                    } else {
                        "settings.compat.review"
                    }))
                    .loading(self.applying_profile)
                    .disabled(self.busy(cx) || missing.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(prefix) = this.path.clone() {
                            this.review =
                                Some(this.plan(prefix, missing.clone(), Some(profile.id.clone())));
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }

    pub(super) fn install(&mut self, verb: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy(cx) {
            return;
        }
        if self.selecting {
            toggle_item(&mut self.selected, verb);
            cx.notify();
            return;
        }
        if let Some(prefix) = self.path.clone() {
            self.execute(self.plan(prefix, vec![verb], None), false, w, cx);
        }
    }

    fn execute(&mut self, plan: ComponentPlan, skip: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.installing.is_some() || self.applying_profile {
            return;
        }
        self.review = None;
        self.recovery = None;
        self.applying_profile = plan.profile.is_some();
        self.installing = plan.verbs.first().cloned();
        let b = backend(cx);
        let id = self.id.clone();
        let work = plan.clone();
        let task = irori_ui::run(
            cx,
            async move { b.install_components(&id, &work, skip).await },
        );
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, w, cx| {
                this.applying_profile = false;
                this.installing = None;
                let profile = plan.profile.as_ref().map(|id| {
                    resolve_profile(id, &backend(cx).settings.app().prefix_profiles).name
                });
                match result {
                    Ok(items) => {
                        this.selected.clear();
                        this.selecting = false;
                        let failures: Vec<_> = items.iter().filter(|v| v.error.is_some()).collect();
                        if failures.is_empty() {
                            w.push_notification(
                                Notification::success(if let Some(name) = profile {
                                    t_args(
                                        "settings.winetricks.profile_applied_notice",
                                        &[("profile", &name)],
                                    )
                                } else {
                                    t_args(
                                        "settings.winetricks.verb_installed",
                                        &[("verb", &plan.verbs.join(", "))],
                                    )
                                }),
                                cx,
                            );
                        } else {
                            let mut retry = plan;
                            retry.verbs = failures.iter().map(|v| v.verb.clone()).collect();
                            let report = failures
                                .iter()
                                .map(|v| {
                                    format!(
                                        "{} · {}",
                                        v.verb,
                                        v.error.as_deref().unwrap_or_default()
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            let label = if let Some(name) = profile {
                                t_args(
                                    "settings.winetricks.profile_partial_notice",
                                    &[("profile", &name), ("failed", &retry.verbs.join(", "))],
                                )
                            } else {
                                t_args(
                                    "settings.winetricks.install_failed",
                                    &[("verb", &retry.verbs.join(", "))],
                                )
                            };
                            this.recovery = Some((retry, false, format!("{label}\n{report}")));
                        }
                    }
                    Err(e) => {
                        let report = if let Some(name) = profile {
                            format!(
                                "{} · {e:#}",
                                t_args("settings.winetricks.profile_failed", &[("profile", &name)])
                            )
                        } else {
                            format!("{e:#}")
                        };
                        this.recovery = Some((plan, e.is::<SnapshotFailure>(), report));
                    }
                }
                this.load_installed(w, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn feedback(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(issue) = &self.issue {
            return Some(
                group_panel(cx)
                    .p_3()
                    .gap_2()
                    .child(issue.clone())
                    .child(
                        Button::new("reload-prefix")
                            .small()
                            .outline()
                            .label(t("settings.common.try_again"))
                            .on_click(cx.listener(|this, _, w, cx| this.load_installed(w, cx))),
                    )
                    .into_any_element(),
            );
        }
        let cancel = Button::new("cancel-components")
            .ghost()
            .label(t("settings.common.cancel"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.review = None;
                this.recovery = None;
                cx.notify();
            }));
        if let Some((plan, backup, error)) = &self.recovery {
            let retry = plan.clone();
            let skip = plan.clone();
            return Some(
                group_panel(cx)
                    .p_3()
                    .gap_2()
                    .child(t(if *backup {
                        "settings.compat.backup_failed"
                    } else {
                        "settings.compat.failed"
                    }))
                    .child(muted(error.clone(), cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(cancel)
                            .when(*backup, |row| {
                                row.child(
                                    Button::new("skip-snapshot")
                                        .outline()
                                        .label(t("settings.compat.skip"))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.execute(skip.clone(), true, w, cx)
                                        })),
                                )
                            })
                            .child(
                                Button::new("retry-components")
                                    .primary()
                                    .label(t("settings.common.try_again"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.execute(retry.clone(), false, w, cx)
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        if let Some(plan) = &self.review {
            let work = plan.clone();
            let backup = backend(cx)
                .settings
                .app()
                .backups
                .prefix_snapshots_before_tools;
            return Some(
                group_panel(cx)
                    .p_3()
                    .gap_2()
                    .child(div().font_semibold().child(format!(
                        "{} · {}",
                        t("settings.compat.review"),
                        plan.verbs.len()
                    )))
                    .child(muted(plan.prefix.display().to_string(), cx))
                    .child(plan.verbs.join(", "))
                    .child(muted(
                        t(if backup {
                            "settings.compat.protected"
                        } else {
                            "settings.compat.unprotected"
                        }),
                        cx,
                    ))
                    .child(
                        h_flex().gap_2().flex_wrap().child(cancel).child(
                            Button::new("confirm-components")
                                .primary()
                                .label(t("settings.compat.apply"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.execute(work.clone(), false, w, cx)
                                })),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if self.selecting && !self.selected.is_empty() {
            return Some(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("review-components")
                            .primary()
                            .label(format!(
                                "{} · {}",
                                t("settings.compat.review"),
                                self.selected.len()
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(prefix) = this.path.clone() {
                                    this.review =
                                        Some(this.plan(prefix, this.selected.clone(), None));
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().flex_1().text_sm().child(self.selected.join(", ")))
                    .into_any_element(),
            );
        }
        None
    }
}

#[test]
fn winetricks_replace_conflicting_settings_only() {
    let mut items = vec!["corefonts".into(), "renderer=gdi".into()];
    toggle_item(&mut items, "renderer=vulkan".into());
    assert_eq!(items, ["corefonts", "renderer=vulkan"]);
    toggle_item(&mut items, "corefonts".into());
    assert_eq!(items, ["renderer=vulkan"]);
}
