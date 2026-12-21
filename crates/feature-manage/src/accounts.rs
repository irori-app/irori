//! Master-Detail Stores & Accounts Hub (embedded inside
//! [`StoresView`](crate::StoresView) at [`Route::Stores`](irori_ui::Route::Stores)):
//! left source rail with brand SVG medallions (connected stores, detected
//! external launcher importers with auto-sync, available stores, Wine PC
//! launchers, and a collapsible hidden & not-installed footer drawer) paired
//! with an Obsidian Studio right detail canvas.

use std::collections::{BTreeSet, HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::components::{CapsuleBtn, PillTone, StoreLogo, status_banner};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

/// Stores with an entry on the Stores Hub, in display order. Steam is
/// detected on this computer and also supports optional multi-account sign-in.
pub(crate) const ACCOUNT_STORES: [Runner; 9] = [
    Runner::Legendary,
    Runner::Gog,
    Runner::Nile,
    Runner::Zoom,
    Runner::Itch,
    Runner::GameJolt,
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
mod romm_detail;
#[cfg(test)]
pub(crate) use detail::aurelia::aurelia_ops;
#[cfg(test)]
pub(crate) use romm_detail::{PendingTls, RommDetailPanel};
#[cfg(test)]
mod tests;
mod widgets;
#[cfg(target_os = "linux")]
mod xbox_rows;

pub use detail::aurelia_login::open_aurelia_login_dialog;
use importers::{ExternalLauncher, ImporterProbe};
pub(crate) use model::{
    AccountSection, AccountsHeaderState, SourceSelection, StoreCard, classify_card, classify_romm,
    connect_steam_one_click, connected_summary_text, set_store_enabled, shorten_home_path,
    sort_connected_by_priority, store_cards, store_icon,
};

/// Master-Detail Stores & Accounts hub view.
pub struct AccountsView {
    embedded: bool,
    launchers: Option<Entity<crate::launchers::LaunchersSection>>,
    cards: Vec<StoreCard>,
    selected: Option<SourceSelection>,
    importers: HashMap<ExternalLauncher, ImporterProbe>,
    scummvm_configs: Vec<irori_extras::scummvm_import::ScummvmConfigLocation>,
    launcher_paths: irori_core::LauncherPaths,
    importing: HashSet<ExternalLauncher>,
    hidden_open: bool,
    online: bool,
    syncing_all: bool,
    syncing_steam_playtime: bool,
    disconnecting_all: bool,
    /// Accounts being refreshed or logged out, by store and slot.
    refreshing: BTreeSet<(Runner, String)>,
    logging_out: BTreeSet<(Runner, String)>,
    disconnecting: BTreeSet<Runner>,
    steam_ops: Entity<crate::steam_library::SteamLibraryOps>,
    steam_bottles: Vec<irori_ui::store_ports::steam::DetectedBottle>,
    steam_bottle_creating: bool,
    steam_bottle_opening: bool,
    steam_bottle_killing: bool,
    aurelia_ops: Entity<detail::aurelia::AureliaOps>,
    eos_overlay: Option<Entity<epic_tools::EosOverlayPanel>>,
    egl_sync: Option<Entity<epic_tools::EglSyncPanel>>,
    romm_detail: Entity<romm_detail::RommDetailPanel>,
    steam_client_args: Entity<InputState>,
    steam_client_args_debounce: Option<Task<()>>,
    steam_flags_open: bool,
    xbox_market: Entity<InputState>,
    #[cfg(target_os = "linux")]
    xbox_live: irori_ui::store_ports::launchers::XboxAccountStatus,
    #[cfg(target_os = "linux")]
    xbox_live_signing_out: bool,
    _subscriptions: Vec<Subscription>,
}

impl AccountsView {
    #[cfg(test)]
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, None, window, cx)
    }

    #[cfg(test)]
    pub(crate) fn steam_client_args_input(&self) -> &Entity<InputState> {
        &self.steam_client_args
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
        let romm_detail = cx.new(|cx| romm_detail::RommDetailPanel::new(window, cx));
        let initial_steam_args = m.settings.read(cx).app.steam_client_args.clone();
        let steam_client_args = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("manage.steam.client_args.placeholder"))
                .default_value(initial_steam_args)
        });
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
                this.sync_steam_client_args(window, cx);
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
            cx.observe(&romm_detail, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &steam_client_args,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => {
                        this.commit_steam_client_args(window, cx);
                    }
                    InputEvent::Change => {
                        this.on_steam_client_args_changed(window, cx);
                    }
                    InputEvent::Focus => {}
                },
            ),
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
            scummvm_configs: Vec::new(),
            launcher_paths: m.settings.read(cx).app.launcher_paths.clone(),
            importing: HashSet::new(),
            hidden_open: false,
            online: true,
            syncing_all: false,
            syncing_steam_playtime: false,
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
            romm_detail,
            steam_client_args,
            steam_client_args_debounce: None,
            steam_flags_open: false,
            xbox_market,
            #[cfg(target_os = "linux")]
            xbox_live: irori_ui::store_ports::launchers::XboxAccountStatus::default(),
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
        launcher: irori_ui::store_ports::launchers::LauncherKind,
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let wine_statuses: Vec<irori_ui::store_ports::launchers::LauncherStatus> = self
            .launchers
            .as_ref()
            .map(|l| l.read(cx).statuses().to_vec())
            .unwrap_or_default();

        let romm_status = crate::emulation_store(cx)
            .map(|s| s.romm_status())
            .unwrap_or_default();
        let romm_section = classify_romm(app.romm, &romm_status);
        let romm_inactive = romm_section == AccountSection::Inactive;

        let hidden_count =
            inactive_cards.len() + usize::from(romm_inactive) + undetected_importers.len();
        let c = UiColors::of(cx);
        let group_bg = cx.theme().group_box;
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
            .border_color(c.hairline)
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
                    .when(
                        !connected_cards.is_empty() || romm_section == AccountSection::Connected,
                        |col| {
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
                            .when(romm_section == AccountSection::Connected, |col| {
                                col.child(self.render_romm_rail_row(&romm_status, true, cx))
                            })
                        },
                    )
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
                    .when(
                        !available_cards.is_empty() || romm_section == AccountSection::Available,
                        |col| {
                            col.child(Self::render_rail_heading(
                                t("manage.accounts.section.available"),
                                cx,
                            ))
                            .children(
                                available_cards
                                    .iter()
                                    .map(|c| self.render_store_rail_row(c, None, cx)),
                            )
                            .when(romm_section == AccountSection::Available, |col| {
                                col.child(self.render_romm_rail_row(&romm_status, false, cx))
                            })
                        },
                    )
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
                rail.child(self.render_hidden_rail_popover(
                    &inactive_cards,
                    romm_inactive,
                    &undetected_importers,
                    cx,
                ))
            });

        let detail_content: AnyElement = match self.selected {
            Some(SourceSelection::Store(runner)) => snapshot
                .iter()
                .find(|c| c.runner == runner)
                .map(|card_data| self.render_store_detail(card_data, window, cx))
                .unwrap_or_else(|| div().into_any_element()),
            Some(SourceSelection::Importer(launcher)) => self.render_importer_detail(launcher, cx),
            Some(SourceSelection::WineLauncher(_)) => self
                .launchers
                .clone()
                .map(IntoElement::into_any_element)
                .unwrap_or_else(|| div().into_any_element()),
            Some(SourceSelection::Romm) => self.romm_detail.clone().into_any_element(),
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
                this.child(status_banner(
                    "accounts-offline".into(),
                    IconName::WifiOff,
                    PillTone::Warning,
                    t("manage.accounts.offline"),
                    None,
                    cx,
                ))
            })
            .when(!expired_stores.is_empty(), |this| {
                this.child(status_banner(
                    "accounts-expired-banner".into(),
                    IconName::TriangleAlert,
                    PillTone::Warning,
                    t_args(
                        "manage.accounts.expired_banner",
                        &[("stores", &expired_stores.join(", "))],
                    ),
                    None,
                    cx,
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
                    .bg(c.muted_bg.opacity(0.55))
                    .border_1()
                    .border_color(c.hairline)
                    .text_xs()
                    .font_medium()
                    .text_color(c.muted)
                    .child(summary)
                    .into_any_element(),
            );
        }
        if has_connected {
            let runners_to_disconnect = connected_runners.clone();
            actions.push(
                CapsuleBtn {
                    debug_id: Some("accounts-sync-all".into()),
                    icon: Some(IconName::RefreshCw),
                    loading: self.syncing_all,
                    disabled: !self.online || self.syncing_all,
                    on_click: Some(Box::new(
                        cx.listener(|this, _, window, cx| this.refresh_all(window, cx)),
                    )),
                    ..CapsuleBtn::outline("accounts-sync-all", t("manage.accounts.sync_all"))
                }
                .into_any_element(),
            );
            actions.push(
                CapsuleBtn {
                    debug_id: Some("accounts-disconnect-all".into()),
                    icon: Some(IconName::Unlink),
                    loading: self.disconnecting_all,
                    disabled: self.disconnecting_all,
                    on_click: Some(Box::new(cx.listener(move |this, _, window, cx| {
                        this.confirm_disconnect_all(runners_to_disconnect.clone(), window, cx)
                    }))),
                    ..CapsuleBtn::ghost(
                        "accounts-disconnect-all",
                        t("manage.accounts.disconnect_all"),
                    )
                }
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
