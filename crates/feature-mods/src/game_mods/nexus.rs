//! Nexus Mods: saving the user's API key and finding a mod's files from its
//! page link. `nxm://` links are installed through [`super::link`].

use irori_services_mods::ModsServiceExt as _;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, rems,
};
use irori_core::GameId;
use irori_mods::nexus::{self, ModFile, ModInfo, NexusUser, NxmLink, SearchPage};
use irori_ui::backend;
use irori_ui::components::{ModalShellSpec, Pill, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use super::helpers::Load;
use super::helpers::{notify_error, notify_success};
use super::{ModsPanel, btn_ghost, btn_outline, btn_primary, muted_sm, muted_xs, spawn_update};

const KEY_PAGE: &str = "https://www.nexusmods.com/settings/api-keys";

/// The Nexus Mods dialog of the panel's game.
pub(super) fn open_nexus_dialog(
    panel: Entity<ModsPanel>,
    game: GameId,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|cx| NexusDialog::new(panel, game, window, cx));
    open_modal_shell(
        ModalShellSpec::new("Nexus Mods".into(), 38.0),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

struct NexusDialog {
    panel: Entity<ModsPanel>,
    game: GameId,
    user: Load<Option<NexusUser>>,
    key: Entity<InputState>,
    link: Entity<InputState>,
    /// The game's Nexus Mods name, editable.
    domain: Entity<InputState>,
    query: Entity<InputState>,
    /// The last search and the offset of its page.
    results: Load<(SearchPage, u32)>,
    saving: bool,
    /// The mod whose files are listed.
    found: Load<(String, u64, ModInfo, Vec<ModFile>)>,
    handler_set: bool,
    _subscriptions: Vec<Subscription>,
}

fn on_enter(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<NexusDialog>,
    f: impl Fn(&mut NexusDialog, &mut Window, &mut Context<NexusDialog>) + 'static,
) -> Subscription {
    cx.subscribe_in(input, window, move |this, _, e, w, cx| {
        if matches!(e, InputEvent::PressEnter { .. }) {
            f(this, w, cx);
        }
    })
}

fn nexus_row(
    title: String,
    meta: SharedString,
    badge: Option<Pill>,
    trailing: AnyElement,
    cx: &App,
) -> AnyElement {
    surface_inset(cx)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_sm().child(title))
                .child(muted_xs(meta, cx).truncate()),
        )
        .when_some(badge, |r, p| r.child(p))
        .child(trailing)
        .into_any_element()
}

impl NexusDialog {
    fn new(
        panel: Entity<ModsPanel>,
        game: GameId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("game.mods.nexus_key_placeholder"))
                .masked(true)
        });
        let mut input = |ph: SharedString| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let link = input("https://www.nexusmods.com/…/mods/…".into());
        let domain = input("skyrimspecialedition".into());
        let query = input(t("game.mods.nexus_search_placeholder"));
        let subscriptions = vec![
            on_enter(&key, window, cx, Self::save_key),
            on_enter(&link, window, cx, Self::find),
            on_enter(&query, window, cx, |t, w, cx| t.search(0, w, cx)),
            on_enter(&domain, window, cx, |t, w, cx| t.search(0, w, cx)),
        ];
        let domain_game = game.clone();
        let (b1, b2) = (backend(cx), backend(cx));
        let domain_task = irori_ui::run(cx, async move { b1.mod_nexus_domain(&domain_game).await });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(domain) = domain_task.await
                && let Err(err) = this.update_in(cx, |this, w, cx| {
                    this.domain.update(cx, |d, cx| d.set_value(domain, w, cx));
                })
            {
                tracing::debug!(?err, "nexus view dropped before domain loaded");
            }
        })
        .detach();
        let user_task = irori_ui::state::run_infallible(cx, async move { b2.nexus_user().await });
        cx.spawn_in(window, async move |this, cx| {
            let user = user_task.await.flatten();
            if let Err(err) = this.update(cx, |this, cx| {
                this.user = Load::Ready(user);
                cx.notify();
            }) {
                tracing::debug!(?err, "nexus view dropped before user loaded");
            }
        })
        .detach();
        Self {
            panel,
            game,
            user: Load::Loading,
            key,
            link,
            domain,
            query,
            results: Load::Idle,
            saving: false,
            found: Load::Idle,
            handler_set: false,
            _subscriptions: subscriptions,
        }
    }

    fn run_unit(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        err_msg: SharedString,
        on_ok: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(()) => on_ok(this, w, cx),
                    Err(e) => notify_error(err_msg, &e, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "nexus view dropped before action completed");
            }
        })
        .detach();
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value().to_string();
        if key.trim().is_empty() || self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.set_nexus_key(key).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                this.saving = false;
                match result {
                    Ok(user) => {
                        this.user = Load::Ready(Some(user));
                        this.key.update(cx, |k, cx| k.set_value("", w, cx));
                    }
                    Err(e) => notify_error(t("game.mods.nexus_key_failed"), &e, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "nexus view dropped before saving key completed");
            }
        })
        .detach();
    }

    fn forget_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.forget_nexus_key().await });
        self.run_unit(
            task,
            t("game.mods.change_failed"),
            |this, _, _| {
                this.user = Load::Ready(None);
                this.found = Load::Idle;
            },
            window,
            cx,
        );
    }

    fn handle_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.handle_nxm_links().await });
        self.run_unit(
            task,
            t("game.mods.nexus_links_failed"),
            |this, w, cx| {
                this.handler_set = true;
                notify_success(t("game.mods.nexus_links_set"), w, cx);
            },
            window,
            cx,
        );
    }

    fn search(&mut self, offset: u32, window: &mut Window, cx: &mut Context<Self>) {
        let domain = self.domain.read(cx).value().trim().to_ascii_lowercase();
        let query = self.query.read(cx).value().to_string();
        if !nexus::is_domain(&domain) {
            self.results = Load::Failed(t("game.mods.nexus_bad_game"));
            cx.notify();
            return;
        }
        self.results = Load::Loading;
        cx.notify();
        let (b, id) = (backend(cx), self.game.clone());
        let task = irori_ui::run(cx, async move {
            let page = b.search_nexus(&domain, &query, offset).await?;
            if !page.mods.is_empty()
                && let Err(err) = b.set_mod_nexus_domain(&id, domain).await
            {
                tracing::debug!(?err, "failed to remember nexus domain");
            }
            Ok((page, offset))
        });
        spawn_update(task, window, cx, |this, res, _| {
            this.results = Load::from_result(res);
        });
    }

    fn open_mod(
        &mut self,
        domain: String,
        mod_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.found = Load::Loading;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (info, files) = b.nexus_mod(&domain, mod_id).await?;
            Ok((domain, mod_id, info, files))
        });
        spawn_update(task, window, cx, |this, res, _| {
            this.found = Load::from_result(res);
        });
    }

    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.link.read(cx).value().to_string();
        if let Some(link) = NxmLink::parse(&text) {
            self.install(link, window, cx);
            return;
        }
        let Some((domain, mod_id)) = nexus::parse_mod_url(&text) else {
            self.found = Load::Failed(t("game.mods.nexus_bad_link"));
            cx.notify();
            return;
        };
        self.open_mod(domain, mod_id, window, cx);
    }

    fn install(&mut self, link: NxmLink, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        self.panel.update(cx, |panel, cx| {
            panel.start_download(
                t("game.mods.nexus_downloading"),
                window,
                cx,
                move |b, id, progress| {
                    Box::pin(async move { b.install_nexus(&id, link, progress).await })
                },
            );
        });
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let domain = self.domain.read(cx).value().trim().to_ascii_lowercase();
        let c = UiColors::of(cx);
        let searching = matches!(self.results, Load::Loading);
        let search_btn = btn_outline("nexus-search", t("game.mods.nexus_search"))
            .icon(IconName::Search)
            .loading(searching)
            .disabled(searching)
            .on_click(cx.listener(|this, _, w, cx| this.search(0, w, cx)));

        let body: Option<AnyElement> = match &self.results {
            Load::Idle | Load::Loading => None,
            Load::Failed(e) => Some(
                div()
                    .text_sm()
                    .text_color(c.danger)
                    .child(e.clone())
                    .into_any_element(),
            ),
            Load::Ready((page, _)) if page.mods.is_empty() => {
                Some(muted_sm(t("game.mods.nexus_no_results"), cx).into_any_element())
            }
            Load::Ready((page, offset)) => {
                let rows =
                    v_flex()
                        .gap_1()
                        .children(page.mods.iter().enumerate().map(|(ix, m)| {
                            let (domain, mod_id) = (domain.clone(), m.mod_id);
                            let meta = t_args(
                                "game.mods.nexus_result_meta",
                                &[
                                    ("author", &m.author),
                                    ("downloads", &m.downloads.to_string()),
                                    ("endorsements", &m.endorsements.to_string()),
                                ],
                            );
                            let btn = btn_ghost(("nexus-result", ix), t("game.mods.nexus_files"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.open_mod(domain.clone(), mod_id, w, cx)
                                }))
                                .into_any_element();
                            nexus_row(m.name.clone(), meta, None, btn, cx)
                        }));
                let offset = *offset;
                let more = u64::from(offset) + u64::from(nexus::SEARCH_PAGE) < page.total;
                let page_btn = |id: &'static str, icon, tip, disabled, to| {
                    Button::new(id)
                        .xsmall()
                        .ghost()
                        .icon(icon)
                        .tooltip(tip)
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, w, cx| this.search(to, w, cx)))
                };
                let count = t_args(
                    "game.mods.nexus_results_count",
                    &[("count", &page.total.to_string())],
                );
                let pager = h_flex()
                    .gap_2()
                    .items_center()
                    .child(muted_xs(count, cx).flex_1().min_w_0())
                    .child(page_btn(
                        "nexus-prev",
                        IconName::ChevronLeft,
                        t("game.mods.nexus_previous"),
                        offset == 0,
                        offset.saturating_sub(nexus::SEARCH_PAGE),
                    ))
                    .child(page_btn(
                        "nexus-next",
                        IconName::ChevronRight,
                        t("game.mods.nexus_next"),
                        !more,
                        offset + nexus::SEARCH_PAGE,
                    ));
                Some(
                    v_flex()
                        .gap_2()
                        .child(max_h_scroll(
                            "nexus-results",
                            rems(16.),
                            div().w_full().child(rows),
                        ))
                        .child(pager)
                        .into_any_element(),
                )
            }
        };
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t("game.mods.nexus_search_label")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .w(rems(10.))
                            .flex_shrink_0()
                            .child(Input::new(&self.domain)),
                    )
                    .child(div().flex_1().min_w_0().child(Input::new(&self.query)))
                    .child(search_btn),
            )
            .children(body)
            .into_any_element()
    }

    fn render_key_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let get_btn = btn_ghost("nexus-key-page", t("game.mods.nexus_get_key"))
            .icon(IconName::ExternalLink)
            .on_click(|_, _, cx| cx.open_url(KEY_PAGE));
        let save_btn = btn_primary("nexus-key-save", t("game.mods.nexus_save_key"))
            .loading(self.saving)
            .disabled(self.saving)
            .on_click(cx.listener(|this, _, w, cx| this.save_key(w, cx)));
        v_flex()
            .gap_3()
            .child(muted_sm(t("game.mods.nexus_key_help"), cx))
            .child(Input::new(&self.key))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(get_btn)
                    .child(save_btn),
            )
            .into_any_element()
    }

    fn render_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let premium = self
            .user
            .ready()
            .and_then(Option::as_ref)
            .is_some_and(|u| u.is_premium);
        let busy = self.panel.read(cx).is_busy();
        Some(match &self.found {
            Load::Idle => return None,
            Load::Loading => muted_sm(t("game.mods.loading"), cx).into_any_element(),
            Load::Failed(e) => div()
                .text_sm()
                .text_color(c.danger)
                .child(e.clone())
                .into_any_element(),
            Load::Ready((domain, mod_id, info, files)) => {
                let rows = v_flex().gap_1().children(
                    files
                        .iter()
                        .filter(|f| f.is_current())
                        .take(40)
                        .enumerate()
                        .map(|(ix, f)| {
                            let link = NxmLink {
                                domain: domain.clone(),
                                mod_id: *mod_id,
                                file_id: f.file_id,
                                key: None,
                                expires: None,
                            };
                            let site = format!(
                                "https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files&file_id={}",
                                f.file_id
                            );
                            let meta: SharedString = [
                                (!f.version.is_empty()).then(|| format!("v{}", f.version)),
                                Some(irori_core::util::format_bytes(f.size_bytes)),
                            ]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" · ")
                            .into();
                            let badge = (f.category == "MAIN")
                                .then(|| Pill::neutral(t("game.mods.nexus_main")));
                            let btn = if premium {
                                btn_outline(("nexus-install", ix), t("game.mods.install"))
                                    .icon(IconName::Download)
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.install(link.clone(), w, cx)
                                    }))
                                    .into_any_element()
                            } else {
                                btn_ghost(("nexus-site", ix), t("game.mods.nexus_on_site"))
                                    .icon(IconName::ExternalLink)
                                    .on_click(move |_, _, cx| cx.open_url(&site))
                                    .into_any_element()
                            };
                            nexus_row(f.name.clone(), meta, badge, btn, cx)
                        }),
                );
                v_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(div().font_semibold().child(info.name.clone()))
                            .when(!info.summary.is_empty(), |col| {
                                col.child(muted_xs(info.summary.clone(), cx))
                            }),
                    )
                    .when(!premium, |col| {
                        col.child(muted_xs(t("game.mods.nexus_free_note"), cx))
                    })
                    .child(max_h_scroll(
                        "nexus-files",
                        rems(20.),
                        div().w_full().child(rows),
                    ))
                    .into_any_element()
            }
        })
    }
}

impl Render for NexusDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (files, search) = (self.render_files(cx), self.render_search(cx));
        let user = match &self.user {
            Load::Ready(u) => u.clone(),
            _ => return v_flex().child(muted_sm(t("game.mods.loading"), cx)),
        };
        let Some(user) = user else {
            return v_flex().child(self.render_key_form(cx));
        };
        let tier = if user.is_premium {
            Pill::tonal("Premium".into(), PillTone::Info)
        } else {
            Pill::neutral(t("game.mods.nexus_free"))
        };
        let handler_row = irori_services_mods::mods::can_handle_nxm_links().then(|| {
            let label = if self.handler_set {
                t("game.mods.nexus_links_done")
            } else {
                t("game.mods.nexus_links_button")
            };
            h_flex()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(UiColors::of(cx).hairline)
                .items_center()
                .child(
                    muted_xs(t("game.mods.nexus_links_help"), cx)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    btn_outline("nexus-handler", label)
                        .xsmall()
                        .disabled(self.handler_set)
                        .on_click(cx.listener(|this, _, w, cx| this.handle_links(w, cx))),
                )
        });
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(t_args("game.mods.nexus_signed_in", &[("name", &user.name)])),
                    )
                    .child(tier)
                    .child(
                        btn_ghost("nexus-forget", t("game.mods.nexus_forget"))
                            .xsmall()
                            .on_click(cx.listener(|this, _, w, cx| this.forget_key(w, cx))),
                    ),
            )
            .child(search)
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(t("game.mods.nexus_link_label")))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(&self.link)))
                            .child(
                                btn_outline("nexus-find", t("game.mods.nexus_find"))
                                    .on_click(cx.listener(|this, _, w, cx| this.find(w, cx))),
                            ),
                    ),
            )
            .children(files)
            .children(handler_row)
    }
}
