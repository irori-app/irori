//! Steam Workshop tab inside `Game Page > Mods` (shown for Steam games with
//! `has_workshop` when optional Aurelia support is enabled and available).

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::util::format_bytes;
use irori_core::{AureliaAuthRequired, AureliaUnavailable, GameId};
use irori_services_mods::workshop::{WorkshopCard, WorkshopPage};
use irori_services_mods::{ModsServiceExt as _, StoreModSort};
use irori_ui::backend;
use irori_ui::components::{CapsuleTab, CapsuleTabs, Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::helpers::{notify_error, notify_success};
use super::{btn_outline, btn_primary, muted_sm, muted_xs, spawn_update};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModsTab {
    #[default]
    Installed,
    Workshop,
}

pub(super) fn render_mods_tab_bar(tab: ModsTab, cx: &mut Context<super::ModsPanel>) -> CapsuleTabs {
    CapsuleTabs::new("game-mods-source-tabs")
        .selected_index(usize::from(tab == ModsTab::Workshop))
        .children([
            CapsuleTab::new(t("game.mods.tab.installed")).icon(IconName::Layers),
            CapsuleTab::new(t("game.mods.tab.workshop")).icon(IconName::Puzzle),
        ])
        .on_click(cx.listener(|this, ix: &usize, w, cx| {
            this.tab = if *ix == 1 {
                ModsTab::Workshop
            } else {
                ModsTab::Installed
            };
            if this.tab == ModsTab::Workshop {
                this.ensure_workshop(w, cx);
            }
            cx.notify();
        }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WorkshopScope {
    #[default]
    Browse,
    Subscribed,
}

enum LoadState {
    Idle,
    Loading,
    Ready(WorkshopPage),
    AureliaUnavailable,
    Failed {
        message: SharedString,
        auth_required: bool,
    },
}

pub(super) struct WorkshopPanel {
    id: GameId,
    scope: WorkshopScope,
    query: String,
    search_input: Entity<InputState>,
    state: LoadState,
    busy_item: Option<u64>,
    _subs: Vec<Subscription>,
}

impl WorkshopPanel {
    pub(super) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("game.mods.workshop.search_placeholder"))
        });
        let sub = cx.subscribe_in(
            &search_input,
            window,
            |this, state, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.load(w, cx);
                    }
                }
            },
        );
        Self {
            id,
            scope: WorkshopScope::Browse,
            query: String::new(),
            search_input,
            state: LoadState::Idle,
            busy_item: None,
            _subs: vec![sub],
        }
    }

    pub(super) fn ensure_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, LoadState::Idle) {
            self.load(window, cx);
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !backend(cx).supports_steam_workshop(&self.id, false) {
            self.state = LoadState::AureliaUnavailable;
            cx.notify();
            return;
        }
        self.state = LoadState::Loading;
        cx.notify();
        let (b, id, scope, query) = (backend(cx), self.id.clone(), self.scope, self.query.clone());
        let task = irori_ui::run(cx, async move {
            match scope {
                WorkshopScope::Browse => {
                    b.workshop_browse(&id, &query, StoreModSort::Popular, "*")
                        .await
                }
                WorkshopScope::Subscribed => {
                    let items = b.workshop_subscribed(&id).await?;
                    let total = items.len() as u32;
                    Ok(WorkshopPage {
                        items,
                        total,
                        next_cursor: String::new(),
                    })
                }
            }
        });
        spawn_update(task, window, cx, |this, res, _| {
            this.state = match res {
                Ok(page) => LoadState::Ready(page),
                Err(e) if AureliaUnavailable::is(&e) => LoadState::AureliaUnavailable,
                Err(e) => LoadState::Failed {
                    auth_required: AureliaAuthRequired::of(&e).is_some(),
                    message: format!("{e:#}").into(),
                },
            };
        });
    }

    fn set_subscription(
        &mut self,
        item_id: u64,
        title: String,
        subscribe: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_item.is_some() {
            return;
        }
        self.busy_item = Some(item_id);
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            if subscribe {
                b.workshop_subscribe_and_install(&id, item_id).await
            } else {
                b.workshop_unsubscribe(&id, item_id).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match res {
                    Ok(()) => {
                        if let LoadState::Ready(page) = &mut this.state {
                            if !subscribe && this.scope == WorkshopScope::Subscribed {
                                page.items.retain(|i| i.id != item_id);
                            } else if let Some(item) =
                                page.items.iter_mut().find(|i| i.id == item_id)
                            {
                                item.subscribed = subscribe;
                                item.installed = subscribe;
                            }
                        }
                        let msg = if subscribe {
                            t_args(
                                "game.mods.workshop.subscribed_notice",
                                &[("name", title.as_str())],
                            )
                        } else {
                            t_args(
                                "game.mods.workshop.unsubscribed_notice",
                                &[("name", title.as_str())],
                            )
                        };
                        notify_success(msg, w, cx);
                    }
                    Err(e) => {
                        let msg = if subscribe {
                            t("game.mods.workshop.subscribe_failed")
                        } else {
                            t("game.mods.workshop.unsubscribe_failed")
                        };
                        notify_error(msg, &e, w, cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "workshop view dropped before subscribe completed");
            }
        })
        .detach();
    }

    fn render_row(&self, item: &WorkshopCard, cx: &mut Context<Self>) -> AnyElement {
        let (item_id, title, sub) = (item.id, item.title.clone(), item.subscribed);
        let meta = if item.file_size > 0 {
            format!("{} · {}", item.author, format_bytes(item.file_size))
        } else {
            item.author.clone()
        };
        let btn = if sub {
            btn_outline(
                ("game-ws-unsub", item_id),
                t("game.mods.workshop.unsubscribe"),
            )
            .icon(IconName::Trash)
        } else {
            btn_primary(
                ("game-ws-sub", item_id),
                t("game.mods.workshop.subscribe_install"),
            )
            .icon(IconName::Download)
        }
        .loading(self.busy_item == Some(item_id))
        .disabled(self.busy_item.is_some())
        .on_click(cx.listener(move |this, _, w, cx| {
            this.set_subscription(item_id, title.clone(), !sub, w, cx);
        }));

        surface_box(cx)
            .flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .p_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(14.))
                    .gap_0p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .child(item.title.clone()),
                            )
                            .when(item.installed, |r| {
                                r.child(Pill::tonal(
                                    t("game.mods.workshop.installed_badge"),
                                    PillTone::Success,
                                ))
                            }),
                    )
                    .child(muted_xs(meta, cx).truncate())
                    .when(!item.summary.is_empty(), |col| {
                        col.child(muted_xs(item.summary.clone(), cx).line_clamp(2))
                    }),
            )
            .child(btn)
            .into_any_element()
    }
}

impl Render for WorkshopPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = UiColors::of(cx).muted;
        let tabs = CapsuleTabs::new("game-workshop-scope")
            .selected_index(usize::from(self.scope == WorkshopScope::Subscribed))
            .children([
                CapsuleTab::new(t("game.mods.workshop.browse")),
                CapsuleTab::new(t("game.mods.workshop.subscribed")),
            ])
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                let next = if *ix == 1 {
                    WorkshopScope::Subscribed
                } else {
                    WorkshopScope::Browse
                };
                if this.scope != next {
                    this.scope = next;
                    this.load(w, cx);
                }
            }));

        let toolbar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(self.scope == WorkshopScope::Browse, |row| {
                        row.child(
                            div().w(rems(18.)).child(
                                Input::new(&self.search_input)
                                    .px_3()
                                    .prefix(Icon::new(IconName::Search).xsmall().text_color(muted))
                                    .cleanable(true)
                                    .rounded_full(),
                            ),
                        )
                    })
                    .child(tabs),
            )
            .child(
                btn_outline("game-workshop-refresh", t("game.mods.workshop.refresh"))
                    .icon(IconName::RefreshCw)
                    .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
            );

        let body: AnyElement = match &self.state {
            LoadState::Idle | LoadState::Loading => muted_sm(t("game.mods.workshop.loading"), cx)
                .py_4()
                .into_any_element(),
            LoadState::AureliaUnavailable => {
                let c = UiColors::of(cx);
                return surface_box(cx)
                    .w_full()
                    .items_start()
                    .gap_2p5()
                    .p_5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Puzzle).small().text_color(c.primary))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(t("game.mods.workshop.aurelia_title")),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t("game.mods.workshop.aurelia_desc")),
                    )
                    .child(
                        btn_primary(
                            "game-workshop-enable-aurelia",
                            t("game.mods.workshop.enable_aurelia"),
                        )
                        .icon(IconName::Settings)
                        .on_click(|_, w, cx| {
                            irori_ui::hooks::open_steam_store(w, cx);
                        }),
                    )
                    .into_any_element();
            }
            LoadState::Failed {
                message: err,
                auth_required,
            } => {
                let login = auth_required.then(|| {
                    btn_primary(
                        "game-workshop-aurelia-login",
                        t("game.aurelia.login_button"),
                    )
                    .icon(IconName::LogIn)
                    .on_click(|_, w, cx| irori_ui::hooks::open_aurelia_login(w, cx))
                });
                let retry = btn_outline("game-workshop-retry", t("game.common.retry"))
                    .on_click(cx.listener(|this, _, w, cx| this.load(w, cx)));
                v_flex()
                    .gap_2()
                    .child(Alert::error("game-workshop-error", err.clone()))
                    .child(h_flex().items_center().gap_2().children(login).child(retry))
                    .into_any_element()
            }
            LoadState::Ready(page) if page.items.is_empty() => muted_sm(
                match self.scope {
                    WorkshopScope::Browse => t("game.mods.workshop.empty_browse"),
                    WorkshopScope::Subscribed => t("game.mods.workshop.empty_subscribed"),
                },
                cx,
            )
            .py_6()
            .into_any_element(),
            LoadState::Ready(page) => v_flex()
                .w_full()
                .gap_2()
                .children(page.items.iter().map(|i| self.render_row(i, cx)))
                .into_any_element(),
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}
