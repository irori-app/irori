//! The replay buffer panel of Performance → Replay buffer: whether
//! gpu-screen-recorder is installed (and how to install it), every way to
//! save a clip with the keyboard shortcuts' state (and, where Irori can't
//! listen for keys, the lines that bind `irori --save-clip` and
//! `irori --screenshot` in the user's compositor), and the memory the buffer
//! takes with the settings below it. The recorder's line also says its
//! version, the codecs this GPU encodes and the monitors it can record (from
//! `gpu-screen-recorder --info`), and whether a buffer records right now.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_services::{Recorder, RecorderInfo, ShortcutState};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::widgets::{CAPSULE_RADIUS, muted};

/// Where gpu-screen-recorder is published.
const FLATHUB_URL: &str = "https://flathub.org/apps/com.dec05eba.gpu_screen_recorder";

pub(crate) struct ReplayPanel {
    /// The game whose settings are shown; `None` for the defaults.
    game: Option<GameId>,
    /// `None` until looked for; then the recorder, if any, and what it said
    /// about this system.
    recorder: Option<Option<(Recorder, RecorderInfo)>>,
    /// Whether 1-click user-scope Flatpak install is available on this host.
    can_install_flatpak: Option<bool>,
    /// True while 1-click Flatpak installation of `gpu-screen-recorder` is running.
    installing: bool,
    /// Last 1-click installation failure, if any.
    install_error: Option<SharedString>,
    shortcut: ShortcutState,
    asking: bool,
    /// The binding's lines were just copied.
    copied: bool,
    _subscriptions: Vec<Subscription>,
}

impl ReplayPanel {
    pub(crate) fn new(game: Option<GameId>, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let mut this = Self {
            game,
            recorder: None,
            can_install_flatpak: None,
            installing: false,
            install_error: None,
            shortcut: backend(cx).clip_shortcut(),
            asking: false,
            copied: false,
            _subscriptions: vec![
                cx.observe(&settings, |_, _, cx| cx.notify()),
                // A buffer starts and stops with a session.
                cx.observe(&models(cx).statuses.clone(), |_, _, cx| cx.notify()),
            ],
        };
        this.detect(cx);
        this
    }

    fn detect(&mut self, cx: &mut Context<Self>) {
        self.recorder = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let found = b.replay_recorder_info().await;
            let can_flatpak =
                irori_core::task::spawn_blocking(move || b.can_install_replay_flatpak())
                    .await
                    .unwrap_or(false);
            (found, can_flatpak)
        });
        cx.spawn(async move |this, cx| {
            let (found, can_flatpak) = task.await.unwrap_or((None, false));
            let _ = this.update(cx, |this, cx| {
                this.recorder = Some(found);
                this.can_install_flatpak = Some(can_flatpak);
                cx.notify();
            });
        })
        .detach();
    }

    fn install_recorder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        self.install_error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.install_replay_recorder().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                match result {
                    Ok(()) => {
                        this.install_error = None;
                        window.push_notification(
                            Notification::success(t("settings.replay.installed_notice")),
                            cx,
                        );
                        this.detect(cx);
                    }
                    Err(e) => {
                        let detail: SharedString = format!("{e:#}").into();
                        this.install_error = Some(detail.clone());
                        window.push_notification(
                            Notification::error(detail).title(t("settings.replay.install_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn ask_for_shortcut(&mut self, cx: &mut Context<Self>) {
        self.asking = true;
        cx.notify();
        let b = backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { b.listen_for_clip_shortcut().await });
        cx.spawn(async move |this, cx| {
            let state = task.await.unwrap_or(ShortcutState::Unavailable);
            let _ = this.update(cx, |this, cx| {
                this.shortcut = state;
                this.asking = false;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn set_shortcut(&mut self, state: ShortcutState, cx: &mut Context<Self>) {
        self.shortcut = state;
        cx.notify();
    }

    pub(crate) fn copy_binding(
        &mut self,
        lines: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(lines));
        self.copied = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// The keyboard shortcuts' line: their keys, or how to get them.
    fn render_keyboard(&self, cx: &mut Context<Self>) -> AnyElement {
        let keys = |keys: &Option<String>, named: &str, ready: &str, missing: &str| match keys {
            Some(k) if !k.is_empty() => t_args(named, &[("keys", k)]),
            Some(_) => t(ready),
            None => t(missing),
        };
        match &self.shortcut {
            ShortcutState::Portal { clip, screenshot } => v_flex()
                .gap_1()
                .child(muted(
                    keys(
                        clip,
                        "settings.replay.shortcut_clip_keys",
                        "settings.replay.shortcut_clip_ready",
                        "settings.replay.shortcut_clip_unassigned",
                    ),
                    cx,
                ))
                .child(muted(
                    keys(
                        screenshot,
                        "settings.replay.shortcut_screenshot_keys",
                        "settings.replay.shortcut_screenshot_ready",
                        "settings.replay.shortcut_screenshot_unassigned",
                    ),
                    cx,
                ))
                .child(muted(t("settings.replay.shortcut_portal_change"), cx))
                .into_any_element(),
            ShortcutState::Grabbed { clip, screenshot } => muted(
                t_args(
                    "settings.replay.shortcut_grabbed",
                    &[("clip", clip), ("screenshot", screenshot)],
                ),
                cx,
            )
            .into_any_element(),
            ShortcutState::Commands(binding) => {
                let intro = match binding.compositor {
                    Some(c) => t_args(
                        "settings.replay.shortcut_commands_file",
                        &[("desktop", c.name()), ("file", c.config_file())],
                    ),
                    None => t("settings.replay.shortcut_commands_other"),
                };
                let lines = binding.lines.clone();
                let theme = cx.theme();
                let code = div()
                    .w_full()
                    .min_w_0()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.muted)
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .children(
                        binding
                            .lines
                            .lines()
                            .map(|line| div().min_w_0().child(line.to_string())),
                    );
                v_flex()
                    .gap_1()
                    .items_start()
                    .child(muted(intro, cx))
                    .child(code)
                    .child(
                        Button::new("replay-copy-binding")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(if self.copied {
                                IconName::Check
                            } else {
                                IconName::Copy
                            })
                            .label(if self.copied {
                                t("settings.common.copied")
                            } else {
                                t("settings.replay.copy_lines")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.copy_binding(lines.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            }
            ShortcutState::Unavailable => {
                muted(t("settings.replay.shortcut_unavailable"), cx).into_any_element()
            }
            ShortcutState::Off => v_flex()
                .gap_1()
                .items_start()
                .child(muted(t("settings.replay.shortcut_ask"), cx))
                .child(
                    Button::new("replay-shortcut")
                        .outline()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Keyboard)
                        .label(t("settings.replay.set_up_shortcuts"))
                        .loading(self.asking)
                        .disabled(self.asking)
                        .on_click(cx.listener(|this, _, _, cx| this.ask_for_shortcut(cx))),
                )
                .into_any_element(),
        }
    }

    fn render_recorder(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted_fg, success, warning, danger) = (
            theme.muted_foreground,
            theme.success,
            theme.warning,
            theme.danger,
        );
        let refresh = Button::new("replay-recorder-refresh")
            .ghost()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::RefreshCw)
            .label(t("settings.common.refresh"))
            .disabled(self.installing)
            .on_click(cx.listener(|this, _, _, cx| this.detect(cx)));
        let row = h_flex().gap_3().items_start();
        match &self.recorder {
            None => row
                .child(
                    Icon::new(IconName::LoaderCircle)
                        .small()
                        .text_color(muted_fg),
                )
                .child(muted(t("settings.replay.looking"), cx))
                .into_any_element(),
            Some(Some((recorder, info))) => {
                let how = match recorder {
                    Recorder::Flatpak => SharedString::from("Flatpak"),
                    Recorder::Native(path) => path.display().to_string().into(),
                };
                let found = match &info.version {
                    Some(version) => {
                        t_args("settings.replay.found_version", &[("version", version)])
                    }
                    None => t("settings.replay.found"),
                };
                let details = [
                    (!info.codecs.is_empty()).then(|| {
                        t_args(
                            "settings.replay.codecs",
                            &[("codecs", &info.codecs.join(", "))],
                        )
                    }),
                    (!info.monitors.is_empty()).then(|| {
                        let monitors: Vec<String> = info
                            .monitors
                            .iter()
                            .map(|(name, size)| format!("{name} ({size})"))
                            .collect();
                        t_args(
                            "settings.replay.monitors",
                            &[("monitors", &monitors.join(", "))],
                        )
                    }),
                    (info.app_audio == Some(false)).then(|| t("settings.replay.no_app_audio")),
                ]
                .into_iter()
                .flatten();
                row.child(
                    Icon::new(IconName::CircleCheck)
                        .small()
                        .text_color(success)
                        .mt_0p5(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().truncate().text_sm().child(found))
                        .children(details.map(|d| muted(d, cx))),
                )
                .child(
                    Tag::secondary()
                        .xsmall()
                        .outline()
                        .child(div().max_w_64().truncate().child(how)),
                )
                .child(refresh)
                .into_any_element()
            }
            Some(None) => {
                let can_install = self.can_install_flatpak == Some(true);
                let install_error = self.install_error.clone();
                row.child(
                    Icon::new(IconName::TriangleAlert)
                        .small()
                        .text_color(warning)
                        .mt_0p5(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(t("settings.replay.missing")),
                                )
                                .when(can_install, |r| {
                                    r.child(
                                        Tag::info()
                                            .xsmall()
                                            .child(t("settings.replay.one_click_badge")),
                                    )
                                }),
                        )
                        .child(muted(t("settings.replay.missing_help"), cx))
                        .when_some(install_error, |col, err| {
                            col.child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .text_xs()
                                    .text_color(danger)
                                    .child(Icon::new(IconName::CircleAlert).xsmall())
                                    .child(err),
                            )
                        })
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .pt_1()
                                .when(can_install, |actions| {
                                    actions.child(
                                        Button::new("replay-install")
                                            .debug_selector(|| "replay-install".into())
                                            .primary()
                                            .small()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::Download)
                                            .label(if self.installing {
                                                t("settings.replay.installing")
                                            } else {
                                                t("settings.replay.install_button")
                                            })
                                            .loading(self.installing)
                                            .disabled(self.installing)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.install_recorder(window, cx)
                                            })),
                                    )
                                })
                                .when(!can_install || self.install_error.is_some(), |actions| {
                                    actions.child(
                                        Button::new("replay-flathub")
                                            .outline()
                                            .xsmall()
                                            .rounded(CAPSULE_RADIUS)
                                            .icon(IconName::ExternalLink)
                                            .label(t("settings.replay.open_flathub"))
                                            .on_click(|_, _, cx| cx.open_url(FLATHUB_URL)),
                                    )
                                })
                                .child(refresh),
                        ),
                )
                .into_any_element()
            }
        }
    }

    fn select_monitor(&self, monitor: String, cx: &mut Context<Self>) {
        let b = backend(cx);
        match &self.game {
            Some(id) => {
                let mut replay = b.settings.game(id).replay;
                replay.monitor = monitor;
                if let Ok(val) = serde_json::to_value(&replay) {
                    b.settings.set_game_value(id, "iroriReplay", Some(val));
                }
            }
            None => {
                b.settings.update_app(|a| {
                    a.game.replay.monitor = monitor;
                });
            }
        }
    }

    fn open_clips_folder(&self, folder: std::path::PathBuf, cx: &mut Context<Self>) {
        let task = irori_ui::state::run_infallible(cx, async move {
            let _ = tokio::fs::create_dir_all(&folder).await;
            folder
        });
        cx.spawn(async move |_, cx| {
            if let Some(dir) = task.await {
                cx.update(|cx| cx.open_with_system(&dir));
            }
        })
        .detach();
    }

    fn render_monitor_picker(
        &self,
        current_monitor: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(Some((_, info))) = &self.recorder else {
            return None;
        };
        if info.monitors.is_empty() {
            return None;
        }
        let selected = current_monitor.trim();
        let mut chips = h_flex().gap_1p5().flex_wrap().child({
            let active = selected.is_empty();
            let btn = if active {
                Button::new("replay-mon-auto").primary()
            } else {
                Button::new("replay-mon-auto").outline()
            };
            btn.xsmall()
                .rounded(CAPSULE_RADIUS)
                .label(t("settings.field.replay_monitor.placeholder"))
                .on_click(cx.listener(|this, _, _, cx| this.select_monitor(String::new(), cx)))
        });
        for (ix, (name, size)) in info.monitors.iter().enumerate() {
            let active = selected == name;
            let mon_name = name.clone();
            let btn = if active {
                Button::new(gpui_kit::ElementId::Name(format!("replay-mon-{ix}").into())).primary()
            } else {
                Button::new(gpui_kit::ElementId::Name(format!("replay-mon-{ix}").into())).outline()
            };
            chips = chips.child(
                btn.xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(format!("{name} ({size})"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_monitor(mon_name.clone(), cx);
                    })),
            );
        }
        Some(
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("settings.replay.pick_monitor")),
                )
                .child(chips)
                .into_any_element(),
        )
    }

    fn render_ways(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted_fg = cx.theme().muted_foreground;
        let keyboard = self.render_keyboard(cx);
        let line = |icon: IconName, text: AnyElement| {
            h_flex()
                .gap_3()
                .items_start()
                .child(Icon::new(icon).small().text_color(muted_fg))
                .child(div().flex_1().min_w_0().child(text))
        };
        v_flex()
            .debug_selector(|| "replay-shortcut-setup".into())
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .child(t("settings.replay.ways")),
            )
            .child(line(
                IconName::Gamepad2,
                muted(t("settings.replay.way_controller"), cx).into_any_element(),
            ))
            .child(line(
                IconName::Command,
                muted(t("settings.replay.way_menus"), cx).into_any_element(),
            ))
            .child(line(IconName::Keyboard, keyboard))
            .child(muted(t("settings.replay.shortcut_screenshot_note"), cx))
            .into_any_element()
    }
}

impl Render for ReplayPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let b = backend(cx);
        let settings = match &self.game {
            Some(id) => b.settings.game(id).replay,
            None => b.settings.app().game.replay.clone(),
        };
        let memory = irori_services::replay::buffer_mib(&settings).to_string();
        let seconds = settings.seconds.to_string();
        let recording = b.replay().map(|r| {
            t_args(
                "settings.replay.recording",
                &[
                    ("title", &r.title),
                    ("seconds", &r.seconds.to_string()),
                    ("fps", &r.settings.fps.to_string()),
                ],
            )
        });
        if matches!(self.shortcut, ShortcutState::Off) && !self.asking {
            let current = b.clip_shortcut();
            if !matches!(current, ShortcutState::Off) {
                self.shortcut = current;
            }
        }
        let recorder_ready = matches!(self.recorder, Some(Some(_)));
        let show_replay_details = settings.enabled || recorder_ready;
        let monitor_picker = self.render_monitor_picker(&settings.monitor, cx);
        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_recorder(cx))
            .children(monitor_picker)
            .child(self.render_ways(cx))
            .when(show_replay_details, |d| {
                let folder = irori_services::replay::clips_root(&settings);
                let folder_for_btn = folder.clone();
                d.children(recording.map(|text| muted(text, cx)))
                    .child(muted(
                        t_args(
                            "settings.replay.memory",
                            &[("size", &memory), ("seconds", &seconds)],
                        ),
                        cx,
                    ))
                    .when(settings.enabled || recorder_ready, |d| {
                        d.child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(muted(
                                    t_args(
                                        "settings.replay.clips_in",
                                        &[("folder", &folder.display().to_string())],
                                    ),
                                    cx,
                                ))
                                .child(
                                    Button::new("replay-open-clips")
                                        .outline()
                                        .xsmall()
                                        .rounded(CAPSULE_RADIUS)
                                        .icon(IconName::FolderOpen)
                                        .label(t("settings.replay.open_clips_folder"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_clips_folder(folder_for_btn.clone(), cx);
                                        })),
                                ),
                        )
                    })
            })
    }
}
