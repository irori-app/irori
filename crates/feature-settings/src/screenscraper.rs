//! ScreenScraper settings panel (Media & metadata) and the `Downloaded media`
//! cleanup card shared with `StoragePanel`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div,
};
use irori_core::{GameId, Runner, util::format_bytes};
use irori_extras::screenscraper::{DEV_FORUM_URL, DevCredentials, SIGNUP_URL};
use irori_services::screenscraper::RomMedia as _;
use irori_services::screenscraper::ScreenScraperStatus;
use irori_ui::components::{CapsuleBtn, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;
use irori_ui::{backend, models};

use crate::launch_programs::CapsuleBtnExt as _;
use crate::user_actions::{make_input, subscribe_editor_inputs};
use crate::widgets::{ConfirmDialogSpec, capsule_input_shell, muted, open_confirm_dialog};

pub(crate) struct ScreenScraperPanel {
    username: Entity<InputState>,
    password: Entity<InputState>,
    dev_id: Entity<InputState>,
    dev_password: Entity<InputState>,
    show_dev_key: bool,
    status: Option<ScreenScraperStatus>,
    total_bytes: u64,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl ScreenScraperPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username = make_input(
            String::new(),
            t("settings.screenscraper.username"),
            window,
            cx,
        );
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.screenscraper.password"))
                .masked(true)
        });
        let dev_id = make_input(
            String::new(),
            t("settings.screenscraper.api_id"),
            window,
            cx,
        );
        let dev_password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.screenscraper.api_password"))
                .masked(true)
        });
        let m = models(cx);
        let settings = m.settings.clone();
        let library = m.library.clone();
        let mut subs = subscribe_editor_inputs(
            &[&username, &password, &dev_id, &dev_password],
            window,
            cx,
            Self::login,
            |_| true,
        );
        subs.push(cx.observe(&settings, |this, _, cx| this.refresh(cx)));
        subs.push(cx.observe(&library, |this, _, cx| {
            this.refresh_bytes(cx);
            cx.notify();
        }));
        let mut this = Self {
            username,
            password,
            dev_id,
            dev_password,
            show_dev_key: false,
            status: None,
            total_bytes: 0,
            saving: false,
            _subscriptions: subs,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let status = b.metadata.screenscraper_status().await;
            let bytes = b.metadata.screenscraper_total_bytes().await;
            (status, bytes)
        });
        cx.spawn(async move |this, cx| {
            let Some((status, bytes)) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if !status.configured {
                    this.show_dev_key = true;
                }
                this.status = Some(status);
                this.total_bytes = bytes;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn refresh_bytes(&mut self, cx: &mut Context<Self>) {
        let m = backend(cx).metadata.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { m.screenscraper_total_bytes().await });
        cx.spawn(async move |this, cx| {
            let Some(bytes) = task.await else { return };
            this.update(cx, |this, cx| {
                if this.total_bytes != bytes {
                    this.total_bytes = bytes;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn pending_dev_creds(&self, cx: &App) -> (Option<DevCredentials>, bool) {
        let id = self.dev_id.read(cx).value();
        let pw = self.dev_password.read(cx).value();
        let (id_t, pw_t) = (id.trim(), pw.trim());
        if id_t.is_empty() && pw_t.is_empty() {
            return (None, false);
        }
        match DevCredentials::new(id_t, pw_t) {
            Some(c) => (Some(c), false),
            None => (None, true),
        }
    }

    fn can_login(&self, status: &ScreenScraperStatus, cx: &App) -> bool {
        if self.saving
            || self.username.read(cx).value().trim().is_empty()
            || self.password.read(cx).value().trim().is_empty()
        {
            return false;
        }
        let (dev, partial_dev) = self.pending_dev_creds(cx);
        if partial_dev {
            return false;
        }
        status.configured || dev.is_some()
    }

    fn login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if !self.can_login(status, cx) {
            return;
        }
        let u = self.username.read(cx).value().trim().to_string();
        let p = self.password.read(cx).value().trim().to_string();
        let (dev, _) = self.pending_dev_creds(cx);
        self.saving = true;
        cx.notify();
        let m = backend(cx).metadata.clone();
        let task = irori_ui::run(cx, async move {
            m.screenscraper_connect(dev, u, p)
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match res {
                    Ok(_) => {
                        this.username
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.password
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.dev_id.update(cx, |s, cx| s.set_value("", window, cx));
                        this.dev_password
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.show_dev_key = false;
                        window.push_notification(
                            Notification::success(t("settings.screenscraper.connected")),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.screenscraper.login_failed")),
                            cx,
                        );
                    }
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn logout(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let m = backend(cx).metadata.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { m.screenscraper_logout().await });
        cx.spawn(async move |this, cx| {
            task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn forget_dev(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let m = backend(cx).metadata.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { m.screenscraper_forget_dev().await });
        cx.spawn(async move |this, cx| {
            task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn start_download_emulated(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<GameId> = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.runner() == Runner::Emulation)
            .map(|g| g.id())
            .collect();
        if ids.is_empty() {
            return;
        }
        let m = backend(cx).metadata.clone();
        let task = irori_ui::run(cx, async move {
            m.screenscraper_start(ids, m.screenscraper_options())
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await {
                cx.update(|window, cx| {
                    window.push_notification(Notification::error(format!("{e:#}")), cx);
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn connected(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.username.is_some())
    }

    fn render_account(&self, status: &ScreenScraperStatus, cx: &mut Context<Self>) -> AnyElement {
        match &status.username {
            Some(user) => self.render_connected_account(user, status, cx),
            None => self.render_disconnected_account(status, cx),
        }
    }

    fn render_connected_account(
        &self,
        user: &str,
        status: &ScreenScraperStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let quota = status.user_info.as_ref().map(|i| {
            let rem = i.remaining().to_string();
            let max = i.max_requests_per_day.to_string();
            t_args(
                "settings.screenscraper.quota",
                &[("remaining", &rem), ("max", &max)],
            )
        });
        let emulated_count = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.runner() == Runner::Emulation)
            .count();
        let progress = backend(cx).metadata.screenscraper_progress();
        let batch_row: Option<AnyElement> = if progress.active {
            let label = if !backend(cx).is_online() {
                t("settings.media.wait_online")
            } else if progress.paused {
                t("settings.screenscraper.paused")
            } else {
                let done = progress.done.to_string();
                let total = progress.total.to_string();
                t_args(
                    "settings.screenscraper.progress",
                    &[("done", &done), ("total", &total)],
                )
            };
            Some(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(if progress.paused {
                                Icon::new(IconName::Pause)
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground)
                                    .into_any_element()
                            } else {
                                Spinner::new().with_size(Size::XSmall).into_any_element()
                            })
                            .child(div().text_xs().child(label)),
                    )
                    .child(
                        CapsuleBtn::ghost("ss-stop-batch", t("settings.screenscraper.stop"))
                            .xs()
                            .on_press(|_, _, cx| backend(cx).metadata.screenscraper_cancel()),
                    )
                    .into_any_element(),
            )
        } else if emulated_count > 0 && status.configured {
            let label = if emulated_count == 1 {
                t("settings.screenscraper.download_one")
            } else {
                let count = emulated_count.to_string();
                t_args(
                    "settings.screenscraper.download_other",
                    &[("count", &count)],
                )
            };
            Some(
                h_flex()
                    .items_center()
                    .justify_end()
                    .child(
                        CapsuleBtn::ghost("ss-download-roms", label)
                            .btn_icon(IconName::Download)
                            .on_press(cx.listener(|this, _, w, cx| {
                                this.start_download_emulated(w, cx);
                            })),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(Pill::tonal(
                        t("settings.screenscraper.connected"),
                        PillTone::Success,
                    ))
                    .child(div().text_sm().child(user.to_string()))
                    .when_some(quota, |r, q| r.child(muted(q, cx)))
                    .child(div().flex_1())
                    .child(
                        CapsuleBtn::ghost("ss-logout", t("settings.screenscraper.logout"))
                            .off(self.saving)
                            .on_press(cx.listener(|this, _, _, cx| this.logout(cx))),
                    ),
            )
            .when_some(status.custom_dev_id.as_ref(), |col, dev_id| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(muted(
                            t_args("settings.screenscraper.api_key_saved", &[("id", dev_id)]),
                            cx,
                        ))
                        .child(
                            CapsuleBtn::ghost(
                                "ss-forget-dev",
                                t("settings.screenscraper.forget_key"),
                            )
                            .xs()
                            .off(self.saving)
                            .on_press(cx.listener(|this, _, _, cx| this.forget_dev(cx))),
                        ),
                )
            })
            .children(batch_row)
            .into_any_element()
    }

    fn render_disconnected_account(
        &self,
        status: &ScreenScraperStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dev_expanded = self.show_dev_key || !status.configured;
        let dev_icon = if dev_expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        v_flex()
            .gap_2p5()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("settings.screenscraper.account_heading")),
                                    )
                                    .child(muted(t("settings.screenscraper.hint"), cx)),
                            )
                            .child(
                                CapsuleBtn::ghost("ss-signup", t("settings.screenscraper.signup"))
                                    .xs()
                                    .btn_icon(IconName::ExternalLink)
                                    .on_press(|_, _, cx| cx.open_url(SIGNUP_URL)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                capsule_input_shell(cx)
                                    .flex_1()
                                    .min_w_32()
                                    .child(Input::new(&self.username).appearance(false)),
                            )
                            .child(
                                capsule_input_shell(cx).flex_1().min_w_32().child(
                                    Input::new(&self.password).appearance(false).mask_toggle(),
                                ),
                            )
                            .child(
                                CapsuleBtn::primary("ss-login", t("settings.screenscraper.login"))
                                    .btn_icon(IconName::Check)
                                    .busy(self.saving)
                                    .off(!self.can_login(status, cx))
                                    .on_press(cx.listener(|this, _, w, cx| this.login(w, cx))),
                            ),
                    ),
            )
            .when(
                !status.has_embedded_dev || status.custom_dev_id.is_some(),
                |body| {
                    body.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex().items_center().child(
                                    CapsuleBtn::ghost(
                                        "ss-dev-toggle",
                                        t("settings.screenscraper.dev_key_heading"),
                                    )
                                    .xs()
                                    .btn_icon(dev_icon)
                                    .on_press(cx.listener(
                                        |this, _, _, cx| {
                                            this.show_dev_key = !this.show_dev_key;
                                            cx.notify();
                                        },
                                    )),
                                ),
                            )
                            .when(dev_expanded, |col| {
                                col.child(
                                    h_flex()
                                        .gap_2()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .child(muted(t("settings.screenscraper.dev_key_hint"), cx))
                                        .child(
                                            CapsuleBtn::ghost(
                                                "ss-dev-forum",
                                                t("settings.screenscraper.dev_key_forum"),
                                            )
                                            .xs()
                                            .btn_icon(IconName::ExternalLink)
                                            .on_press(|_, _, cx| cx.open_url(DEV_FORUM_URL)),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .flex_wrap()
                                        .items_center()
                                        .child(
                                            capsule_input_shell(cx)
                                                .flex_1()
                                                .min_w_32()
                                                .child(Input::new(&self.dev_id).appearance(false)),
                                        )
                                        .child(
                                            capsule_input_shell(cx).flex_1().min_w_32().child(
                                                Input::new(&self.dev_password)
                                                    .appearance(false)
                                                    .mask_toggle(),
                                            ),
                                        ),
                                )
                            }),
                    )
                },
            )
            .into_any_element()
    }
}

impl Render for ScreenScraperPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let box_panel = surface_inset(cx).flex().flex_col().w_full().p_3().gap_2p5();
        let Some(status) = self.status.clone() else {
            return box_panel.child(muted(t("settings.igdb.looking"), cx));
        };
        let prefs = models(cx).settings.read(cx).app.screenscraper.clone();
        let compact_tip = t("settings.screenscraper.compact_tip");
        let auto_tip = t("settings.screenscraper.auto_roms_tip");
        let disk_hint = if self.total_bytes > 0 {
            let size = format_bytes(self.total_bytes);
            t_args("settings.screenscraper.disk_hint_used", &[("size", &size)])
        } else {
            t("settings.screenscraper.disk_hint")
        };
        box_panel
            .child(self.render_account(&status, cx))
            .child(
                h_flex()
                    .id("ss-opt-in-row")
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child(t("settings.media.default_videos")))
                    .child(
                        Switch::new("ss-download-video")
                            .small()
                            .checked(prefs.download_videos)
                            .on_click(|next: &bool, _, cx| {
                                let v = *next;
                                let b = backend(cx);
                                irori_ui::state::run_infallible(cx, async move {
                                    b.settings
                                        .update_app(move |s| s.screenscraper.download_videos = v)
                                })
                                .detach();
                            }),
                    ),
            )
            .when(prefs.download_videos, |body| {
                body.child(
                    h_flex()
                        .id("ss-quality-row")
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .tooltip(move |w, cx| Tooltip::new(compact_tip.clone()).build(w, cx))
                        .child(
                            div()
                                .text_sm()
                                .child(t("settings.screenscraper.compact_label")),
                        )
                        .child(
                            Switch::new("ss-compact-video")
                                .small()
                                .checked(prefs.prefer_compact_video)
                                .on_click(|next: &bool, _, cx| {
                                    let v = *next;
                                    let b = backend(cx);
                                    irori_ui::state::run_infallible(cx, async move {
                                        b.settings.update_app(move |s| {
                                            s.screenscraper.prefer_compact_video = v
                                        })
                                    })
                                    .detach();
                                }),
                        ),
                )
            })
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("ss-auto-roms-row")
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .tooltip(move |w, cx| Tooltip::new(auto_tip.clone()).build(w, cx))
                            .child(div().text_sm().child(t("settings.screenscraper.auto_roms")))
                            .child(
                                Switch::new("ss-auto-roms")
                                    .small()
                                    .checked(prefs.auto_scrape_new_roms)
                                    .on_click(|next: &bool, _, cx| {
                                        let v = *next;
                                        let b = backend(cx);
                                        irori_ui::state::run_infallible(cx, async move {
                                            b.settings.update_app(move |s| {
                                                s.screenscraper.auto_scrape_new_roms = v
                                            })
                                        })
                                        .detach();
                                    }),
                            ),
                    )
                    .child(muted(disk_hint, cx)),
            )
    }
}

/// Self-contained `Downloaded media` row rendered in `Settings -> Storage`.
pub(crate) struct DownloadedMediaCard {
    bytes: Option<u64>,
    clearing: bool,
}

impl DownloadedMediaCard {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            bytes: None,
            clearing: false,
        };
        this.refresh(cx);
        this
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let m = backend(cx).metadata.clone();
        let task =
            irori_ui::state::run_infallible(cx, async move { m.screenscraper_total_bytes().await });
        cx.spawn(async move |this, cx| {
            let bytes = task.await;
            this.update(cx, |this, cx| {
                this.bytes = bytes;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn confirm_clear(&self, bytes: u64, window: &mut Window, cx: &mut Context<Self>) {
        let size = format_bytes(bytes);
        let view = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "clear-downloaded-media",
                icon: IconName::Trash,
                title: t("settings.storage.downloaded_media"),
                description: t_args(
                    "settings.storage.downloaded_media_confirm",
                    &[("size", &size)],
                ),
                confirm_label: t("settings.storage.clear"),
                danger: true,
            },
            move |window, cx| {
                let Some(v) = view.upgrade() else { return };
                v.update(cx, |this, cx| {
                    if this.clearing {
                        return;
                    }
                    this.clearing = true;
                    cx.notify();
                    let m = backend(cx).metadata.clone();
                    let task = irori_ui::run(cx, async move { m.screenscraper_clear_all().await });
                    cx.spawn_in(window, async move |this, cx| {
                        if let Err(err) = task.await {
                            tracing::warn!(%err, "failed to clear ScreenScraper media cache");
                        }
                        this.update_in(cx, |this, _, cx| {
                            this.clearing = false;
                            this.refresh(cx);
                        })
                        .ok();
                    })
                    .detach();
                });
            },
            window,
            cx,
        );
    }
}

impl Render for DownloadedMediaCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bytes = self.bytes.unwrap_or(0);
        if bytes == 0 && !self.clearing {
            return div().into_any_element();
        }
        surface_inset(cx)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3p5()
            .py_2p5()
            .w_full()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        Icon::new(IconName::Video)
                            .small()
                            .text_color(cx.theme().primary),
                    )
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("settings.storage.downloaded_media")),
                            )
                            .child(muted("ScreenScraper", cx)),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(div().text_sm().child(format_bytes(bytes)))
                    .child(
                        CapsuleBtn::ghost("storage-clear-ss", t("settings.storage.clear"))
                            .busy(self.clearing)
                            .on_press(cx.listener(move |this, _, w, cx| {
                                this.confirm_clear(bytes, w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
