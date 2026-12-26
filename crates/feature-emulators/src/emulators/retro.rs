//! RetroAchievements dialog and state: the ROM library's RetroAchievements
//! account (username + Web API key verified against RetroAchievements before
//! saving), and one-click emulator sign-in with the password (used once and
//! never stored).

mod render;

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Subscription, Window,
};
use irori_core::Runner;
use irori_engines::cheevos;
use irori_engines::{Host, systems};
use irori_services::EngineStatus;
use irori_ui::components::PillTone;
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::store_ports::emulation::{EmulatorSignIn, RETRO_SLOT};
use irori_ui::{backend, models};

use super::open;
use super::ops::{EngineOps, engine_ops};
use super::ui::{
    TitledDialog, close_btn, dialog_scroll_height, discrete_link, open_titled_dialog,
    preview_names, scrollable_viewport,
};
use crate::common::{PILL, muted_xs, notify_error, notify_success};

#[derive(Debug, Clone)]
pub(super) struct SupportedEngine {
    pub id: String,
    pub name: String,
    pub systems_hint: String,
    pub installed: bool,
    pub downloadable: bool,
    pub can_open: bool,
    pub manual_login: bool,
}

/// Open the RetroAchievements configuration modal.
pub(crate) fn open_retro_dialog(retro: Entity<RetroView>, window: &mut Window, cx: &mut App) {
    let retro_body = retro.clone();
    open_titled_dialog(
        TitledDialog {
            width_rem: 50.,
            icon: IconName::Trophy,
            tone: PillTone::Primary,
            title: t("manage.emulators.tab.achievements"),
            tip: Some(("retro-dialog-tip", t("manage.retro.description"))),
        },
        Rc::new(move |window, _| {
            scrollable_viewport(
                "retro-achievements-viewport",
                dialog_scroll_height(38., 11., window),
                v_flex()
                    .id("retro-achievements-dialog")
                    .debug_selector(|| "retro-achievements-dialog".into())
                    .size_full()
                    .overflow_y_scrollbar()
                    .pr_2()
                    .gap_3()
                    .child(retro_body.clone()),
            )
            .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let account = retro.read(cx).account().map(str::to_string);
            let notifications_link = h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .flex_wrap()
                .child(muted_xs(t("manage.retro.notifications_label"), cx))
                .child(discrete_link(
                    "retro-integrations-link",
                    t("manage.retro.notifications_link"),
                    Some(IconName::ArrowRight),
                    |_, window, cx| {
                        window.close_dialog(cx);
                        irori_ui::navigate(
                            irori_ui::Route::Settings("general/integrations".into()),
                            cx,
                        );
                    },
                    cx,
                ));
            DialogFooter::new()
                .child(notifications_link)
                .when_some(account, |f, name| {
                    let url = format!("https://retroachievements.org/user/{name}");
                    f.child(
                        Button::new("retro-profile")
                            .debug_selector(|| "retro-profile".into())
                            .outline()
                            .rounded(PILL)
                            .icon(IconName::ExternalLink)
                            .label(t("manage.retro.view_profile"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
                .child(close_btn("retro-dialog-close", t("manage.emulators.close")))
                .into_any_element()
        })),
        window,
        cx,
    );
}

/// The RetroAchievements account and emulator sign-in.
pub struct RetroView {
    pub(super) account: Option<String>,
    pub(super) engines: Vec<SupportedEngine>,
    pub(super) username: Entity<InputState>,
    pub(super) api_key: Entity<InputState>,
    pub(super) password: Entity<InputState>,
    pub(super) hardcore: bool,
    pub(super) suppress_osd: bool,
    pub(super) signing_in: bool,
    pub(super) signing_out: bool,
    pub(super) signing_emulators: bool,
    pub(super) error: Option<SharedString>,
    pub(super) emulator_error: Option<SharedString>,
    pub(super) results: HashMap<String, EmulatorSignIn>,
    pub(super) ops: Entity<EngineOps>,
    pub(super) language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

fn current_account(cx: &App) -> Option<String> {
    backend(cx)
        .store(&Runner::Emulation)?
        .accounts()
        .into_iter()
        .find(|a| a.slot == RETRO_SLOT)
        .map(|a| a.display_name)
}

fn build_supported_engines(statuses: Option<&[EngineStatus]>) -> Vec<SupportedEngine> {
    let (host, has_fp) = (Host::current(), irori_engines::flatpak::is_available());
    cheevos::SUPPORTED
        .iter()
        .filter_map(|id| {
            let status = statuses.and_then(|list| list.iter().find(|s| s.manifest.id == *id));
            let m = status
                .map(|s| s.manifest.clone())
                .or_else(|| irori_engines::engine(id))?;
            let shorts: Vec<String> = m
                .systems
                .iter()
                .filter_map(|s| systems::get(s).map(|sys| sys.short.clone()))
                .collect();
            Some(SupportedEngine {
                id: m.id.clone(),
                name: m.name.clone(),
                systems_hint: preview_names(&shorts, 3),
                installed: status.is_some_and(EngineStatus::is_installed),
                downloadable: m.downloadable_on(host) || m.installable_via_flatpak(host, has_fp),
                can_open: irori_engines::open::can_open(&m),
                manual_login: *id == "duckstation",
            })
        })
        .collect()
}

impl RetroView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.retro.username")));
        let api_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("manage.retro.api_key"))
        });
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("manage.retro.password"))
        });
        let (accounts, settings, ops, openable) = (
            models(cx).accounts.clone(),
            models(cx).settings.clone(),
            engine_ops(cx),
            open::openable(cx),
        );
        let mut subscriptions = vec![
            cx.observe(&accounts, |this, _, cx| {
                let now = current_account(cx);
                if now != this.account {
                    this.account = now;
                    cx.notify();
                }
            }),
            cx.observe(&settings, |this, _, cx| {
                let now = backend(cx).settings.app().suppress_emulator_ra_osd;
                if now != this.suppress_osd {
                    this.suppress_osd = now;
                    cx.notify();
                }
            }),
            cx.observe(&ops, |_, _, cx| cx.notify()),
            cx.observe(&openable, |_, _, cx| cx.notify()),
        ];
        for input in [&username, &api_key] {
            subscriptions.push(cx.subscribe_in(input, window, |this, _, e, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.sign_in(window, cx);
                }
            }));
        }
        subscriptions.push(
            cx.subscribe_in(&password, window, |this, _, e, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.sign_in_emulators(window, cx);
                }
            }),
        );
        Self {
            account: current_account(cx),
            engines: build_supported_engines(None),
            username,
            api_key,
            password,
            hardcore: false,
            suppress_osd: backend(cx).settings.app().suppress_emulator_ra_osd,
            signing_in: false,
            signing_out: false,
            signing_emulators: false,
            error: None,
            emulator_error: None,
            results: HashMap::new(),
            ops,
            language: LanguageStamp::new(),
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub(super) fn set_engines(&mut self, statuses: &[EngineStatus], cx: &mut Context<Self>) {
        self.engines = build_supported_engines(Some(statuses));
        cx.notify();
    }

    pub(super) fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.signing_in {
            return;
        }
        let username = self.username.read(cx).value().to_string();
        let key = self.api_key.read(cx).value().to_string();
        if username.trim().is_empty() || key.trim().is_empty() {
            self.error = Some(t("manage.retro.missing"));
            cx.notify();
            return;
        }
        self.signing_in = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        let emu = irori_ui::store_ports::emulation_port(cx);
        let task = irori_ui::run(cx, async move {
            let emu = emu.ok_or_else(|| anyhow::anyhow!("the ROM library is not available"))?;
            let store = b
                .store(&Runner::Emulation)
                .ok_or_else(|| anyhow::anyhow!("the ROM library is not available"))?;
            store.login(&emu.retro_login_input(&username, &key)).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.signing_in = false;
                match result {
                    Ok(user) => {
                        this.account = Some(user.display_name.clone());
                        this.api_key.update(cx, |s, cx| s.set_value("", window, cx));
                        notify_success(
                            t_args("manage.retro.signed_in", &[("name", &user.display_name)]),
                            window,
                            cx,
                        );
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.signing_out {
            return;
        }
        self.signing_out = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let store = b
                .store(&Runner::Emulation)
                .ok_or_else(|| anyhow::anyhow!("the ROM library is not available"))?;
            store.logout().await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.signing_out = false;
                match result {
                    Ok(()) => {
                        this.account = None;
                        this.results.clear();
                    }
                    Err(e) => notify_error(t("manage.retro.sign_out_failed"), &e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_suppress_osd(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.suppress_osd == on {
            return;
        }
        self.suppress_osd = on;
        backend(cx)
            .settings
            .update_app(|s| s.suppress_emulator_ra_osd = on);
        cx.notify();
    }

    pub(super) fn sign_in_emulators(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(username) = self.account.clone() else {
            return;
        };
        if self.signing_emulators {
            return;
        }
        let password = self.password.read(cx).value().to_string();
        if password.is_empty() {
            self.emulator_error = Some(t("manage.retro.password_missing"));
            cx.notify();
            return;
        }
        self.signing_emulators = true;
        self.emulator_error = None;
        cx.notify();
        let hardcore = self.hardcore;
        let options = cheevos::SignInOptions {
            suppress_osd: self.suppress_osd,
        };
        let emu = irori_ui::store_ports::emulation_port(cx);
        let task = irori_ui::run(cx, async move {
            let emu = emu.ok_or_else(|| anyhow::anyhow!("the ROM library is not available"))?;
            emu.retro_sign_in_emulators(&username, &password, hardcore, options)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.signing_emulators = false;
                this.password
                    .update(cx, |s, cx| s.set_value("", window, cx));
                match result {
                    Ok(results) if results.is_empty() => {
                        this.emulator_error = Some(t("manage.retro.no_emulators"));
                        this.results.clear();
                    }
                    Ok(results) => {
                        this.results = results.into_iter().map(|r| (r.engine.clone(), r)).collect();
                    }
                    Err(e) => this.emulator_error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

const RETROACHIEVEMENTS_API_KEY_URL: &str = "https://retroachievements.org/controlpanel.php";

pub(super) fn retroachievements_api_url() -> SharedString {
    SharedString::new_static(RETROACHIEVEMENTS_API_KEY_URL)
}
