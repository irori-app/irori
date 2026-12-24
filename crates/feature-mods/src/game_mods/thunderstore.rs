//! Browsing a game's Thunderstore community and installing packages with
//! their dependencies. When Irori doesn't recognise the game, the user
//! picks its community from the list first.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Render, StatefulInteractiveElement as _, Styled, Subscription,
    Task, Window, div, rems,
};
use irori_mods::ModSource;
use irori_mods::thunderstore::{Community, PackageSummary};
use irori_services_mods::{InstallOutcome, ModsServiceExt as _};
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::helpers::Load;
use super::{
    ModsPanel, btn_ghost, btn_outline, load_error_retry, muted_sm, muted_xs, spawn_update,
    vlist_sizes,
};

const RESULT_ROW_REMS: f32 = 4.5;
const COMMUNITY_ROW_REMS: f32 = 2.5;
const VISIBLE_RESULTS: usize = 8;
const VISIBLE_COMMUNITIES: usize = 12;
const SEARCH_DELAY: Duration = Duration::from_millis(350);

/// Open the Thunderstore browser for the panel's game.
pub(super) fn open_browser(
    panel: Entity<ModsPanel>,
    community: Option<Community>,
    window: &mut Window,
    cx: &mut App,
) {
    let browser = cx.new(|cx| Browser::new(panel, community, window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title("Thunderstore")
            .size(rems(34.))
            .child(browser.clone())
    });
}

struct Browser {
    panel: Entity<ModsPanel>,
    community: Option<Community>,
    communities: Load<Arc<Vec<Community>>>,
    query: Entity<InputState>,
    results: Load<Vec<PackageSummary>>,
    page: u32,
    has_more: bool,
    total: u64,
    loading_more: bool,
    search: Option<Task<()>>,
    images: Entity<irori_ui::art::LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    fn new(
        panel: Entity<ModsPanel>,
        community: Option<Community>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("game.mods.ts_search")));
        let art = irori_ui::art::art_store(cx);
        let subscriptions = vec![
            cx.subscribe_in(&query, window, |this: &mut Self, _, e, w, cx| match e {
                InputEvent::Change => this.schedule_search(w, cx),
                InputEvent::PressEnter { .. } => this.search_now(w, cx),
                _ => {}
            }),
            cx.observe(&art, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            panel,
            community,
            communities: Load::Idle,
            query,
            results: Load::Idle,
            page: 1,
            has_more: false,
            total: 0,
            loading_more: false,
            search: None,
            images: irori_ui::art::LruImageCache::new(32, cx),
            _subscriptions: subscriptions,
        };
        if this.community.is_some() {
            this.search_now(window, cx);
        } else {
            this.load_communities(window, cx);
        }
        this
    }

    fn load_communities(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.communities = Load::Loading;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.thunderstore_ecosystem().await });
        spawn_update(task, window, cx, |this, res, _| {
            this.communities = Load::from_result(res.map(|eco| Arc::new(eco.communities.clone())));
        });
    }

    fn schedule_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.community.is_none() {
            cx.notify();
            return;
        }
        self.search = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            if let Err(err) = this.update_in(cx, |this, w, cx| this.search_now(w, cx)) {
                tracing::debug!(?err, "thunderstore view dropped before debounced search");
            }
        }));
    }

    fn search_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = 1;
        self.results = Load::Loading;
        self.fetch(window, cx);
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(community) = self.community.clone() else {
            return;
        };
        let (query, page, b) = (
            self.query.read(cx).value().to_string(),
            self.page,
            backend(cx),
        );
        let task = irori_ui::run(cx, async move {
            b.search_thunderstore(&community.id, &query, page).await
        });
        self.search = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.loading_more = false;
                match result {
                    Ok(found) => {
                        this.has_more = found.has_more;
                        this.total = found.total;
                        match (&mut this.results, page) {
                            (Load::Ready(list), p) if p > 1 => list.extend(found.results),
                            _ => this.results = Load::Ready(found.results),
                        }
                    }
                    Err(e) => this.results = Load::Failed(format!("{e:#}").into()),
                }
                cx.notify();
            }) {
                tracing::debug!(?err, "thunderstore view dropped before search completed");
            }
        }));
    }

    fn load_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page += 1;
        self.loading_more = true;
        self.fetch(window, cx);
    }

    fn choose(&mut self, community: Community, window: &mut Window, cx: &mut Context<Self>) {
        self.community = Some(community.clone());
        self.panel
            .update(cx, |p, cx| p.set_community(Some(community), window, cx));
        self.query.update(cx, |q, cx| q.set_value("", window, cx));
        self.search_now(window, cx);
    }

    fn change_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community = None;
        self.results = Load::Idle;
        self.query.update(cx, |q, cx| q.set_value("", window, cx));
        if self.communities.ready().is_none() {
            self.load_communities(window, cx);
        }
        cx.notify();
    }

    fn install(&mut self, package: &PackageSummary, window: &mut Window, cx: &mut Context<Self>) {
        let Some(community) = self.community.clone() else {
            return;
        };
        let (namespace, name) = (package.namespace.clone(), package.name.clone());
        let label = t_args("game.mods.installing", &[("name", &package.display_name())]);
        self.panel.update(cx, |panel, cx| {
            panel.start_download(label, window, cx, move |b, id, progress| {
                Box::pin(async move {
                    let names = b
                        .install_thunderstore(&id, &community, &namespace, &name, progress)
                        .await?;
                    Ok(InstallOutcome::Installed {
                        name: names.join(", "),
                    })
                })
            });
        });
        cx.notify();
    }

    fn installed(&self, cx: &App) -> HashSet<String> {
        self.panel
            .read(cx)
            .view()
            .map(|v| {
                v.list
                    .mods
                    .iter()
                    .filter_map(|m| match &m.source {
                        ModSource::Thunderstore {
                            namespace, name, ..
                        } => Some(format!("{namespace}-{name}").to_lowercase()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn render_results(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(results) = self.results.ready().cloned() else {
            return Vec::new();
        };
        let installed = self.installed(cx);
        let busy = self.panel.read(cx).is_busy() || self.panel.read(cx).running(cx);
        range
            .filter_map(|ix| {
                let p = results.get(ix)?.clone();
                let is_installed = installed.contains(&p.full_name().to_lowercase());
                let art = p
                    .icon_url
                    .as_deref()
                    .and_then(|u| irori_ui::components::art_img(u, 96, true, cx));
                let (c, radius) = (UiColors::of(cx), cx.theme().radius);
                let icon: AnyElement = match art {
                    Some(img) => img.size(rems(3.)).rounded(radius).into_any_element(),
                    None => div()
                        .size(rems(3.))
                        .rounded(radius)
                        .bg(c.secondary)
                        .into_any_element(),
                };
                let meta = t_args(
                    "game.mods.ts_meta",
                    &[
                        ("author", &p.namespace),
                        ("downloads", &compact(p.download_count)),
                    ],
                );
                let package = p.clone();
                let action = if is_installed {
                    btn_ghost(("ts-update", ix), t("game.mods.ts_reinstall"))
                        .icon(IconName::RefreshCw)
                } else {
                    btn_outline(("ts-install", ix), t("game.mods.install")).icon(IconName::Download)
                }
                .disabled(busy)
                .on_click(cx.listener(move |this, _, w, cx| this.install(&package, w, cx)));
                Some(
                    h_flex()
                        .id(ElementId::Name(format!("ts-{}", p.full_name()).into()))
                        .h(rems(RESULT_ROW_REMS))
                        .px_2()
                        .gap_3()
                        .items_center()
                        .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                        .child(div().flex_shrink_0().child(icon))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_sm()
                                                .font_semibold()
                                                .child(p.display_name()),
                                        )
                                        .when(p.is_deprecated, |r| {
                                            r.child(Pill::tonal(
                                                t("game.mods.ts_deprecated"),
                                                PillTone::Warning,
                                            ))
                                        }),
                                )
                                .child(muted_xs(meta, cx).truncate())
                                .child(muted_xs(p.description.clone(), cx).truncate()),
                        )
                        .child(action)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn matching_communities(&self, cx: &App) -> Vec<Community> {
        let query = self.query.read(cx).value().to_lowercase();
        self.communities
            .ready()
            .map(|list| {
                list.iter()
                    .filter(|c| c.supported())
                    .filter(|c| query.is_empty() || c.name.to_lowercase().contains(&query))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn render_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let found = Rc::new(self.matching_communities(cx));
        let body: AnyElement = match &self.communities {
            Load::Ready(_) if found.is_empty() => {
                muted_sm(t("game.mods.ts_no_community"), cx).into_any_element()
            }
            Load::Ready(_) => {
                let shown = found.len().min(VISIBLE_COMMUNITIES) as f32;
                let rows = found.clone();
                v_virtual_list(
                    cx.entity(),
                    "ts-communities",
                    vlist_sizes(found.len(), COMMUNITY_ROW_REMS, window),
                    move |_, range, _, cx| {
                        let (radius, muted_bg) = (cx.theme().radius, UiColors::of(cx).muted_bg);
                        range
                            .filter_map(|ix| {
                                let c = rows.get(ix)?.clone();
                                Some(
                                    h_flex()
                                        .id(("ts-community", ix))
                                        .h(rems(COMMUNITY_ROW_REMS))
                                        .px_3()
                                        .items_center()
                                        .rounded(radius)
                                        .hover(move |s| s.bg(muted_bg))
                                        .cursor_pointer()
                                        .child(div().truncate().text_sm().child(c.name.clone()))
                                        .on_click(cx.listener(move |this: &mut Self, _, w, cx| {
                                            this.choose(c.clone(), w, cx)
                                        }))
                                        .into_any_element(),
                                )
                            })
                            .collect()
                    },
                )
                .w_full()
                .h(rems(COMMUNITY_ROW_REMS * shown))
                .into_any_element()
            }
            Load::Failed(e) => {
                muted_sm(t_args("game.mods.ts_failed", &[("error", e.as_ref())]), cx)
                    .into_any_element()
            }
            _ => muted_sm(t("game.mods.loading"), cx).into_any_element(),
        };
        v_flex()
            .image_cache(self.images.clone())
            .gap_3()
            .child(muted_sm(t("game.mods.ts_pick_community"), cx))
            .child(Input::new(&self.query).prefix(Icon::new(IconName::Search).small()))
            .child(body)
            .into_any_element()
    }
}

/// `1234567` → `1.2M`.
fn compact(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1_000.0),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(community) = self.community.clone() else {
            return div().child(self.render_picker(window, cx));
        };
        let header = h_flex()
            .gap_2()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_semibold()
                            .truncate()
                            .child(community.name.clone()),
                    )
                    .when(self.total > 0, |col| {
                        col.child(muted_xs(
                            t_args("game.mods.ts_count", &[("count", &self.total.to_string())]),
                            cx,
                        ))
                    }),
            )
            .child(
                btn_ghost("ts-change", t("game.mods.ts_change_game"))
                    .xsmall()
                    .on_click(cx.listener(|this, _, w, cx| this.change_game(w, cx))),
            );
        let body: AnyElement = if !community.supported() {
            muted_sm(
                t_args(
                    "game.mods.ts_unsupported",
                    &[("game", &community.name), ("loader", &community.loader)],
                ),
                cx,
            )
            .into_any_element()
        } else {
            match &self.results {
                Load::Ready(list) if list.is_empty() => {
                    muted_sm(t("game.mods.ts_no_results"), cx).into_any_element()
                }
                Load::Ready(list) => {
                    let more = self.has_more.then(|| {
                        btn_ghost("ts-more", t("game.mods.ts_more"))
                            .w_full()
                            .loading(self.loading_more)
                            .disabled(self.loading_more)
                            .on_click(cx.listener(|this, _, w, cx| this.load_more(w, cx)))
                    });
                    let shown = list.len().min(VISIBLE_RESULTS) as f32;
                    v_flex()
                        .gap_2()
                        .child(
                            div().w_full().h(rems(RESULT_ROW_REMS * shown)).child(
                                v_virtual_list(
                                    cx.entity(),
                                    "ts-results",
                                    vlist_sizes(list.len(), RESULT_ROW_REMS, window),
                                    |this, range, _, cx| this.render_results(range, cx),
                                )
                                .size_full(),
                            ),
                        )
                        .children(more)
                        .into_any_element()
                }
                Load::Failed(e) => load_error_retry(
                    "ts-retry",
                    t_args("game.mods.ts_failed", &[("error", e.as_ref())]),
                    cx.listener(|this, _, w, cx| this.search_now(w, cx)),
                    cx,
                ),
                _ => muted_sm(t("game.mods.loading"), cx).into_any_element(),
            }
        };
        v_flex()
            .image_cache(self.images.clone())
            .gap_3()
            .child(header)
            .child(Input::new(&self.query).prefix(Icon::new(IconName::Search).small()))
            .child(body)
            .child(muted_xs(t("game.mods.ts_note"), cx))
    }
}
