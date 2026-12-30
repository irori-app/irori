//! Linux-only, managed diagnostic. System and Flatpak installs are never modified.
use gpui_kit::component::{Sizable as _, button::Button};
fn pill_btn(id: &'static str, label: gpui_kit::SharedString) -> Button {
    Button::new(id).small().rounded_full().label(label)
}
use gpui_kit::component::{button::ButtonVariants as _, h_flex, switch::Switch, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, Window, div};
use irori_runtime::next_hud::{self, Action, State};
use irori_ui::{
    components::{SectionCard, label_with_tooltip},
    i18n::{t, t_args},
    models,
};

pub struct Panel {
    state: State,
    pub profile: Option<irori_settings_schema::MangoHudProfile>,
    busy: bool,
    cube: Option<std::sync::mpsc::Sender<next_hud::CubeCommand>>,
    message: Option<String>,
    confirm: bool,
    compact: bool,
    expanded: bool,
}
impl Panel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            state: State::default(),
            profile: None,
            busy: false,
            cube: None,
            message: None,
            confirm: false,
            compact: false,
            expanded: false,
        };
        this.start(Action::Inspect, cx);
        this
    }
    pub fn compact(cx: &mut Context<Self>) -> Self {
        Self {
            compact: true,
            ..Self::new(cx)
        }
    }
    fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if matches!(action, Action::Remove) && !self.confirm {
            self.confirm = true;
            cx.notify();
            return;
        }
        self.confirm = false;
        self.busy = true;
        self.message = None;
        let profile = if matches!(action, Action::Test) {
            let app = &models(cx).settings.read(cx).app;
            let cap = if app.game.enable_dxvk_fps_limit {
                irori_runtime::frame_limit::parse_fps(&app.game.dxvk_fps_cap)
            } else {
                None
            };
            let p = self.profile.as_ref().unwrap_or(&app.hud.mangohud);
            Some((
                next_hud::config_with_theme(
                    p,
                    self.profile.as_ref().map_or(cap, |p| p.fps_limit),
                    app.hud.cached_theme_colors.as_ref(),
                ),
                p.toggle_hud.clone(),
            ))
        } else {
            None
        };
        let updates = profile.map(|(config, shortcut)| {
            let (tx, rx) = std::sync::mpsc::channel();
            if tx
                .send(next_hud::CubeCommand::Profile(config.clone(), shortcut))
                .is_err()
            {
                tracing::warn!("Next test shortcut unavailable");
            }
            self.cube = Some(tx);
            (config, rx)
        });
        let task = irori_ui::run(cx, async move {
            if let Some((config, rx)) = updates {
                next_hud::live_test(config, rx).await.map(|()| None)
            } else {
                next_hud::run(action, None).await.map(Some)
            }
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            weak.update(cx, |this, cx| {
                this.busy = false;
                this.cube = None;
                match result {
                    Ok(Some(s)) => this.state = s,
                    Ok(None) => {}
                    Err(e) => this.message = Some(format!("{e:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
impl gpui_kit::Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.state;
        let current = s.current.as_ref();
        let newer = s.available.is_some() && s.available != s.current;
        let button = |id: &'static str, key: gpui_kit::SharedString, action| {
            pill_btn(id, key)
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| this.start(action, cx)))
        };
        let mut body = v_flex().gap_2().p_3().child(label_with_tooltip(
            t("manage.next.pacing"),
            Some(("next-pacing".into(), t("manage.next.pacing_help"))),
            cx,
        ));
        if let Some(v) = current {
            body = body.child(format!("Irori · {} · x86_64 + x86", v.tag));
        }
        if let Some(v) = s.available.as_ref().filter(|_| newer) {
            body = body.child(format!("GitHub · {}", v.tag));
        }
        if s.checked != 0
            && let Some(time) = chrono::DateTime::from_timestamp(s.checked as i64, 0)
        {
            body = body.child(
                div().text_xs().child(t_args(
                    "manage.next.checked",
                    &[(
                        "when",
                        &time
                            .with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string(),
                    )],
                )),
            );
        }
        if self.cube.is_some() {
            body = body.child(
                pill_btn("next-stop", t("settings.hud.preview.close_vulkan"))
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cube = None;
                        cx.notify();
                    })),
            );
        } else if self.busy {
            body = body.child(gpui_kit::component::spinner::Spinner::new());
        } else if self.confirm {
            body =
                body.child(
                    h_flex()
                        .gap_2()
                        .child(button(
                            "next-remove-confirm",
                            t("manage.emulators.remove"),
                            Action::Remove,
                        ))
                        .child(pill_btn("next-cancel", t("manage.wine.cancel")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.confirm = false;
                                cx.notify();
                            }),
                        )),
                );
        } else {
            body =
                body.child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child(t("manage.next.auto")))
                        .child(Switch::new("next-auto").checked(s.automatic).on_change(
                            cx.listener(|this, on: &bool, _, cx| {
                                if this.state.current.is_none() {
                                    this.state.automatic = *on;
                                    cx.notify();
                                } else {
                                    this.start(Action::Automatic(*on), cx);
                                }
                            }),
                        )),
                );
            let key = if current.is_none() {
                t("manage.wine.install")
            } else if newer {
                t("manage.wine.update")
            } else {
                t("manage.next.reinstall")
            };
            let mut actions = h_flex()
                .gap_1()
                .flex_wrap()
                .child(button("next-install", key, Action::Install(s.automatic)))
                .child(button(
                    "next-check",
                    t("manage.updates.check_now"),
                    Action::Check,
                ))
                .child(
                    pill_btn("next-notes", t("manage.updates.release_notes"))
                        .ghost()
                        .on_click(|_, _, cx| {
                            cx.open_url("https://github.com/flightlessmango/MangoHud/releases")
                        }),
                );
            if current.is_some() {
                actions = actions.child(button("next-cube", t("manage.next.test"), Action::Test));
                if s.previous.is_some() {
                    actions = actions.child(button(
                        "next-back",
                        t("manage.romm.removed.restore"),
                        Action::Rollback,
                    ));
                }
                actions = actions.child(button(
                    "next-remove",
                    t("manage.wine.remove"),
                    Action::Remove,
                ));
            }
            body = body.child(actions);
        }
        if let Some(msg) = &self.message {
            body = body.child(div().text_xs().child(msg.clone()));
        }
        if !self.compact {
            return SectionCard::new()
                .title("MangoHud Next · Beta".into())
                .row(body.into_any_element())
                .into_any_element();
        }
        let mut summary = h_flex().w_full().items_center().gap_2().justify_between();
        if self.busy {
            summary = summary.child("…");
        } else if let Some(v) = current {
            let c = irori_ui::theme::UiColors::of(cx);
            summary = summary.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(c.muted)
                    .child(div().rounded_full().size_2().bg(c.success))
                    .child(format!(
                        "{} · {}",
                        t("manage.emulators.tag.installed"),
                        v.tag
                    )),
            );
        } else if !self.expanded {
            summary = summary.child(button(
                "next-quick-install",
                t("manage.wine.install"),
                Action::Install(s.automatic),
            ));
        }
        let toggle = Button::new("next-details")
            .small()
            .ghost()
            .icon(if self.expanded {
                gpui_kit::assets::IconName::X
            } else {
                gpui_kit::assets::IconName::Settings
            })
            .accessibility_label("MangoHud Next")
            .on_click(cx.listener(|this, _, _, cx| {
                this.expanded = !this.expanded;
                this.confirm = false;
                cx.notify();
            }));
        let mut result = v_flex().gap_1().child(summary.child(toggle));
        if self.expanded {
            result = result.child(body);
        } else if let Some(msg) = &self.message {
            result = result.child(div().text_xs().child(msg.clone()));
        }
        result.into_any_element()
    }
}
