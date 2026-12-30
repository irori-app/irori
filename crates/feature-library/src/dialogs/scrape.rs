//! ScreenScraper `Download media` flow:
//! - Single game: if connected, starts immediately in 1 click without a modal.
//! - Disconnected (single or batch): inline `Account` + collapsible
//!   `Developer API key` + collapsible `Options`, connecting and starting in 1 click.
//! - Connected batch: concise options modal (`Videos`, `Artwork`, `Game info`,
//!   contextual `Include store games`, `Replace downloaded`).
//! - Progress and review are shared by Downloads and Emulators.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div,
};
use irori_core::{GameId, Runner};
use irori_extras::screenscraper::{DEV_FORUM_URL, DevCredentials, SIGNUP_URL};
use irori_services::CategoryRef;
use irori_services::screenscraper::RomMedia as _;
use irori_services::screenscraper::{ScrapeOptions, ScreenScraperStatus};
use irori_ui::i18n::{t, t_args};

use irori_ui::{backend, models};

use super::collection_look::tonal_panel;
use super::{
    CapsuleBtnExt as _, error_xs, footer_bar, ghost_btn, labeled_input, muted_xs, open_modal,
    primary_btn,
};

/// Start a 1-click download for a single game if already signed in, or open
/// the inline login / configuration modal otherwise.
pub fn download_media_for_game(id: GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let task =
        irori_ui::state::run_infallible(cx, async move { b.metadata.screenscraper_status().await });
    window
        .spawn(cx, async move |cx| {
            let Some(status) = task.await else { return };
            cx.update(|window, cx| {
                if status.configured && status.username.is_some() {
                    let b = backend(cx);
                    let id_c = id.clone();
                    irori_ui::run(cx, async move {
                        b.metadata
                            .screenscraper_start(vec![id_c], b.metadata.screenscraper_options())
                            .await
                            .map_err(anyhow::Error::from)
                    })
                    .detach();
                    window
                        .push_notification(Notification::info(t("library.scrape.started_one")), cx);
                } else {
                    open_scrape_dialog(vec![id], Some(status), window, cx);
                }
            })
            .ok();
        })
        .detach();
}

/// Gather every library game belonging to `category` and start a single-game
/// or batch `Download media` flow.
pub(crate) fn download_media_for_category(
    category: &CategoryRef,
    window: &mut Window,
    cx: &mut App,
) {
    let ids: Vec<GameId> = {
        let lib = models(cx).library.read(cx);
        match category {
            CategoryRef::Smart(id) => lib
                .snapshot
                .games
                .iter()
                .map(|g| g.id())
                .filter(|gid| lib.categories.contains(id, gid))
                .collect(),
            CategoryRef::Manual(name) => lib
                .user
                .categories
                .get(name)
                .map(|keys| {
                    lib.snapshot
                        .games
                        .iter()
                        .filter(|g| keys.contains(g.key_str().as_str()))
                        .map(|g| g.id())
                        .collect()
                })
                .unwrap_or_default(),
        }
    };
    if ids.len() == 1 {
        if let Some(only) = ids.into_iter().next() {
            download_media_for_game(only, window, cx);
        }
    } else if !ids.is_empty() {
        open_scrape_dialog(ids, None, window, cx);
    }
}

/// Open the `Download media` modal for 1 or more games.
pub fn open_scrape_dialog(
    ids: Vec<GameId>,
    initial_status: Option<ScreenScraperStatus>,
    window: &mut Window,
    cx: &mut App,
) {
    if ids.is_empty() {
        open_review(window, cx);
        return;
    }
    let entity = cx.new(|cx| ScrapeDialog::new(ids, initial_status, window, cx));
    open_modal(t("library.scrape.title"), 31.0, entity, window, cx);
}

struct ScrapeDialog {
    ids: Vec<GameId>,
    status: Option<ScreenScraperStatus>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    dev_id: Entity<InputState>,
    dev_password: Entity<InputState>,
    show_dev_key: bool,
    show_options: bool,
    signing_in: bool,
    error: Option<gpui_kit::SharedString>,
    videos: bool,
    artwork: bool,
    details: bool,
    include_store_games: bool,
    replace: bool,
    _subs: Vec<Subscription>,
}

impl ScrapeDialog {
    fn new(
        ids: Vec<GameId>,
        initial_status: Option<ScreenScraperStatus>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let username = labeled_input(t("library.scrape.username"), None, window, cx);
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.scrape.password"))
                .masked(true)
        });
        let dev_id = labeled_input(t("library.scrape.api_id"), None, window, cx);
        let dev_password = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.scrape.api_password"))
                .masked(true)
        });
        let subs = [&username, &password, &dev_id, &dev_password]
            .into_iter()
            .map(|inp| {
                cx.subscribe_in(inp, window, |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.sign_in_and_continue(window, cx);
                    }
                })
            })
            .collect();
        let has_emulated = ids.iter().any(|id| id.runner == Runner::Emulation);
        let include_store_games = ids.len() > 1 && !has_emulated;
        let show_dev_key = initial_status.as_ref().is_some_and(|s| !s.configured);
        let need_fetch = initial_status.is_none();
        let this = Self {
            ids,
            status: initial_status,
            username,
            password,
            dev_id,
            dev_password,
            show_dev_key,
            show_options: true,
            signing_in: false,
            error: None,
            videos: backend(cx).metadata.screenscraper_options().videos,
            artwork: true,
            details: true,
            include_store_games,
            replace: false,
            _subs: subs,
        };
        if need_fetch {
            let b = backend(cx);
            let task = irori_ui::state::run_infallible(cx, async move {
                b.metadata.screenscraper_status().await
            });
            cx.spawn(async move |this, cx| {
                let status = task.await;
                this.update(cx, |this, cx| {
                    if let Some(ref s) = status
                        && !s.configured
                    {
                        this.show_dev_key = true;
                    }
                    this.status = status;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        this
    }

    fn has_mixed_runners(&self) -> bool {
        let has_emulated = self.ids.iter().any(|id| id.runner == Runner::Emulation);
        let has_store = self.ids.iter().any(|id| id.runner != Runner::Emulation);
        has_emulated && has_store
    }

    fn target_count(&self) -> usize {
        let single = self.ids.len() == 1;
        self.ids
            .iter()
            .filter(|id| single || self.include_store_games || id.runner == Runner::Emulation)
            .count()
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

    fn can_connect(&self, status: &ScreenScraperStatus, cx: &App) -> bool {
        if self.signing_in
            || self.username.read(cx).value().trim().is_empty()
            || self.password.read(cx).value().trim().is_empty()
            || self.target_count() == 0
            || (!self.videos && !self.artwork && !self.details)
        {
            return false;
        }
        let (dev, partial_dev) = self.pending_dev_creds(cx);
        if partial_dev {
            return false;
        }
        status.configured || dev.is_some()
    }

    fn sign_in_and_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(status) = self.status.as_ref() else {
            return;
        };
        if !self.can_connect(status, cx) {
            return;
        }
        let u = self.username.read(cx).value().trim().to_string();
        let p = self.password.read(cx).value().trim().to_string();
        let (dev, _) = self.pending_dev_creds(cx);
        self.signing_in = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        let videos = self.videos;
        let task = irori_ui::run(cx, async move {
            b.metadata
                .connect_media(dev, u, p, videos)
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.signing_in = false;
                match res {
                    Ok(info) => {
                        this.status = Some(ScreenScraperStatus {
                            configured: true,
                            has_embedded_dev:
                                irori_services::screenscraper::has_embedded_credentials(),
                            custom_dev_id: irori_services::screenscraper::runtime_dev_id(),
                            username: Some(info.username.clone()),
                            user_info: Some(info),
                        });
                        if this.ids.iter().all(|id| id.runner == Runner::Emulation)
                            && backend(cx)
                                .settings
                                .app()
                                .screenscraper
                                .auto_scrape_new_roms
                            && !this.replace
                            && this.ids.iter().all(|id| backend(cx).game(id).is_some())
                            && backend(cx).metadata.screenscraper_progress().active
                        {
                            window.close_dialog(cx);
                        } else {
                            this.start(window, cx);
                        }
                        return;
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let single = self.ids.len() == 1;
        let ids: Vec<GameId> = self
            .ids
            .iter()
            .filter(|id| single || self.include_store_games || id.runner == Runner::Emulation)
            .cloned()
            .collect();
        if ids.is_empty() || (!self.videos && !self.artwork && !self.details) {
            return;
        }
        let opts = ScrapeOptions {
            videos: self.videos,
            artwork: self.artwork,
            details: self.details,
            replace: self.replace,
        };
        let b = backend(cx);
        irori_ui::run(cx, async move {
            b.metadata
                .screenscraper_start(ids, opts)
                .await
                .map_err(anyhow::Error::from)
        })
        .detach();
        window.close_dialog(cx);
    }

    fn render_options_body(&self, connecting: bool, cx: &mut Context<Self>) -> AnyElement {
        let store_tip = t("library.scrape.include_store_tip");
        let replace_tip = t("library.scrape.replace_tip");
        let mixed = self.has_mixed_runners();
        v_flex()
            .gap_2p5()
            .child(
                tonal_panel(0.24, cx)
                    .p_3()
                    .gap_2()
                    .child(
                        Checkbox::new("scrape-videos")
                            .label(t(if connecting {
                                "library.scrape.default_videos"
                            } else {
                                "library.scrape.videos"
                            }))
                            .checked(self.videos)
                            .on_click(cx.listener(|t, v: &bool, _, cx| {
                                t.videos = *v;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("scrape-artwork")
                            .label(t("library.scrape.artwork"))
                            .checked(self.artwork)
                            .on_click(cx.listener(|t, v: &bool, _, cx| {
                                t.artwork = *v;
                                cx.notify();
                            })),
                    )
                    .child(
                        Checkbox::new("scrape-details")
                            .label(t("library.scrape.details"))
                            .checked(self.details)
                            .on_click(cx.listener(|t, v: &bool, _, cx| {
                                t.details = *v;
                                cx.notify();
                            })),
                    ),
            )
            .when(mixed, |v| {
                v.child(
                    div()
                        .id("scrape-include-store-wrap")
                        .tooltip(move |w, cx| Tooltip::new(store_tip.clone()).build(w, cx))
                        .child(
                            Checkbox::new("scrape-include-store")
                                .label(t("library.scrape.include_store"))
                                .checked(self.include_store_games)
                                .on_click(cx.listener(|t, v: &bool, _, cx| {
                                    t.include_store_games = *v;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id("scrape-replace-wrap")
                    .tooltip(move |w, cx| Tooltip::new(replace_tip.clone()).build(w, cx))
                    .child(
                        Checkbox::new("scrape-replace")
                            .label(t("library.scrape.replace"))
                            .checked(self.replace)
                            .on_click(cx.listener(|t, v: &bool, _, cx| {
                                t.replace = *v;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ScrapeDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = self.status.clone() else {
            return v_flex().p_4().child(Spinner::new()).into_any_element();
        };
        let target_count = self.target_count();
        if !status.configured || status.username.is_none() {
            let target_count = if backend(cx)
                .settings
                .app()
                .screenscraper
                .auto_scrape_new_roms
            {
                let mut all = backend(cx).metadata.media_eligible();
                all.extend(
                    self.ids
                        .iter()
                        .filter(|id| {
                            id.runner == Runner::Emulation
                                || self.include_store_games
                                || self.ids.len() == 1
                        })
                        .cloned(),
                );
                all.sort();
                all.dedup();
                all.len()
            } else {
                target_count
            };
            let dev_expanded = self.show_dev_key || !status.configured;
            let dev_icon = if dev_expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            let opt_icon = if self.show_options {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            let cta_label = if target_count <= 1 {
                t("library.scrape.login_continue")
            } else {
                let count = target_count.to_string();
                t_args("library.scrape.login_continue_count", &[("count", &count)])
            };
            let can_go = self.can_connect(&status, cx);
            return v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .child(t("library.scrape.account_heading")),
                        )
                        .child(muted_xs(t("library.scrape.login_hint"), cx))
                        .child(Input::new(&self.username))
                        .child(Input::new(&self.password).mask_toggle()),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex().items_center().child(
                                Button::new("scrape-dev-toggle")
                                    .ghost()
                                    .xsmall()
                                    .icon(dev_icon)
                                    .label(t("library.scrape.dev_key_heading"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_dev_key = !this.show_dev_key;
                                        cx.notify();
                                    })),
                            ),
                        )
                        .when(dev_expanded, |v| {
                            v.child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .justify_between()
                                    .flex_wrap()
                                    .child(muted_xs(t("library.scrape.dev_key_hint"), cx))
                                    .child(
                                        Button::new("scrape-dev-forum")
                                            .ghost()
                                            .xsmall()
                                            .icon(IconName::ExternalLink)
                                            .label(t("library.scrape.dev_key_forum"))
                                            .on_click(|_, _, cx| cx.open_url(DEV_FORUM_URL)),
                                    ),
                            )
                            .child(Input::new(&self.dev_id))
                            .child(Input::new(&self.dev_password).mask_toggle())
                        }),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex().items_center().child(
                                Button::new("scrape-options-toggle")
                                    .ghost()
                                    .xsmall()
                                    .icon(opt_icon)
                                    .label(t("library.scrape.options"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_options = !this.show_options;
                                        cx.notify();
                                    })),
                            ),
                        )
                        .child(div().text_sm().child(t("library.scrape.connect_scope")))
                        .when(self.show_options, |v| {
                            v.child(self.render_options_body(true, cx))
                        }),
                )
                .when_some(self.error.clone(), |v, e| v.child(error_xs(e, cx)))
                .child(footer_bar(
                    Some(
                        ghost_btn("scrape-signup", t("library.scrape.signup"), |_, _, cx| {
                            cx.open_url(SIGNUP_URL)
                        })
                        .with_icon(IconName::ExternalLink)
                        .into_any_element(),
                    ),
                    vec![
                        irori_ui::components::close_modal_button(
                            "scrape-cancel",
                            t("library.common.cancel"),
                        ),
                        primary_btn(
                            "scrape-login",
                            cta_label,
                            cx.listener(|this, _, w, cx| this.sign_in_and_continue(w, cx)),
                        )
                        .with_loading(self.signing_in)
                        .with_disabled(!can_go)
                        .into_any_element(),
                    ],
                    cx,
                ))
                .into_any_element();
        }
        let quota = status.user_info.as_ref().map(|i| {
            let rem = i.remaining().to_string();
            let max = i.max_requests_per_day.to_string();
            t_args(
                "library.scrape.quota",
                &[("remaining", &rem), ("max", &max)],
            )
        });
        let single = self.ids.len() == 1;
        let start_label = if single {
            t("library.scrape.start")
        } else {
            let count = target_count.to_string();
            t_args("library.scrape.start_count", &[("count", &count)])
        };
        let can_start = target_count > 0 && (self.videos || self.artwork || self.details);
        v_flex()
            .gap_3()
            .child(self.render_options_body(false, cx))
            .when_some(quota, |v, q| v.child(muted_xs(q, cx)))
            .child(footer_bar(
                None,
                vec![
                    irori_ui::components::close_modal_button(
                        "scrape-cancel",
                        t("library.common.cancel"),
                    ),
                    primary_btn(
                        "scrape-start",
                        start_label,
                        cx.listener(|this, _, w, cx| this.start(w, cx)),
                    )
                    .with_disabled(!can_start)
                    .into_any_element(),
                ],
                cx,
            ))
            .into_any_element()
    }
}

fn open_review(window: &mut Window, cx: &mut App) {
    let Some(item) = backend(cx).metadata.media_review().1 else {
        return;
    };
    let title = backend(cx)
        .game(&item.game)
        .map(|g| g.title.clone())
        .unwrap_or_default();
    let input = labeled_input(t("library.art.search"), None, window, cx);
    input.update(cx, |i, cx| i.set_value(title, window, cx));
    let dialog = cx.new(|_| ReviewDialog {
        all_systems: false,
        item,
        input,
        busy: false,
        error: None,
    });
    open_modal(t("manage.rom_sources.review"), 34.0, dialog, window, cx);
}
struct ReviewDialog {
    all_systems: bool,
    item: irori_services::screenscraper::Review,
    input: Entity<InputState>,
    busy: bool,
    error: Option<String>,
}
impl ReviewDialog {
    fn decide(&mut self, id: Option<u64>, later: bool, w: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        b.metadata.resolve_media(&self.item.game, id, later);
        if let Some(next) = b.metadata.media_review().1
            && next.game != self.item.game
        {
            self.item = next;
            self.all_systems = false;
            self.error = None;
            let title = b
                .game(&self.item.game)
                .map(|g| g.title.clone())
                .unwrap_or_default();
            self.input.update(cx, |i, cx| i.set_value(title, w, cx));
            cx.notify();
        } else {
            w.close_dialog(cx);
        }
    }
    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().trim().to_string();
        if self.busy || query.is_empty() {
            return;
        }
        let id = self.item.game.clone();
        let b = backend(cx);
        self.busy = true;
        self.error = None;
        cx.notify();
        let game = id.clone();
        let all = self.all_systems;
        let task = irori_ui::run(cx, async move {
            Ok(b.metadata.media_search(id, query, all).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                if this.item.game == game {
                    match result {
                        Ok(list) => this.item.candidates = list,
                        Err(e) => this.error = Some(e.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
impl Render for ReviewDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let b = backend(cx);
        let title = b
            .game(&self.item.game)
            .map(|g| format!("{} · {}", g.title, g.system.as_deref().unwrap_or_default()))
            .unwrap_or_default();
        v_flex()
            .gap_3()
            .child(format!(
                "ScreenScraper · {} · {}",
                b.metadata.media_review().0,
                title
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.input)))
                    .child(
                        Button::new("ss-query")
                            .label(t("library.art.search"))
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    ),
            )
            .child(
                Checkbox::new("ss-all-platforms")
                    .label(t("library.emulated.all_systems"))
                    .checked(self.all_systems)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.all_systems = *v;
                        this.search(cx);
                    })),
            )
            .when(self.busy, |v| v.child(Spinner::new()))
            .when_some(self.error.clone(), |v, e| v.child(e))
            .children(
                self.item
                    .candidates
                    .iter()
                    .take(8)
                    .enumerate()
                    .map(|(i, c)| {
                        let key = c.id;
                        Button::new(("ss-choice", i))
                            .label(format!("{} · {} · #{}", c.title, c.platform(), key))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.decide(Some(key), false, w, cx)
                            }))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("ss-ignore")
                            .label(t("manage.updates.ignore"))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.decide(None, false, w, cx)),
                            ),
                    )
                    .child(
                        Button::new("ss-next")
                            .label(t("library.lutris.next"))
                            .on_click(cx.listener(|this, _, w, cx| this.decide(None, true, w, cx))),
                    ),
            )
    }
}

#[gpui_kit::test]
fn screenscraper_review_advances_without_network(cx: &mut gpui_kit::TestAppContext) {
    let b = crate::ui_tests::start(cx);
    cx.update(crate::init);
    let a = GameId::new(Runner::Emulation, "nds/a");
    let second = GameId::new(Runner::Emulation, "nds/b");
    b.metadata.reset_media_match(second.clone());
    b.metadata.reset_media_match(a.clone());
    let (win, dialog) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |w, cx| {
            let item = b.metadata.media_review().1.unwrap();
            let input = labeled_input(t("library.art.search"), None, w, cx);
            cx.new(|_| ReviewDialog {
                item,
                input,
                all_systems: false,
                busy: false,
                error: None,
            })
        })
        .unwrap()
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _frame = w.draw(cx);
        dialog.update(cx, |d, cx| d.decide(None, true, w, cx));
        assert_eq!(dialog.read(cx).item.game, second);
        dialog.update(cx, |d, cx| d.decide(None, false, w, cx));
        assert_eq!(dialog.read(cx).item.game, a);
        assert_eq!(b.metadata.media_review().0, 1);
    });
}
