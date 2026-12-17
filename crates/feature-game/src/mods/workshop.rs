//! Steam Workshop tab inside `Game Page > Mods` (shown for Steam games with
//! `has_workshop` when optional Aurelia support is enabled and available).

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px, rems,
};
use irori_core::util::format_bytes;
use irori_core::{AureliaAuthRequired, AureliaUnavailable, GameId};
use irori_services::StoreModSort;
use irori_services::workshop::{WorkshopCard, WorkshopPage};
use irori_ui::backend;
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::{t, t_args};

use crate::ops::{notify_error, notify_success};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModsTab {
    #[default]
    Installed,
    Workshop,
}

pub(super) fn render_mods_tab_bar(tab: ModsTab, cx: &mut Context<super::ModsPanel>) -> CapsuleTabs {
    CapsuleTabs::new("game-mods-source-tabs")
        .selected_index(match tab {
            ModsTab::Installed => 0,
            ModsTab::Workshop => 1,
        })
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
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.query = state.read(cx).value().to_string();
                    this.load(w, cx);
                } else if matches!(e, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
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
        let b = backend(cx);
        let id = self.id.clone();
        let scope = self.scope;
        let query = self.query.clone();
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
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                this.state = match res {
                    Ok(page) => LoadState::Ready(page),
                    Err(e) if AureliaUnavailable::is(&e) => LoadState::AureliaUnavailable,
                    Err(e) => LoadState::Failed {
                        auth_required: AureliaAuthRequired::of(&e).is_some(),
                        message: format!("{e:#}").into(),
                    },
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn subscribe_and_install(
        &mut self,
        item_id: u64,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_item.is_some() {
            return;
        }
        self.busy_item = Some(item_id);
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.workshop_subscribe_and_install(&id, item_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match res {
                    Ok(()) => {
                        if let LoadState::Ready(page) = &mut this.state
                            && let Some(item) = page.items.iter_mut().find(|i| i.id == item_id)
                        {
                            item.subscribed = true;
                            item.installed = true;
                        }
                        notify_success(
                            w,
                            cx,
                            t_args(
                                "game.mods.workshop.subscribed_notice",
                                &[("name", title.as_str())],
                            ),
                        );
                    }
                    Err(e) => notify_error(w, cx, t("game.mods.workshop.subscribe_failed"), &e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unsubscribe(
        &mut self,
        item_id: u64,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_item.is_some() {
            return;
        }
        self.busy_item = Some(item_id);
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(
            cx,
            async move { b.workshop_unsubscribe(&id, item_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match res {
                    Ok(()) => {
                        if let LoadState::Ready(page) = &mut this.state {
                            if this.scope == WorkshopScope::Subscribed {
                                page.items.retain(|i| i.id != item_id);
                            } else if let Some(item) =
                                page.items.iter_mut().find(|i| i.id == item_id)
                            {
                                item.subscribed = false;
                                item.installed = false;
                            }
                        }
                        notify_success(
                            w,
                            cx,
                            t_args(
                                "game.mods.workshop.unsubscribed_notice",
                                &[("name", title.as_str())],
                            ),
                        );
                    }
                    Err(e) => notify_error(w, cx, t("game.mods.workshop.unsubscribe_failed"), &e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_row(&self, item: &WorkshopCard, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let busy = self.busy_item == Some(item.id);
        let any_busy = self.busy_item.is_some();
        let item_id = item.id;
        let title = item.title.clone();
        let size_text = (item.file_size > 0).then(|| format_bytes(item.file_size));

        let btn = if item.subscribed {
            Button::new(("game-ws-unsub", item_id))
                .small()
                .outline()
                .rounded(px(999.))
                .icon(IconName::Trash)
                .label(t("game.mods.workshop.unsubscribe"))
                .loading(busy)
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.unsubscribe(item_id, title.clone(), w, cx);
                }))
        } else {
            Button::new(("game-ws-sub", item_id))
                .small()
                .primary()
                .rounded(px(999.))
                .icon(IconName::Download)
                .label(t("game.mods.workshop.subscribe_install"))
                .loading(busy)
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.subscribe_and_install(item_id, title.clone(), w, cx);
                }))
        };

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .p_3()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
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
                                r.child(
                                    Tag::success()
                                        .small()
                                        .child(t("game.mods.workshop.installed_badge")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(match size_text {
                                Some(sz) => format!("{} · {sz}", item.author),
                                None => item.author.clone(),
                            }),
                    )
                    .when(!item.summary.is_empty(), |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .line_clamp(2)
                                .child(item.summary.clone()),
                        )
                    }),
            )
            .child(btn)
            .into_any_element()
    }
}

impl Render for WorkshopPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let tabs = CapsuleTabs::new("game-workshop-scope")
            .selected_index(match self.scope {
                WorkshopScope::Browse => 0,
                WorkshopScope::Subscribed => 1,
            })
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
                Button::new("game-workshop-refresh")
                    .small()
                    .outline()
                    .rounded(px(999.))
                    .icon(IconName::RefreshCw)
                    .label(t("game.mods.workshop.refresh"))
                    .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
            );

        let body: AnyElement = match &self.state {
            LoadState::Idle | LoadState::Loading => div()
                .py_4()
                .text_sm()
                .text_color(muted)
                .child(t("game.mods.workshop.loading"))
                .into_any_element(),
            LoadState::AureliaUnavailable => {
                let theme = cx.theme();
                return v_flex()
                    .w_full()
                    .items_start()
                    .gap_2p5()
                    .p_5()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Puzzle)
                                    .small()
                                    .text_color(theme.primary),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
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
                        Button::new("game-workshop-enable-aurelia")
                            .small()
                            .primary()
                            .rounded(px(999.))
                            .icon(IconName::Settings)
                            .label(t("game.mods.workshop.enable_aurelia"))
                            .on_click(|_, w, cx| {
                                irori_ui::hooks::open_steam_store(w, cx);
                            }),
                    )
                    .into_any_element();
            }
            LoadState::Failed {
                message: err,
                auth_required,
            } => v_flex()
                .gap_2()
                .child(Alert::error("game-workshop-error", err.clone()))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .when(*auth_required, |row| {
                            row.child(
                                Button::new("game-workshop-aurelia-login")
                                    .small()
                                    .primary()
                                    .rounded(px(999.))
                                    .icon(IconName::LogIn)
                                    .label(t("game.aurelia.login_button"))
                                    .on_click(|_, w, cx| {
                                        irori_ui::hooks::open_aurelia_login(w, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new("game-workshop-retry")
                                .small()
                                .outline()
                                .rounded(px(999.))
                                .label(t("game.common.retry"))
                                .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
                        ),
                )
                .into_any_element(),
            LoadState::Ready(page) if page.items.is_empty() => div()
                .py_6()
                .text_sm()
                .text_color(muted)
                .child(match self.scope {
                    WorkshopScope::Browse => t("game.mods.workshop.empty_browse"),
                    WorkshopScope::Subscribed => t("game.mods.workshop.empty_subscribed"),
                })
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
