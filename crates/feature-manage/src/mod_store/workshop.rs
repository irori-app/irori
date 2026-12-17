//! Steam Workshop tab inside `Stores > Mods` (powered by optional Aurelia).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, UniformListScrollHandle, Window, div, rems, uniform_list,
};
use irori_core::util::format_bytes;
use irori_core::{AureliaAuthRequired, GameId};
use irori_services::workshop::{WorkshopCard, WorkshopPage};
use irori_services::{StoreModSort, format_compact_count};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, run};

use crate::common::{
    cap_btn, capsule_input, card, muted_xs, notify_error, notify_success, row_between,
    segmented_pill, segmented_track, title_sm,
};

use super::ui;

const WORKSHOP_CARD_HEIGHT_REM: f32 = 19.5;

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
    Failed {
        message: SharedString,
        auth_required: bool,
    },
}

pub(super) struct WorkshopTab {
    game_id: Option<GameId>,
    filter: WorkshopFilter,
    query: String,
    search_input: Entity<InputState>,
    state: WorkshopLoad,
    loading_more: bool,
    busy_item: Option<u64>,
    load_gen: u64,
    scroll: UniformListScrollHandle,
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
            load_gen: 0,
            scroll: UniformListScrollHandle::new(),
            _subs: vec![sub],
        }
    }

    pub(super) fn clear_cache(&mut self, cx: &mut Context<Self>) {
        self.load_gen = self.load_gen.wrapping_add(1);
        self.state = WorkshopLoad::Idle;
        self.loading_more = false;
        self.busy_item = None;
        cx.notify();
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
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        if append {
            self.loading_more = true;
        } else {
            self.state = WorkshopLoad::Loading;
        }
        cx.notify();

        let (b, filter, query, cursor) = (
            backend(cx),
            self.filter,
            self.query.clone(),
            cursor.to_string(),
        );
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
                if this.load_gen != generation {
                    return;
                }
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
                        let auth_required = AureliaAuthRequired::of(&e).is_some();
                        if auth_required && let Some(store) = crate::steam_library::steam_store(cx)
                        {
                            store.mark_aurelia_logged_out();
                        }
                        if !append {
                            this.state = WorkshopLoad::Failed {
                                message: format!("{e:#}").into(),
                                auth_required,
                            };
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_subscription(
        &mut self,
        item_id: u64,
        title: String,
        subscribe: bool,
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
            if subscribe {
                b.workshop_subscribe_and_install(&id, item_id).await
            } else {
                b.workshop_unsubscribe(&id, item_id).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy_item = None;
                match result {
                    Ok(()) => {
                        if let WorkshopLoad::Ready(page) = &mut this.state {
                            if !subscribe && this.filter == WorkshopFilter::Subscribed {
                                page.items.retain(|c| c.id != item_id);
                            } else if let Some(card) =
                                page.items.iter_mut().find(|c| c.id == item_id)
                            {
                                card.subscribed = subscribe;
                                card.installed = subscribe;
                            }
                        }
                        let msg = if subscribe {
                            t_args(
                                "manage.mod_store.workshop.subscribed_notice",
                                &[("name", title.as_str())],
                            )
                        } else {
                            t_args(
                                "manage.mod_store.workshop.unsubscribed_notice",
                                &[("name", title.as_str())],
                            )
                        };
                        notify_success(msg, w, cx);
                    }
                    Err(e) => {
                        let fail_title = if subscribe {
                            t("manage.mod_store.workshop.subscribe_failed")
                        } else {
                            t("manage.mod_store.workshop.unsubscribe_failed")
                        };
                        notify_error(fail_title, &e, w, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_card(&self, item: &WorkshopCard, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let busy = self.busy_item == Some(item.id);
        let any_busy = self.busy_item.is_some();
        let (item_id, title, subscribed) = (item.id, item.title.clone(), item.subscribed);
        let subs_text = format_compact_count(item.subscriptions as u64);
        let size_text = (item.file_size > 0).then(|| format_bytes(item.file_size));
        let thumb = item
            .preview_url
            .as_deref()
            .and_then(|u| art_img(u, 360, false, cx));

        let (btn_id, variant, icon, label) = if subscribed {
            (
                ("workshop-unsub", item_id),
                CapsuleBtnVariant::Outline,
                IconName::Trash,
                t("manage.mod_store.workshop.unsubscribe"),
            )
        } else {
            (
                ("workshop-sub", item_id),
                CapsuleBtnVariant::Primary,
                IconName::Download,
                t("manage.mod_store.workshop.subscribe_install"),
            )
        };
        let action_btn = CapsuleBtn {
            loading: busy,
            disabled: any_busy,
            ..cap_btn(
                btn_id,
                variant,
                Some(icon),
                label,
                cx.listener(move |this, _, w, cx| {
                    this.toggle_subscription(item_id, title.clone(), !subscribed, w, cx);
                }),
            )
        };

        card(cx)
            .w_full()
            .p_3()
            .gap_2p5()
            .child(
                ui::art_frame(thumb, IconName::Puzzle, Size::Large, cx)
                    .w_full()
                    .h(rems(8.5))
                    .bg(c.muted_bg.opacity(0.4))
                    .border_0(),
            )
            .child(
                v_flex()
                    .gap_0p5()
                    .child(title_sm(item.title.clone()))
                    .child(
                        muted_xs(
                            t_args(
                                "manage.mod_store.by_author",
                                &[("author", item.author.as_str())],
                            ),
                            cx,
                        )
                        .truncate(),
                    ),
            )
            .when(!item.summary.is_empty(), |col| {
                col.child(muted_xs(item.summary.clone(), cx).line_clamp(2))
            })
            .child(
                row_between()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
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
                                    c.success,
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
        let c = UiColors::of(cx);
        let filters = [
            (
                "workshop-filter-browse",
                WorkshopFilter::Browse,
                t("manage.mod_store.workshop.browse"),
            ),
            (
                "workshop-filter-subscribed",
                WorkshopFilter::Subscribed,
                t("manage.mod_store.workshop.subscribed"),
            ),
        ];
        let filter_tabs =
            segmented_track(cx)
                .id("workshop-filter-tabs")
                .children(filters.into_iter().map(|(id, target, label)| {
                    segmented_pill(id, self.filter == target, c.primary, cx)
                        .child(label)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if this.filter != target {
                                this.filter = target;
                                this.load("*", false, w, cx);
                            }
                        }))
                }));

        let controls = row_between()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(filter_tabs)
                    .when(self.filter == WorkshopFilter::Browse, |row| {
                        row.child(div().w(rems(18.0)).child(capsule_input(
                            &self.search_input,
                            Some(ui::search_icon(cx)),
                            true,
                            true,
                            window,
                            cx,
                        )))
                    }),
            )
            .child(cap_btn(
                "workshop-refresh",
                CapsuleBtnVariant::Outline,
                Some(IconName::RefreshCw),
                t("manage.mod_store.workshop.refresh"),
                cx.listener(|this, _, w, cx| this.load("*", false, w, cx)),
            ));

        let cols = ui::grid_cols_for_pane(window, 18.0, 6);

        let mut load_more_bar: Option<AnyElement> = None;
        let content: AnyElement = match &self.state {
            WorkshopLoad::Idle | WorkshopLoad::Loading => {
                ui::empty_surface(t("manage.mod_store.workshop.loading"), cx).into_any_element()
            }
            WorkshopLoad::Failed {
                message: err,
                auth_required,
            } => {
                let auth_required = *auth_required;
                let retry = cap_btn(
                    "workshop-retry",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::RefreshCw),
                    t("manage.mod_store.workshop.retry"),
                    cx.listener(|this, _, w, cx| this.load("*", false, w, cx)),
                )
                .into_any_element();
                let actions: AnyElement = if auth_required {
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(cap_btn(
                            "workshop-aurelia-login",
                            CapsuleBtnVariant::Primary,
                            Some(IconName::LogIn),
                            t("manage.steam.aurelia.login_button"),
                            |_, w, cx| crate::open_aurelia_login_dialog(w, cx),
                        ))
                        .child(retry)
                        .into_any_element()
                } else {
                    retry
                };
                ui::status_banner(
                    "workshop-error",
                    if auth_required {
                        IconName::TriangleAlert
                    } else {
                        IconName::CircleX
                    },
                    if auth_required { c.warning } else { c.danger },
                    err.clone(),
                    Some(actions),
                    cx,
                )
            }
            WorkshopLoad::Ready(page) if page.items.is_empty() => ui::empty_surface(
                match self.filter {
                    WorkshopFilter::Browse => t("manage.mod_store.workshop.empty_browse"),
                    WorkshopFilter::Subscribed => t("manage.mod_store.workshop.empty_subscribed"),
                },
                cx,
            )
            .into_any_element(),
            WorkshopLoad::Ready(page) => {
                let row_count = page.items.len().div_ceil(cols);
                let next_cursor = page.next_cursor.clone();
                if self.filter == WorkshopFilter::Browse
                    && !next_cursor.is_empty()
                    && next_cursor != "*"
                    && (page.items.len() as u32) < page.total
                {
                    load_more_bar = Some(
                        h_flex()
                            .flex_shrink_0()
                            .justify_center()
                            .pt_1()
                            .child(CapsuleBtn {
                                loading: self.loading_more,
                                disabled: self.loading_more,
                                ..cap_btn(
                                    "workshop-load-more",
                                    CapsuleBtnVariant::Outline,
                                    Some(IconName::ChevronDown),
                                    t("manage.mod_store.load_more"),
                                    cx.listener(move |this, _, w, cx| {
                                        this.load(&next_cursor, true, w, cx);
                                    }),
                                )
                            })
                            .into_any_element(),
                    );
                }
                uniform_list(
                    "workshop-grid-rows",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let WorkshopLoad::Ready(page) = &this.state else {
                            return Vec::new();
                        };
                        let items = &page.items;
                        range
                            .map(|row_ix| {
                                let start = row_ix * cols;
                                let slice = items
                                    .get(start..(start + cols).min(items.len()))
                                    .unwrap_or_default();
                                h_flex()
                                    .w_full()
                                    .h(rems(WORKSHOP_CARD_HEIGHT_REM + 0.75))
                                    .pb_3()
                                    .pr_1()
                                    .items_stretch()
                                    .gap_3()
                                    .children(slice.iter().map(|item| {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h(rems(WORKSHOP_CARD_HEIGHT_REM))
                                            .overflow_hidden()
                                            .child(this.render_card(item, cx))
                                    }))
                                    .children((slice.len()..cols).map(|_| div().flex_1().min_w_0()))
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.scroll)
                .into_any_element()
            }
        };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(controls)
            .child(div().flex_1().min_h_0().w_full().child(content))
            .children(load_more_bar)
            .into_any_element()
    }
}
