//! Local setup and controller discovery. View edits are staged until the user
//! links a layout. A check never replaces the binding on a failed request.
use super::*;
use irori_services::universal::Choices;

#[derive(Default)]
pub(super) struct Setup {
    pub(super) local: Local,
    pub(super) choices: Option<Choices>,
    pub(super) target: Option<String>,
    pub(super) output: Option<String>,
    pub(super) loading: bool,
    pub(super) failed: bool,
    generation: u64,
}

impl Setup {
    pub(super) fn reset(&mut self) {
        self.target = None;
        self.output = None;
    }
    fn saved(&self, layout: &Layout) -> Option<&service::Link> {
        self.local.matching(layout)
    }
    pub(super) fn output(&self, layout: &Layout) -> &str {
        self.output
            .as_deref()
            .or_else(|| self.saved(layout).map(|l| l.output.as_str()))
            .unwrap_or_default()
    }
    pub(super) fn target(&self, layout: &Layout) -> &str {
        self.target
            .as_deref()
            .or_else(|| self.saved(layout).map(|l| l.target.as_str()))
            .or_else(|| {
                self.choices
                    .as_ref()
                    .and_then(|devices| match devices.targets.as_slice() {
                        [(id, _)] => Some(id.as_str()),
                        _ => None,
                    })
            })
            .unwrap_or_default()
    }
    pub(super) fn dirty(&self, layout: &Layout) -> bool {
        self.saved(layout).is_none_or(|saved| {
            self.output(layout) != saved.output || self.target(layout) != saved.target
        })
    }
    pub(super) fn target_names(&self) -> Vec<(String, SharedString)> {
        let Some(choices) = &self.choices else {
            return vec![];
        };
        choices
            .targets
            .iter()
            .map(|(id, label)| {
                let shown = if label.is_empty() {
                    id.to_owned()
                } else if choices
                    .targets
                    .iter()
                    .any(|(other, name)| other != id && name == label)
                {
                    format!("{label} · {id}")
                } else {
                    label.clone()
                };
                (id.clone(), shown.into())
            })
            .collect()
    }
}

pub(super) enum LocalAction {
    Beta(bool),
    Link(Layout),
    Check(Layout),
    Unlink(String),
}

impl ButtonMapPanel {
    pub(in crate::controller_map) fn discover(&mut self, cx: &mut Context<Self>) {
        if backend(cx)
            .settings
            .app()
            .controller
            .universal
            .resolve("")
            .is_none()
        {
            return;
        }
        let state = &mut self.universal;
        if state.busy {
            return;
        }
        state.message = None;
        state.recent = None;
        state.setup.generation += 1;
        let generation = state.setup.generation;
        state.setup.loading = true;
        let task = irori_ui::run(cx, async {
            let local = service::local()?;
            let scan = cfg!(target_os = "linux") || (cfg!(target_os = "macos") && local.beta);
            let choices = if scan {
                Some(service::choices().await)
            } else {
                None
            };
            Ok((local, choices))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let state = &mut this.universal;
                if state.setup.generation != generation {
                    return;
                }
                state.setup.loading = false;
                state.setup.failed = !matches!(&result, Ok((_, None | Some(Ok(_)))));
                match result {
                    Ok((local, choices)) => {
                        state.setup.local = local;
                        match choices.transpose() {
                            Ok(list) => state.setup.choices = list,
                            Err(err) => {
                                tracing::debug!("controller discovery: {err:#}");
                                state.setup.choices = None;
                                state.error("settings.controller_map.universal.discovery");
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!("controller associations: {err:#}");
                        state.error("settings.controller_map.universal.invalid");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn local_change(&mut self, action: LocalAction, cx: &mut Context<Self>) {
        let state = &mut self.universal;
        if state.busy || state.setup.loading {
            return;
        }
        let checking = matches!(action, LocalAction::Check(_));
        let disable = matches!(action, LocalAction::Beta(false));
        let scan = matches!(action, LocalAction::Beta(true));
        let task = match action {
            LocalAction::Beta(value) => irori_ui::run(cx, async move { service::opt_in(value) }),
            LocalAction::Unlink(id) => irori_ui::run(cx, async move { service::unlink(&id) }),
            LocalAction::Check(layout) => irori_ui::run(cx, async move {
                service::check(&layout).await?;
                service::local()
            }),
            LocalAction::Link(layout) => {
                let target = state.entered_target(&layout, cx);
                let output = state.setup.output(&layout).to_owned();
                irori_ui::run(
                    cx,
                    async move { service::link(layout, target, output).await },
                )
            }
        };
        state.message = None;
        state.recent = None;
        state.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let state = &mut this.universal;
                state.busy = false;
                state.setup.failed = result.is_err();
                match result {
                    Ok(local) => {
                        state.setup.local = local;
                        state.setup.reset();
                        if disable {
                            state.setup.choices = None;
                            update_universal_prefs(cx, |p| p.mode = "native".into());
                        } else if scan {
                            this.discover(cx)
                        } else if checking {
                            state.message =
                                Some((t("settings.controller_map.universal.verified"), false));
                        }
                    }
                    Err(err) => {
                        tracing::warn!("controller association: {err:#}");
                        state.error("settings.controller_map.universal.unavailable");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::controller_prefs::universal::SWAP;

    #[test]
    fn one_target_is_suggested_but_never_linked_implicitly() {
        let layout = Preferences::default().resolve(SWAP).unwrap();
        let mut setup = Setup {
            choices: Some(Choices {
                targets: vec![("pad-1".into(), "Pro".into())],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(setup.target(&layout), "pad-1");
        assert!(setup.local.links.is_empty());
        setup
            .choices
            .as_mut()
            .unwrap()
            .targets
            .push(("pad-2".into(), "Pro".into()));
        assert_eq!(setup.target(&layout), "");
        let rows = setup.target_names();
        assert_ne!(rows[0].1, rows[1].1);
    }

    #[test]
    fn saved_target_survives_disconnect_and_unsaved_edits() {
        let layout = Preferences::default().resolve(SWAP).unwrap();
        let mut setup = Setup {
            choices: Some(Choices {
                targets: vec![("other".into(), "Controller".into())],
                ..Default::default()
            }),
            ..Default::default()
        };
        setup.local.beta = true;
        setup.local.links.insert(
            layout.id.clone(),
            service::Link {
                layout: layout.clone(),
                target: "saved".into(),
                output: "xb360".into(),
            },
        );
        assert_eq!(setup.target(&layout), "saved");
        assert!(!setup.dirty(&layout));
        setup.output = Some(String::new());
        assert!(setup.dirty(&layout));
        setup.target = Some("other".into());
        setup.reset();
        assert_eq!(setup.output(&layout), "xb360");
        assert_eq!(setup.target(&layout), "saved");
        assert!(!setup.dirty(&layout));
    }
}
