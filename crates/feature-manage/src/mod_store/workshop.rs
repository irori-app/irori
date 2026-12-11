//! Steam Workshop tab inside `Stores > Mods` (powered by optional Aurelia).
//!
//! Shown when the selected game is a Steam game with Workshop support
//! (`has_workshop`) and Aurelia is enabled and available.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Subscription, Window, div, rems,
};
use irori_core::GameId;
use irori_core::util::format_bytes;
use irori_services::workshop::{WorkshopCard, WorkshopPage};
use irori_services::{StoreModSort, format_compact_count};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;
use irori_ui::{backend, run};

use crate::common::{
    capsule_input, card, notify_error, notify_success, segmented_pill, segmented_track,
};

use super::ui;

pub(super) fn render_sub_tabs(
    sub_view: super::ModStoreSubView,
    installed_count: usize,
    show_workshop: bool,
    has_backdrop: bool,
    cx: &mut Context<super::ModStoreSection>,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let effective_view = if sub_view == super::ModStoreSubView::Workshop && !show_workshop {
        super::ModStoreSubView::Catalog
    } else {
        sub_view
    };

    let mut track = segmented_track(cx)
        .id("mod-store-sub-tabs")
        .when(has_backdrop, |el| el.bg(theme.background.opacity(0.60)))
        .child(
            segmented_pill(
                "mod-store-sub-tab-catalog",
                effective_view == super::ModStoreSubView::Catalog,
                primary,
                cx,
            )
            .child(Icon::new(IconName::Store).xsmall())
            .child(t("manage.mod_store.tab.catalog"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sub_view = super::ModStoreSubView::Catalog;
                cx.notify();
            })),
        )
        .child(
            segmented_pill(
                "mod-store-sub-tab-installed",
                effective_view == super::ModStoreSubView::Installed,
                primary,
                cx,
            )
            .child(Icon::new(IconName::Layers).xsmall())
            .child(t_args(
                "manage.mod_store.tab.installed",
                &[("count", &installed_count.to_string())],
            ))
            .on_click(cx.listener(|this, _, w, cx| {
                this.sub_view = super::ModStoreSubView::Installed;
                this.load_installed(w, cx);
                cx.notify();
            })),
        )
        .child(
            segmented_pill(
                "mod-store-sub-tab-config",
                effective_view == super::ModStoreSubView::Config,
                primary,
                cx,
            )
            .child(Icon::new(IconName::SlidersHorizontal).xsmall())
            .child(t("manage.mod_store.tab.config"))
            .on_click(cx.listener(|this, _, w, cx| {
                this.sub_view = super::ModStoreSubView::Config;
                this.load_configs(w, cx);
                cx.notify();
            })),
        );

    if show_workshop {
        track = track.child(
            segmented_pill(
                "mod-store-sub-tab-workshop",
                effective_view == super::ModStoreSubView::Workshop,
                primary,
                cx,
            )
            .child(Icon::new(IconName::Puzzle).xsmall())
            .child(t("manage.mod_store.tab.workshop"))
            .on_click(cx.listener(|this, _, w, cx| {
                this.sub_view = super::ModStoreSubView::Workshop;
                this.workshop.update(cx, |ws, cx| ws.ensure_loaded(w, cx));
                cx.notify();
            })),
        );
    }

    track.into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WorkshopFilter {
    #[default]
    Browse,
    Subscribed,
}

enum WorkshopLoad {
    Idle,
    Loading,
    Ready(WorkshopPage),
    Failed(SharedString),
}

pub(super) struct WorkshopTab {
    game_id: Option<GameId>,
    filter: WorkshopFilter,
    query: String,
    search_input: Entity<InputState>,
    state: WorkshopLoad,
    loading_more: bool,
    busy_item: Option<u64>,
    _subs: Vec<Subscription>,
}

impl WorkshopTab {
    pub(super) fn new(
        initial_game: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.mod_store.workshop.search_placeholder"))
        });
        let sub = cx.subscribe_in(
            &search_input,
            window,
            |this, state, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.query = state.read(cx).value().to_string();
                    this.load("*", false, w, cx);
                } else if matches!(e, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                }
            },
        );
        Self {
            game_id: initial_game,
            filter: WorkshopFilter::Browse,
            query: String::new(),
            search_input,
            state: WorkshopLoad::Idle,
            loading_more: false,
            busy_item: None,
            _subs: vec![sub],
        }
    }

    pub(super) fn set_game(
        &mut self,
        game_id: Option<GameId>,
        load_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.game_id != game_id {
            self.game_id = game_id;
            self.state = WorkshopLoad::Idle;
            self.busy_item = None;
        }
        if load_now {
            self.load("*", false, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn ensure_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, WorkshopLoad::Idle) {
            self.load("*", false, window, cx);
        }
    }

    fn load(&mut self, cursor: &str, append: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.game_id.clone() else {
            return;
        };
        if append {
            self.loading_more = true;
        } else {
            self.state = WorkshopLoad::Loading;
        }
        cx.notify();

        let b = backend(cx);
        let filter = self.filter;
        let query = self.query.clone();
        let cursor = cursor.to_string();
        let task = run(cx, async move {
            match filter {
                WorkshopFilter::Browse => {
                    b.workshop_browse(&id, &query, StoreModSort::Popular, &cursor)
                        .await
                }
                WorkshopFilter::Subscribed => {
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
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.loading_more = false;
                match result {
                    Ok(mut page) => {
                        if append && let WorkshopLoad::Ready(existing) = &mut this.state {
                            existing.items.append(&mut page.items);
                            existing.total = page.total;
                            existing.next_cursor = page.next_cursor;
                        } else {
                            this.state = WorkshopLoad::Ready(page);
                        }
                    }
                    Err(e) => {
                        if !append {
                            this.state = WorkshopLoad::Failed(format!("{e:#}").into());
                        }
                    }
                }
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
        let Some(id) = self.game_id.clone() else {
            return;
        };
        if self.busy_item.is_some() {
            return;
        }
        self.busy_item = Some(item_id);
        cx.notify();
        let b = backend(cx);
        let task = run(cx, async move {
            b.workshop_subscribe_and_install(&id, item_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match result {
                    Ok(()) => {
                        if let WorkshopLoad::Ready(page) = &mut this.state
                            && let Some(card) = page.items.iter_mut().find(|c| c.id == item_id)
                        {
                            card.subscribed = true;
                            card.installed = true;
                        }
                        notify_success(
                            t_args(
                                "manage.mod_store.workshop.subscribed_notice",
                                &[("name", title.as_str())],
                            ),
                            w,
                            cx,
                        );
                    }
                    Err(e) => {
                        notify_error(t("manage.mod_store.workshop.subscribe_failed"), &e, w, cx)
                    }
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
        let Some(id) = self.game_id.clone() else {
            return;
        };
        if self.busy_item.is_some() {
            return;
        }
        self.busy_item = Some(item_id);
        cx.notify();
        let b = backend(cx);
        let task = run(
            cx,
            async move { b.workshop_unsubscribe(&id, item_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match result {
                    Ok(()) => {
                        if let WorkshopLoad::Ready(page) = &mut this.state {
                            if this.filter == WorkshopFilter::Subscribed {
                                page.items.retain(|c| c.id != item_id);
                            } else if let Some(c) = page.items.iter_mut().find(|c| c.id == item_id)
                            {
                                c.subscribed = false;
                                c.installed = false;
                            }
                        }
                        notify_success(
                            t_args(
                                "manage.mod_store.workshop.unsubscribed_notice",
                                &[("name", title.as_str())],
                            ),
                            w,
                            cx,
                        );
                    }
                    Err(e) => {
                        notify_error(t("manage.mod_store.workshop.unsubscribe_failed"), &e, w, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_card(&self, item: &WorkshopCard, cx: &mut Context<Self>) -> AnyElement {
        let (muted, radius, thumb_bg, success) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.radius,
                theme.muted.opacity(0.4),
                theme.success,
            )
        };
        let hairline = hairline_color(cx);
        let busy = self.busy_item == Some(item.id);
        let any_busy = self.busy_item.is_some();
        let item_id = item.id;
        let title = item.title.clone();
        let subs_text = format_compact_count(item.subscriptions as u64);
        let size_text = (item.file_size > 0).then(|| format_bytes(item.file_size));

        let thumb = item
            .preview_url
            .as_deref()
            .and_then(|u| art_img(u, 360, false, cx));

        let action_btn = if item.subscribed {
            Button::new(("workshop-unsub", item_id))
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Trash)
                .label(t("manage.mod_store.workshop.unsubscribe"))
                .loading(busy)
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.unsubscribe(item_id, title.clone(), w, cx);
                }))
        } else {
            Button::new(("workshop-sub", item_id))
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Download)
                .label(t("manage.mod_store.workshop.subscribe_install"))
                .loading(busy)
                .disabled(any_busy)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.subscribe_and_install(item_id, title.clone(), w, cx);
                }))
        };

        card(cx)
            .w_full()
            .p_3()
            .gap_2p5()
            .child(
                div()
                    .w_full()
                    .h(rems(8.5))
                    .rounded(radius)
                    .overflow_hidden()
                    .bg(thumb_bg)
                    .child(match thumb {
                        Some(img) => img
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                        None => div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Puzzle).large().text_color(muted))
                            .into_any_element(),
                    }),
            )
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(t_args(
                        "manage.mod_store.by_author",
                        &[("author", item.author.as_str())],
                    ))),
            )
            .when(!item.summary.is_empty(), |col| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .line_clamp(2)
                        .child(item.summary.clone()),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(ui::neutral_badge(
                                subs_text,
                                Some(IconName::Download),
                                false,
                                cx,
                            ))
                            .when_some(size_text, |r, sz| {
                                r.child(ui::neutral_badge(sz, None, true, cx))
                            })
                            .when(item.installed, |r| {
                                r.child(ui::tonal_badge(
                                    t("manage.mod_store.installed_badge"),
                                    success,
                                    Some(IconName::Check),
                                    cx,
                                ))
                            }),
                    )
                    .child(action_btn),
            )
            .into_any_element()
    }
}

impl Render for WorkshopTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let hairline = hairline_color(cx);

        let filter_tabs = segmented_track(cx)
            .id("workshop-filter-tabs")
            .child(
                segmented_pill(
                    "workshop-filter-browse",
                    self.filter == WorkshopFilter::Browse,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.workshop.browse"))
                .on_click(cx.listener(|this, _, w, cx| {
                    if this.filter != WorkshopFilter::Browse {
                        this.filter = WorkshopFilter::Browse;
                        this.load("*", false, w, cx);
                    }
                })),
            )
            .child(
                segmented_pill(
                    "workshop-filter-subscribed",
                    self.filter == WorkshopFilter::Subscribed,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.workshop.subscribed"))
                .on_click(cx.listener(|this, _, w, cx| {
                    if this.filter != WorkshopFilter::Subscribed {
                        this.filter = WorkshopFilter::Subscribed;
                        this.load("*", false, w, cx);
                    }
                })),
            );

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(muted)
            .into_any_element();
        let controls = h_flex()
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
                    .child(filter_tabs)
                    .when(self.filter == WorkshopFilter::Browse, |row| {
                        row.child(div().w(rems(22.0)).child(capsule_input(
                            &self.search_input,
                            Some(search_icon),
                            true,
                            true,
                            window,
                            cx,
                        )))
                    }),
            )
            .child(
                Button::new("workshop-refresh")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.mod_store.workshop.refresh"))
                    .on_click(cx.listener(|this, _, w, cx| this.load("*", false, w, cx))),
            );

        let vp_w: f32 = window.viewport_size().width.into();
        let cols = if vp_w >= 1450.0 {
            3
        } else if vp_w >= 860.0 {
            2
        } else {
            1
        };

        let content: AnyElement = match &self.state {
            WorkshopLoad::Idle | WorkshopLoad::Loading => div()
                .w_full()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
                .text_sm()
                .text_color(muted)
                .child(t("manage.mod_store.workshop.loading"))
                .into_any_element(),
            WorkshopLoad::Failed(err) => {
                let retry = Button::new("workshop-retry")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.mod_store.workshop.retry"))
                    .on_click(cx.listener(|this, _, w, cx| this.load("*", false, w, cx)))
                    .into_any_element();
                ui::status_banner(
                    "workshop-error",
                    IconName::CircleX,
                    theme.danger,
                    err.clone(),
                    Some(retry),
                    cx,
                )
            }
            WorkshopLoad::Ready(page) if page.items.is_empty() => div()
                .w_full()
                .p_6()
                .rounded(theme.radius_lg)
                .bg(theme.secondary)
                .border_1()
                .border_color(hairline)
                .text_sm()
                .text_color(muted)
                .child(match self.filter {
                    WorkshopFilter::Browse => t("manage.mod_store.workshop.empty_browse"),
                    WorkshopFilter::Subscribed => t("manage.mod_store.workshop.empty_subscribed"),
                })
                .into_any_element(),
            WorkshopLoad::Ready(page) => {
                let mut rows = v_flex().w_full().gap_3();
                for chunk in page.items.chunks(cols) {
                    let mut row = h_flex().w_full().items_stretch().gap_3();
                    for item in chunk {
                        row = row.child(div().flex_1().min_w_0().child(self.render_card(item, cx)));
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().flex_1().min_w_0());
                    }
                    rows = rows.child(row);
                }
                let next_cursor = page.next_cursor.clone();
                let can_more = self.filter == WorkshopFilter::Browse
                    && !next_cursor.is_empty()
                    && next_cursor != "*"
                    && (page.items.len() as u32) < page.total;
                if can_more {
                    rows = rows.child(
                        h_flex().justify_center().pt_2().child(
                            Button::new("workshop-load-more")
                                .small()
                                .outline()
                                .rounded_full()
                                .icon(IconName::ChevronDown)
                                .label(t("manage.mod_store.load_more"))
                                .loading(self.loading_more)
                                .disabled(self.loading_more)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.load(&next_cursor, true, w, cx);
                                })),
                        ),
                    );
                }
                rows.into_any_element()
            }
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(controls)
            .child(content)
            .into_any_element()
    }
}
