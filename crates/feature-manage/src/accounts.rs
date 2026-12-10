//! Master-Detail Stores & Accounts Hub (embedded inside
//! [`StoresView`](crate::StoresView) at [`Route::Stores`](irori_ui::Route::Stores)):
//! left source rail with brand SVG medallions (connected stores, detected
//! external launcher importers with auto-sync, available stores, Wine PC
//! launchers, and a collapsible hidden & not-installed footer drawer) paired
//! with an Obsidian Studio right detail canvas.

use std::collections::{BTreeSet, HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

/// Stores with an entry on the Stores Hub, in display order. Steam is
/// detected on this computer and also supports optional multi-account sign-in.
pub(crate) const ACCOUNT_STORES: [Runner; 8] = [
    Runner::Legendary,
    Runner::Gog,
    Runner::Nile,
    Runner::Zoom,
    Runner::Itch,
    Runner::Xbox,
    Runner::Steam,
    Runner::Psn,
];

/// Fixed width of the left source rail, in rem.
const RAIL_WIDTH_REM: f32 = 17.5;

mod actions;
mod cards;
mod detail;
pub(crate) mod epic_tools;
mod importers;
mod model;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod xbox_rows;

use importers::{ExternalLauncher, ImporterProbe};
pub(crate) use model::{
    AccountSection, AccountsHeaderState, SourceSelection, StoreCard, classify_card,
    connect_steam_one_click, connected_summary_text, set_store_enabled, sort_connected_by_priority,
    store_cards, store_icon,
};

/// Master-Detail Stores & Accounts hub view.
pub struct AccountsView {
    embedded: bool,
    launchers: Option<Entity<crate::launchers::LaunchersSection>>,
    cards: Vec<StoreCard>,
    selected: Option<SourceSelection>,
    importers: HashMap<ExternalLauncher, ImporterProbe>,
    launcher_paths: irori_core::LauncherPaths,
    importing: HashSet<ExternalLauncher>,
    hidden_open: bool,
    online: bool,
    syncing_all: bool,
    disconnecting_all: bool,
    /// Accounts being refreshed or logged out, by store and slot.
    refreshing: BTreeSet<(Runner, String)>,
    logging_out: BTreeSet<(Runner, String)>,
    disconnecting: BTreeSet<Runner>,
    steam_ops: Entity<crate::steam_library::SteamLibraryOps>,
    steam_bottles: Vec<irori_steam::DetectedBottle>,
    steam_bottle_creating: bool,
    steam_bottle_opening: bool,
    steam_bottle_killing: bool,
    aurelia_ops: Entity<detail::aurelia::AureliaOps>,
    eos_overlay: Option<Entity<epic_tools::EosOverlayPanel>>,
    egl_sync: Option<Entity<epic_tools::EglSyncPanel>>,
    xbox_market: Entity<InputState>,
    #[cfg(target_os = "linux")]
    xbox_live: irori_launchers::XboxAccountStatus,
    #[cfg(target_os = "linux")]
    xbox_live_signing_out: bool,
    _subscriptions: Vec<Subscription>,
}

impl AccountsView {
    #[cfg(test)]
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, None, window, cx)
    }

    pub(crate) fn new_embedded(
        launchers: Entity<crate::launchers::LaunchersSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(true, Some(launchers), window, cx)
    }

    fn build(
        embedded: bool,
        launchers: Option<Entity<crate::launchers::LaunchersSection>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let steam_ops = crate::steam_library::steam_library_ops(cx);
        let aurelia_ops = detail::aurelia::aurelia_ops(cx);
        if !aurelia_ops.read(cx).checked {
            detail::aurelia::refresh_discovery(cx);
        }
        let (eos_overlay, egl_sync) = match epic_tools::epic_store(cx) {
            Some(epic) => (
                Some(cx.new(|cx| epic_tools::EosOverlayPanel::new(epic.clone(), window, cx))),
                Some(cx.new(|cx| epic_tools::EglSyncPanel::new(epic, window, cx))),
            ),
            None => (None, None),
        };
        let initial_market = m.settings.read(cx).app.xbox_market.clone();
        let xbox_market = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.accounts.xbox_market_placeholder"))
                .default_value(initial_market)
        });
        let mut subscriptions = vec![
            cx.observe(&m.accounts, |this, _, cx| this.rebuild(cx)),
            cx.observe(&m.library, |this, _, cx| this.rebuild(cx)),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                this.sync_xbox_market(window, cx);
                let next_paths = settings.read(cx).app.launcher_paths.clone();
                if next_paths != this.launcher_paths {
                    this.launcher_paths = next_paths;
                    this.probe_importers(window, cx);
                }
                this.rebuild(cx);
                cx.notify();
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
            cx.observe(&aurelia_ops, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &xbox_market,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.commit_xbox_market(window, cx);
                    }
                },
            ),
        ];
        if let Some(launchers_entity) = &launchers {
            subscriptions.push(cx.observe(launchers_entity, |_, _, cx| cx.notify()));
        }
        let mut this = Self {
            embedded,
            launchers,
            cards: Vec::new(),
            selected: None,
            importers: HashMap::new(),
            launcher_paths: m.settings.read(cx).app.launcher_paths.clone(),
            importing: HashSet::new(),
            hidden_open: false,
            online: true,
            syncing_all: false,
            disconnecting_all: false,
            refreshing: BTreeSet::new(),
            logging_out: BTreeSet::new(),
            disconnecting: BTreeSet::new(),
            steam_ops,
            steam_bottles: Vec::new(),
            steam_bottle_creating: false,
            steam_bottle_opening: false,
            steam_bottle_killing: false,
            aurelia_ops,
            eos_overlay,
            egl_sync,
            xbox_market,
            #[cfg(target_os = "linux")]
            xbox_live: irori_launchers::XboxAccountStatus::default(),
            #[cfg(target_os = "linux")]
            xbox_live_signing_out: false,
            _subscriptions: subscriptions,
        };
        this.rebuild(cx);
        this.probe_importers(window, cx);
        if cfg!(target_os = "macos") {
            this.probe_steam_bottles(window, cx);
        }
        this
    }

    pub(crate) fn select_store_runner(&mut self, runner: Runner, cx: &mut Context<Self>) {
        self.select_source(SourceSelection::Store(runner), cx);
    }

    pub(crate) fn select_wine_launcher(
        &mut self,
        launcher: irori_launchers::LauncherKind,
        cx: &mut Context<Self>,
    ) {
        self.select_source(SourceSelection::WineLauncher(launcher), cx);
    }

    pub(crate) fn header_state(&self) -> AccountsHeaderState {
        let connected_runners = self
            .cards
            .iter()
            .filter(|c| classify_card(c) == AccountSection::Connected)
            .map(|c| c.runner)
            .collect();
        AccountsHeaderState {
            summary: connected_summary_text(&self.cards),
            connected_runners,
            online: self.online,
            syncing_all: self.syncing_all,
            disconnecting_all: self.disconnecting_all,
        }
    }
}

mod rail;

impl Render for AccountsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.cards.clone();
        let app = models(cx).settings.read(cx).app.clone();
        let store_priority = app.ui.effective_store_priority();
        let has_custom_priority = app.ui.has_custom_store_priority();

        #[cfg(target_os = "linux")]
        let xbox_live_expired = self.xbox_live.expired.is_some();
        #[cfg(not(target_os = "linux"))]
        let xbox_live_expired = false;

        let expired_stores: Vec<&str> = snapshot
            .iter()
            .filter(|c| {
                !c.disabled
                    && (c.expired.is_some()
                        || c.accounts.iter().any(|a| a.expired.is_some())
                        || (c.runner == Runner::Xbox && xbox_live_expired))
            })
            .map(|c| c.runner.store_name())
            .collect();

        let mut connected_cards = Vec::new();
        let mut available_cards = Vec::new();
        let mut inactive_cards = Vec::new();

        for card_data in &snapshot {
            match classify_card(card_data) {
                AccountSection::Connected => connected_cards.push(card_data.clone()),
                AccountSection::Available => available_cards.push(card_data.clone()),
                AccountSection::Inactive => inactive_cards.push(card_data.clone()),
            }
        }
        sort_connected_by_priority(&mut connected_cards, &store_priority);
        let connected_runners: Vec<Runner> = connected_cards.iter().map(|c| c.runner).collect();
        let can_reorder_connected = connected_cards.len() > 1;

        let mut detected_importers = Vec::new();
        let mut undetected_importers = Vec::new();
        for &launcher in ExternalLauncher::platform_all() {
            let detected = self
                .importers
                .get(&launcher)
                .is_some_and(|probe| probe.detected);
            if detected {
                detected_importers.push(launcher);
            } else {
                undetected_importers.push(launcher);
            }
        }

        let wine_statuses: Vec<irori_launchers::LauncherStatus> = self
            .launchers
            .as_ref()
            .map(|l| l.read(cx).statuses().to_vec())
            .unwrap_or_default();

        let hidden_count = inactive_cards.len() + undetected_importers.len();
        let (muted, group_bg, hover_muted, summary_bg, border) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.group_box,
                theme.muted.opacity(0.45),
                theme.muted.opacity(0.6),
                theme.border,
            )
        };
        let hairline = irori_ui::surface::hairline_color(cx);
        let radius = rems(0.9);

        let rail = v_flex()
            .id("stores-source-rail")
            .debug_selector(|| "stores-source-rail".into())
            .w(rems(RAIL_WIDTH_REM))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .rounded(radius)
            .border_1()
            .border_color(hairline)
            .bg(group_bg)
            .overflow_hidden()
            .child(
                v_flex()
                    .id("stores-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_2()
                    .gap_1()
                    .when(!connected_cards.is_empty(), |col| {
                        let total = connected_cards.len();
                        col.child(self.render_connected_rail_heading(
                            has_custom_priority,
                            can_reorder_connected,
                            cx,
                        ))
                        .children(connected_cards.iter().enumerate().map(|(index, c)| {
                            let reorder =
                                can_reorder_connected.then_some(rail::ConnectedReorderCtx {
                                    index,
                                    total,
                                    has_custom: has_custom_priority,
                                });
                            self.render_store_rail_row(c, reorder, cx)
                        }))
                    })
                    .when(!detected_importers.is_empty(), |col| {
                        col.child(Self::render_rail_heading(
                            t("manage.accounts.section.importers"),
                            cx,
                        ))
                        .children(detected_importers.iter().map(|&launcher| {
                            let auto_sync = launcher.auto_sync_enabled(&app);
                            self.render_importer_rail_row(launcher, true, auto_sync, cx)
                        }))
                    })
                    .when(!available_cards.is_empty(), |col| {
                        col.child(Self::render_rail_heading(
                            t("manage.accounts.section.available"),
                            cx,
                        ))
                        .children(
                            available_cards
                                .iter()
                                .map(|c| self.render_store_rail_row(c, None, cx)),
                        )
                    })
                    .when(!wine_statuses.is_empty(), |col| {
                        col.child(Self::render_rail_heading(
                            t("manage.accounts.section.wine_launchers"),
                            cx,
                        ))
                        .children(
                            wine_statuses
                                .iter()
                                .map(|s| self.render_wine_launcher_rail_row(s, cx)),
                        )
                    }),
            )
            .when(hidden_count > 0, |rail| {
                let open = self.hidden_open;
                let view = cx.entity().downgrade();
                let pop_inactive: Vec<(Runner, SharedString, bool)> = inactive_cards
                    .iter()
                    .map(|c| {
                        (
                            c.runner,
                            SharedString::from(c.runner.store_name()),
                            self.selected == Some(SourceSelection::Store(c.runner)),
                        )
                    })
                    .collect();
                let pop_importers: Vec<(ExternalLauncher, bool)> = undetected_importers
                    .iter()
                    .map(|&l| (l, self.selected == Some(SourceSelection::Importer(l))))
                    .collect();
                let trigger_label = t_args(
                    "manage.accounts.rail.hidden_toggle",
                    &[("count", &hidden_count.to_string())],
                );
                let trigger_icon = if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronUp
                };
                let _ = hover_muted;
                rail.child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(hairline)
                        .p_1()
                        .child(
                            Popover::new("stores-hidden-popover")
                                .anchor(gpui_kit::Anchor::BottomLeft)
                                .appearance(false)
                                .open(open)
                                .on_open_change(cx.listener(|this, next: &bool, _, cx| {
                                    if this.hidden_open != *next {
                                        this.hidden_open = *next;
                                        cx.notify();
                                    }
                                }))
                                .trigger(
                                    Button::new("stores-hidden-toggle")
                                        .debug_selector(|| "stores-hidden-toggle".into())
                                        .ghost()
                                        .small()
                                        .w_full()
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(muted)
                                                        .truncate()
                                                        .child(trigger_label),
                                                )
                                                .child(
                                                    Icon::new(trigger_icon)
                                                        .xsmall()
                                                        .text_color(muted),
                                                ),
                                        ),
                                )
                                .content(move |_, window, cx| {
                                    let theme = cx.theme();
                                    let pop_bg = theme.popover;
                                    let pop_muted = theme.muted_foreground;
                                    let pop_fg = theme.foreground;
                                    let pop_accent = theme.primary;
                                    let pop_hover = theme.muted.opacity(0.45);
                                    let pop_hairline = irori_ui::surface::hairline_color(cx);
                                    let pop_radius = theme.radius;
                                    let rem = window.rem_size();
                                    let max_h = (irori_ui::style::visible_size(window).height
                                        - rem * 8.)
                                        .min(rem * 24.)
                                        .max(rem * 10.);
                                    let has_both =
                                        !pop_inactive.is_empty() && !pop_importers.is_empty();
                                    let store_rows = pop_inactive.iter().map(
                                        |(runner, name, selected)| {
                                            let runner = *runner;
                                            let selected = *selected;
                                            let id = format!("account-{}", runner.id());
                                            let view = view.clone();
                                            h_flex()
                                                .id(ElementId::Name(id.clone().into()))
                                                .debug_selector(move || id.clone())
                                                .w_full()
                                                .items_center()
                                                .gap_2p5()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(pop_radius)
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    pop_accent.opacity(0.12)
                                                } else {
                                                    gpui_kit::transparent_black()
                                                })
                                                .hover(move |s| s.bg(pop_hover))
                                                .on_click(move |_, _, cx| {
                                                    let _ = view.update(cx, |this, cx| {
                                                        this.select_source(
                                                            SourceSelection::Store(runner),
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    store_icon(runner)
                                                        .small()
                                                        .text_color(if selected {
                                                            pop_fg
                                                        } else {
                                                            pop_muted
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_sm()
                                                        .text_color(if selected {
                                                            pop_fg
                                                        } else {
                                                            pop_muted
                                                        })
                                                        .truncate()
                                                        .child(name.clone()),
                                                )
                                        },
                                    );
                                    let importer_rows = pop_importers.iter().map(
                                        |(launcher, selected)| {
                                            let launcher = *launcher;
                                            let selected = *selected;
                                            let id = format!("importer-rail-{}", launcher.id());
                                            let view = view.clone();
                                            h_flex()
                                                .id(ElementId::Name(id.clone().into()))
                                                .debug_selector(move || id.clone())
                                                .w_full()
                                                .items_center()
                                                .gap_2p5()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(pop_radius)
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    pop_accent.opacity(0.12)
                                                } else {
                                                    gpui_kit::transparent_black()
                                                })
                                                .hover(move |s| s.bg(pop_hover))
                                                .on_click(move |_, _, cx| {
                                                    let _ = view.update(cx, |this, cx| {
                                                        this.select_source(
                                                            SourceSelection::Importer(launcher),
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    launcher.icon().small().text_color(
                                                        if selected { pop_fg } else { pop_muted },
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_sm()
                                                        .text_color(if selected {
                                                            pop_fg
                                                        } else {
                                                            pop_muted
                                                        })
                                                        .truncate()
                                                        .child(launcher.short_name()),
                                                )
                                        },
                                    );
                                    v_flex()
                                        .w(rems(RAIL_WIDTH_REM))
                                        .max_h(max_h)
                                        .rounded(theme.radius_lg)
                                        .border_1()
                                        .border_color(pop_hairline)
                                        .bg(pop_bg)
                                        .shadow(irori_ui::surface::elevation_shadow(cx))
                                        .overflow_hidden()
                                        .child(
                                            v_flex()
                                                .id("stores-hidden-popover-scroll")
                                                .flex_1()
                                                .w_full()
                                                .overflow_y_scrollbar()
                                                .p_2()
                                                .gap_0p5()
                                                .when(!pop_inactive.is_empty(), |col| {
                                                    col.child(
                                                        div()
                                                            .px_2p5()
                                                            .pt_1()
                                                            .pb_1()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(pop_muted)
                                                            .child(t(
                                                                "manage.accounts.section.inactive",
                                                            )),
                                                    )
                                                    .children(store_rows)
                                                })
                                                .when(has_both, |col| {
                                                    col.child(
                                                        div()
                                                            .my_1()
                                                            .h(gpui_kit::px(1.))
                                                            .w_full()
                                                            .bg(pop_hairline),
                                                    )
                                                })
                                                .when(!pop_importers.is_empty(), |col| {
                                                    col.child(
                                                        div()
                                                            .debug_selector(|| {
                                                                "stores-undetected-importers-heading"
                                                                    .into()
                                                            })
                                                            .px_2p5()
                                                            .pt_1()
                                                            .pb_1()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(pop_muted)
                                                            .child(t(
                                                                "manage.accounts.section.importers_undetected",
                                                            )),
                                                    )
                                                    .children(importer_rows)
                                                }),
                                        )
                                }),
                        ),
                )
            });

        let detail_content: AnyElement = match self.selected {
            Some(SourceSelection::Store(runner)) => snapshot
                .iter()
                .find(|c| c.runner == runner)
                .map(|card_data| self.render_store_detail(card_data, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Some(SourceSelection::Importer(launcher)) => self.render_importer_detail(launcher, cx),
            Some(SourceSelection::WineLauncher(_)) => self
                .launchers
                .clone()
                .map(IntoElement::into_any_element)
                .unwrap_or_else(|| div().into_any_element()),
            None => div().into_any_element(),
        };

        let detail_pane = div()
            .id("stores-detail-canvas")
            .debug_selector(|| "stores-detail-canvas".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .pr_1()
            .child(detail_content);

        let split = h_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_5()
            .items_stretch()
            .child(rail)
            .child(detail_pane);

        let banners = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .when(!self.online, |this| {
                this.child(Alert::warning(
                    "accounts-offline",
                    t("manage.accounts.offline"),
                ))
            })
            .when(!expired_stores.is_empty(), |this| {
                this.child(Alert::warning(
                    "accounts-expired-banner",
                    t_args(
                        "manage.accounts.expired_banner",
                        &[("stores", &expired_stores.join(", "))],
                    ),
                ))
            });

        if self.embedded {
            return v_flex()
                .id("accounts-embedded")
                .size_full()
                .min_h_0()
                .gap_3()
                .when(!self.online || !expired_stores.is_empty(), |col| {
                    col.child(banners)
                })
                .child(split)
                .into_any_element();
        }

        // Standalone mode (used by direct AccountsView UI tests).
        let summary_text = connected_summary_text(&snapshot);
        let has_connected = !connected_cards.is_empty();
        let mut actions: Vec<AnyElement> = Vec::new();
        if let Some(summary) = summary_text {
            actions.push(
                div()
                    .debug_selector(|| "accounts-summary".into())
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(summary_bg)
                    .border_1()
                    .border_color(border)
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(summary)
                    .into_any_element(),
            );
        }
        if has_connected {
            let runners_to_disconnect = connected_runners.clone();
            actions.push(
                Button::new("accounts-sync-all")
                    .debug_selector(|| "accounts-sync-all".into())
                    .small()
                    .outline()
                    .rounded(crate::common::PILL)
                    .icon(IconName::RefreshCw)
                    .label(t("manage.accounts.sync_all"))
                    .loading(self.syncing_all)
                    .disabled(!self.online || self.syncing_all)
                    .on_click(cx.listener(|this, _, window, cx| this.refresh_all(window, cx)))
                    .into_any_element(),
            );
            actions.push(
                Button::new("accounts-disconnect-all")
                    .debug_selector(|| "accounts-disconnect-all".into())
                    .small()
                    .ghost()
                    .rounded(crate::common::PILL)
                    .icon(IconName::Unlink)
                    .label(t("manage.accounts.disconnect_all"))
                    .loading(self.disconnecting_all)
                    .disabled(self.disconnecting_all)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_disconnect_all(runners_to_disconnect.clone(), window, cx)
                    }))
                    .into_any_element(),
            );
        }

        v_flex()
            .id("accounts-page")
            .size_full()
            .min_h_0()
            .p_6()
            .gap_4()
            .when(!actions.is_empty(), |col| {
                col.child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .children(actions),
                )
            })
            .when(!self.online || !expired_stores.is_empty(), |col| {
                col.child(banners)
            })
            .child(split)
            .into_any_element()
    }
}
