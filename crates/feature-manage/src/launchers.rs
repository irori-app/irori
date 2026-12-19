//! "Other launchers" on the Stores page: Battle.net, the EA app, Ubisoft
//! Connect and the Rockstar Games Launcher. One switch shows their games in
//! the library; a card per launcher sets it up in a prefix of its own with
//! the vendor's installer (natively on Windows) or adopts a prefix the user
//! already has, opens it so the user signs in and installs games there,
//! scans it for games, closes it, and removes it from Irori (its prefix and
//! games stay on disk).
//!
//! An installed launcher's card also adds (or removes) desktop and menu
//! shortcuts that open it through Irori ([`launcher_shortcut`]), which the
//! command palette offers too.
//!
//! A last card is the Xbox app's: nothing to set up, since Windows lists its
//! games; it opens the Xbox app and looks for games again, and elsewhere
//! says it is Windows-only. On every system it also signs in to an Xbox
//! (Microsoft) account, which adds playtime, achievements and art, and the
//! PC games the account played.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px, rems,
};
use irori_core::{InstallProgress, OpContext, Runner, WineInstallation};
use irori_launchers::{LauncherKind as Launcher, LauncherSignIn, LauncherStatus, LaunchersStore};
#[cfg(not(target_os = "linux"))]
use irori_launchers::{XboxAccountStatus, XboxStatus};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{
    backend_op, capsule_input, card, heading_xs, info_tip, muted_sm, muted_xs, notify_error,
    notify_success, row_between, wrapped_tooltip,
};

pub(crate) fn about_launcher(launcher: Launcher) -> SharedString {
    match launcher {
        Launcher::BattleNet => t("manage.launchers.about.battlenet"),
        Launcher::EaApp => t("manage.launchers.about.ea"),
        Launcher::Ubisoft => t("manage.launchers.about.ubisoft"),
        Launcher::Rockstar => t("manage.launchers.about.rockstar"),
    }
}

pub(crate) fn wine_choices_from_found(
    found: Vec<(WineInstallation, Option<irori_runtime::WineSource>)>,
    selected_bin: &str,
    fallback_first: bool,
) -> (Vec<WineInstallation>, Vec<WineChoice>, Option<IndexPath>) {
    let items = found
        .iter()
        .map(|(w, source)| WineChoice {
            value: w.bin.clone().into(),
            title: irori_ui::wine_choice::build_label(w, *source),
        })
        .collect();
    let wines: Vec<_> = found.into_iter().map(|(w, _)| w).collect();
    let ix = wines
        .iter()
        .position(|w| w.bin == selected_bin)
        .or((fallback_first && !wines.is_empty()).then_some(0))
        .map(|row| IndexPath::default().row(row));
    (wines, items, ix)
}

struct LaunchersHandle(Arc<LaunchersStore>);
impl Global for LaunchersHandle {}

/// Give the management screens the launchers store (the backend exposes
/// stores only as `dyn Store`).
pub fn install_launchers_store(store: Arc<LaunchersStore>, cx: &mut App) {
    cx.set_global(LaunchersHandle(store));
}

pub(crate) fn launchers_store(cx: &App) -> Option<Arc<LaunchersStore>> {
    cx.try_global::<LaunchersHandle>().map(|h| h.0.clone())
}

/// The launchers set up in a prefix of their own, for the command palette.
pub fn wine_launchers(cx: &App) -> Vec<Launcher> {
    launchers_store(cx)
        .map(|s| s.wine_launchers())
        .unwrap_or_default()
}

/// The launchers Irori set up or found games of, for the command palette.
pub fn known_launchers(cx: &App) -> Vec<Launcher> {
    launchers_store(cx)
        .map(|s| s.known_launchers())
        .unwrap_or_default()
}

/// Start a launcher, reporting a failure.
pub fn open_launcher(launcher: Launcher, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(store) = launchers_store(cx) else {
        return;
    };
    let task = irori_ui::run(cx, async move { store.open(launcher).await });
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    notify_error(
                        t_args(
                            "manage.launchers.open_failed",
                            &[("launcher", launcher.display_name())],
                        ),
                        &e,
                        window,
                        cx,
                    )
                });
            }
        })
        .detach();
}

/// Add (or with `add` false remove) the desktop and application menu
/// shortcuts that open `launcher` through Irori, with its program's icon.
pub fn launcher_shortcut(launcher: Launcher, add: bool, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(store) = launchers_store(cx) else {
        return;
    };
    let app = backend(cx).settings.app();
    let name = launcher.display_name();
    let task = irori_ui::run(cx, async move {
        use irori_extras::shortcuts;
        let program = store.program(launcher);
        let client = shortcuts::launcher_client(launcher.id(), name, program.as_deref());
        if add {
            let targets = shortcuts::ShortcutTargets {
                desktop: true,
                app_menu: true,
                steam: false,
            };
            shortcuts::add(&client, &app, targets).await.map(|_| ())
        } else {
            shortcuts::remove(&client, &app).await
        }
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(()) => notify_success(
                    if add {
                        t_args("manage.launchers.shortcut_added", &[("launcher", name)])
                    } else {
                        t_args("manage.launchers.shortcut_removed", &[("launcher", name)])
                    },
                    window,
                    cx,
                ),
                Err(e) => notify_error(
                    t_args("manage.launchers.shortcut_failed", &[("launcher", name)]),
                    &e,
                    window,
                    cx,
                ),
            });
        })
        .detach();
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WineChoice {
    pub value: SharedString,
    pub title: SharedString,
}

impl SelectItem for WineChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

/// Where the Xbox app comes from when it isn't installed.
#[cfg(not(target_os = "linux"))]
const XBOX_APP_PAGE: &str = "https://www.xbox.com/apps/xbox-app-for-pc";

/// What a card's buttons ask of the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Scan,
    Close,
    Forget,
}

#[derive(Default, Clone)]
struct Live {
    progress: Option<InstallProgress>,
    step: Option<String>,
}

/// The section of the Stores page.
pub struct LaunchersSection {
    statuses: Vec<LauncherStatus>,
    #[cfg(not(target_os = "linux"))]
    xbox: Option<XboxStatus>,
    #[cfg(not(target_os = "linux"))]
    xbox_account: XboxAccountStatus,
    #[cfg(not(target_os = "linux"))]
    signing_out: bool,
    wines: Vec<WineInstallation>,
    wine_select: Entity<SelectState<Vec<WineChoice>>>,
    prefix_inputs: HashMap<Launcher, Entity<InputState>>,
    default_prefixes: HashMap<Launcher, std::path::PathBuf>,
    running: HashMap<Launcher, Arc<Mutex<Live>>>,
    focused: Option<Launcher>,
    grid_width: Rc<Cell<Pixels>>,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl LaunchersSection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wine_select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let mut prefix_state = Self::init_prefix_inputs(window, cx);
        let m = models(cx).clone();
        let mut subscriptions = vec![
            cx.observe(&m.library, |this, _, cx| {
                this.refresh_statuses(cx);
            }),
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.sync_default_prefixes(window, cx);
            }),
            cx.observe(&m.accounts, |this, _, cx| this.refresh_statuses(cx)),
        ];
        subscriptions.append(&mut prefix_state.subscriptions);
        let mut this = Self {
            statuses: Vec::new(),
            #[cfg(not(target_os = "linux"))]
            xbox: None,
            #[cfg(not(target_os = "linux"))]
            xbox_account: XboxAccountStatus::default(),
            #[cfg(not(target_os = "linux"))]
            signing_out: false,
            wines: Vec::new(),
            wine_select,
            prefix_inputs: prefix_state.inputs,
            default_prefixes: prefix_state.defaults,
            running: HashMap::new(),
            focused: None,
            grid_width: Rc::new(Cell::new(px(0.))),
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.refresh_statuses(cx);
        if !cfg!(windows) {
            this.load_wines(window, cx);
        }
        this
    }

    pub(crate) fn statuses(&self) -> &[LauncherStatus] {
        &self.statuses
    }

    pub(crate) fn set_focused(&mut self, kind: Option<Launcher>, cx: &mut Context<Self>) {
        if self.focused != kind {
            self.focused = kind;
            cx.notify();
        }
    }

    #[cfg(all(test, not(windows)))]
    pub(crate) fn prefix_input(&self, launcher: Launcher) -> Option<&Entity<InputState>> {
        self.prefix_inputs.get(&launcher)
    }

    fn refresh_statuses(&mut self, cx: &mut Context<Self>) {
        if let Some(store) = launchers_store(cx) {
            self.statuses = store.statuses();
            #[cfg(not(target_os = "linux"))]
            {
                self.xbox = Some(store.xbox_status());
                self.xbox_account = store.xbox_account_status();
            }
        }
        cx.notify();
    }

    fn load_wines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            Ok(irori_runtime::wine_installations_with_sources(&b.settings.app()).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(found) = task.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let default = backend(cx).settings.app().game.wine_version.bin.clone();
                let (wines, items, ix) = wine_choices_from_found(found, &default, true);
                this.wine_select.update(cx, |s, cx| {
                    s.set_items(items, window, cx);
                    s.set_selected_index(ix, window, cx);
                });
                this.wines = wines;
                cx.notify();
            });
        })
        .detach();
    }

    fn chosen_wine(&self, cx: &App) -> Option<WineInstallation> {
        let bin = self.wine_select.read(cx).selected_value()?.to_string();
        self.wines.iter().find(|w| w.bin == bin).cloned()
    }

    fn set_up(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = launchers_store(cx) else {
            return;
        };
        if self.running.contains_key(&launcher) {
            return;
        }
        ensure_third_party_launchers_enabled(cx);
        let wine = self.chosen_wine(cx);
        let prefix = self.chosen_prefix(launcher, cx);
        let live = Arc::new(Mutex::new(Live::default()));
        let (progress_live, step_live) = (live.clone(), live.clone());
        let ctx = OpContext {
            progress: Arc::new(move |p| {
                if let Ok(mut l) = progress_live.lock() {
                    l.progress = Some(p);
                }
            }),
            step: Arc::new(move |s| {
                if let Ok(mut l) = step_live.lock() {
                    l.step = Some(s.to_string());
                }
            }),
            ..OpContext::detached()
        };
        self.running.insert(launcher, live);
        self.ensure_ticker(window, cx);
        cx.notify();
        let task = irori_ui::run(cx, async move {
            store.set_up(launcher, wine, prefix, &ctx).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.running.remove(&launcher);
                if let Err(e) = result {
                    notify_error(
                        t_args(
                            "manage.launchers.setup_failed",
                            &[("launcher", launcher.display_name())],
                        ),
                        &e,
                        window,
                        cx,
                    );
                }
                this.refresh_statuses(cx);
            });
        })
        .detach();
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._ticker.is_some() {
            return;
        }
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let Ok(busy) = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.running.is_empty()
                }) else {
                    return;
                };
                if !busy {
                    let _ = this.update(cx, |this, _| this._ticker = None);
                    return;
                }
            }
        }));
    }

    fn finish_store_op(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        err_title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = result {
                    notify_error(err_title.clone(), &e, window, cx);
                }
                this.refresh_statuses(cx);
            });
        })
        .detach();
    }

    fn act(
        &mut self,
        launcher: Launcher,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = launchers_store(cx) else {
            return;
        };
        let task = irori_ui::run(cx, async move {
            match action {
                Action::Open => store.open(launcher).await,
                Action::Scan => irori_core::Store::refresh(store.as_ref(), false).await,
                Action::Close => store.close(launcher).await,
                Action::Forget => store.forget(launcher).await,
            }
        });
        let name = launcher.display_name();
        let err_title = match action {
            Action::Open | Action::Scan => {
                t_args("manage.launchers.open_failed", &[("launcher", name)])
            }
            Action::Close => t_args("manage.launchers.close_failed", &[("launcher", name)]),
            Action::Forget => t_args("manage.launchers.remove_failed", &[("launcher", name)]),
        };
        self.finish_store_op(task, err_title, window, cx);
    }

    /// Close the launcher, first asking when one of its games is running,
    /// since that game stops too.
    fn close(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let prefix = format!("{}:", launcher.id());
        let playing = b
            .running_games()
            .into_iter()
            .filter(|id| id.runner == Runner::Launchers && id.app_name.starts_with(&prefix))
            .find_map(|id| b.game(&id))
            .map(|g| g.title.clone());
        let Some(title) = playing else {
            self.act(launcher, Action::Close, window, cx);
            return;
        };
        let view = cx.entity().downgrade();
        let name = launcher.display_name();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .confirm()
                .title(t_args(
                    "manage.launchers.close_confirm.title",
                    &[("launcher", name)],
                ))
                .description(t_args(
                    "manage.launchers.close_confirm.description",
                    &[("title", &title)],
                ))
                .ok_text(t("manage.launchers.close"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ =
                        view.update(cx, |this, cx| this.act(launcher, Action::Close, window, cx));
                    true
                })
        });
    }

    /// Ask for a prefix that already has the launcher, and use it with the
    /// chosen Wine build.
    fn adopt(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = launchers_store(cx) else {
            return;
        };
        let wine = self.chosen_wine(cx);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.launchers.adopt_prompt",
                &[("launcher", launcher.display_name())],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(prefix) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                ensure_third_party_launchers_enabled(cx);
                let task =
                    irori_ui::run(cx, async move { store.adopt(launcher, prefix, wine).await });
                this.finish_store_op(
                    task,
                    t_args(
                        "manage.launchers.adopt_failed",
                        &[("launcher", launcher.display_name())],
                    ),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    /// Open the Xbox app, or look for its games again.
    #[cfg(not(target_os = "linux"))]
    fn xbox_act(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = launchers_store(cx) else {
            return;
        };
        ensure_third_party_launchers_enabled(cx);
        let task = irori_ui::run(cx, async move {
            if open {
                store.open_xbox_app().await
            } else {
                irori_core::Store::refresh(store.as_ref(), false).await
            }
        });
        self.finish_store_op(
            task,
            t_args(
                "manage.launchers.open_failed",
                &[("launcher", irori_launchers::XBOX_APP)],
            ),
            window,
            cx,
        );
    }

    /// Sign out of the Xbox account.
    #[cfg(not(target_os = "linux"))]
    fn xbox_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = launchers_store(cx) else {
            return;
        };
        self.signing_out = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            irori_core::Store::logout(store.as_ref()).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.signing_out = false;
                if let Err(e) = result {
                    notify_error(
                        t("manage.launchers.xbox.account.sign_out_failed"),
                        &e,
                        window,
                        cx,
                    );
                }
                this.refresh_statuses(cx);
            });
        })
        .detach();
    }
}

mod cards;
mod prefix;
mod render;

pub(crate) fn ensure_third_party_launchers_enabled(cx: &mut App) {
    if !models(cx).settings.read(cx).app.third_party_launchers {
        backend_op(cx, |b| {
            b.settings.update_app(|s| s.third_party_launchers = true);
            b.bus
                .emit(irori_core::Event::LibraryChanged(Runner::Launchers));
        });
    }
}

fn installed_only_tooltip(launcher: Launcher) -> Option<SharedString> {
    match launcher {
        Launcher::EaApp => Some(t("manage.launchers.ea.installed_only_tooltip")),
        Launcher::BattleNet => Some(t("manage.launchers.battlenet.installed_only_tooltip")),
        Launcher::Rockstar => Some(t("manage.launchers.rockstar.installed_only_tooltip")),
        Launcher::Ubisoft => None,
    }
}
