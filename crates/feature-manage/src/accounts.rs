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
pub(crate) const ACCOUNT_STORES: [Runner; 7] = [
    Runner::Legendary,
    Runner::Gog,
    Runner::Nile,
    Runner::Zoom,
    Runner::Itch,
    Runner::Xbox,
    Runner::Steam,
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
mod xbox_rows;

use importers::{ExternalLauncher, ImporterProbe};
pub(crate) use model::{
    AccountSection, AccountsHeaderState, SourceSelection, StoreCard, classify_card,
    connect_steam_one_click, connected_summary_text, set_store_enabled, store_cards, store_icon,
};

/// Master-Detail Stores & Accounts hub view.
pub struct AccountsView {
    embedded: bool,
    launchers: Option<Entity<crate::launchers::LaunchersSection>>,
    cards: Vec<StoreCard>,
    selected: Option<SourceSelection>,
    importers: HashMap<ExternalLauncher, ImporterProbe>,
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
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.sync_xbox_market(window, cx);
                this.rebuild(cx);
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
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
            importing: HashSet::new(),
            hidden_open: false,
            online: true,
            syncing_all: false,
            disconnecting_all: false,
            refreshing: BTreeSet::new(),
            logging_out: BTreeSet::new(),
            disconnecting: BTreeSet::new(),
            steam_ops,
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
        this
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

    fn render_rail_heading(label: SharedString, cx: &Context<Self>) -> AnyElement {
        div()
            .px_2p5()
            .pt_2()
            .pb_1()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(label)
            .into_any_element()
    }

    fn render_store_rail_row(
        &self,
        card_data: &StoreCard,
        primary_store: Option<Runner>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card_data.runner;
        let section = classify_card(card_data);
        let is_selected = self.selected == Some(SourceSelection::Store(runner));
        let is_primary = primary_store == Some(runner) && section == AccountSection::Connected;
        let is_connected = section == AccountSection::Connected;
        let has_expired =
            card_data.expired.is_some() || card_data.accounts.iter().any(|a| a.expired.is_some());
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let status_dot_color = if has_expired {
            Some(theme.warning)
        } else if is_connected {
            if card_data.accounts.iter().any(|a| a.signed_in) || card_data.xbox_live_connected {
                Some(theme.success)
            } else {
                Some(theme.info)
            }
        } else {
            None
        };

        let row_bg = if is_selected {
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let id = format!("account-{}", runner.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Store(runner), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if is_connected {
                        accent.opacity(0.12)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(if is_connected {
                        accent.opacity(0.24)
                    } else {
                        irori_ui::surface::hairline_color(cx)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(store_icon(runner).small().text_color(if is_connected {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || is_connected, |d| d.font_medium())
                    .text_color(if card_data.disabled {
                        muted
                    } else {
                        theme.foreground
                    })
                    .truncate()
                    .child(runner.store_name()),
            )
            .when(is_primary, |row| {
                row.child(
                    div()
                        .debug_selector(move || format!("rail-primary-star-{}", runner.id()))
                        .flex_shrink_0()
                        .child(Icon::new(IconName::Star).xsmall().text_color(accent)),
                )
            })
            .when_some(status_dot_color, |row, dot| {
                row.child(div().w_1p5().h_1p5().rounded_full().bg(dot).flex_shrink_0())
            })
            .when(is_connected && card_data.games > 0, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .flex_shrink_0()
                        .child(card_data.games.to_string()),
                )
            })
            .into_any_element()
    }

    fn render_importer_rail_row(
        &self,
        launcher: ExternalLauncher,
        detected: bool,
        auto_sync: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_selected = self.selected == Some(SourceSelection::Importer(launcher));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let row_bg = if is_selected {
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let id = format!("importer-rail-{}", launcher.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::Importer(launcher), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if detected {
                        accent.opacity(0.10)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(launcher.icon().small().text_color(if detected {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || detected, |d| d.font_medium())
                    .text_color(if detected { theme.foreground } else { muted })
                    .truncate()
                    .child(launcher.short_name()),
            )
            .when(detected && auto_sync, |row| {
                row.child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(theme.success.opacity(0.12))
                        .border_1()
                        .border_color(theme.success.opacity(0.24))
                        .text_xs()
                        .font_medium()
                        .text_color(theme.success)
                        .flex_shrink_0()
                        .child(t("manage.accounts.rail.auto_badge")),
                )
            })
            .into_any_element()
    }

    fn render_wine_launcher_rail_row(
        &self,
        status: &irori_launchers::LauncherStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = status.launcher;
        let is_selected = self.selected == Some(SourceSelection::WineLauncher(kind));
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.primary;

        let row_bg = if is_selected {
            accent.opacity(0.12)
        } else {
            gpui_kit::transparent_black()
        };
        let row_hover = if is_selected {
            accent.opacity(0.16)
        } else {
            theme.muted.opacity(0.45)
        };
        let row_border = if is_selected {
            accent.opacity(0.32)
        } else {
            gpui_kit::transparent_black()
        };

        let icon = StoreLogo::of_launcher(kind.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::Rocket));
        let id = format!("wine-launcher-rail-{}", kind.id());
        h_flex()
            .id(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .relative()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .cursor_pointer()
            .hover(move |s| s.bg(row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_source(SourceSelection::WineLauncher(kind), cx);
            }))
            .when(is_selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1p5()
                        .bottom_1p5()
                        .w(rems(0.18))
                        .rounded_full()
                        .bg(accent),
                )
            })
            .child(
                div()
                    .w_7()
                    .h_7()
                    .rounded(rems(0.45))
                    .bg(if status.installed {
                        accent.opacity(0.10)
                    } else {
                        theme.background
                    })
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon.small().text_color(if status.installed {
                        theme.foreground
                    } else {
                        muted
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_selected || status.installed, |d| d.font_medium())
                    .text_color(if status.installed {
                        theme.foreground
                    } else {
                        muted
                    })
                    .truncate()
                    .child(kind.display_name()),
            )
            .when(status.installed, |row| {
                row.child(
                    div()
                        .w_1p5()
                        .h_1p5()
                        .rounded_full()
                        .bg(theme.success)
                        .flex_shrink_0(),
                )
            })
            .when(status.games > 0, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .flex_shrink_0()
                        .child(status.games.to_string()),
                )
            })
            .into_any_element()
    }
}

impl Render for AccountsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.cards.clone();
        let app = models(cx).settings.read(cx).app.clone();
        let primary_store = app.ui.primary_store;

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
        let mut connected_runners = Vec::new();
        let mut available_cards = Vec::new();
        let mut inactive_cards = Vec::new();

        for card_data in &snapshot {
            match classify_card(card_data) {
                AccountSection::Connected => {
                    connected_runners.push(card_data.runner);
                    connected_cards.push(card_data.clone());
                }
                AccountSection::Available => available_cards.push(card_data.clone()),
                AccountSection::Inactive => inactive_cards.push(card_data.clone()),
            }
        }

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
                        col.child(Self::render_rail_heading(
                            t("manage.accounts.section.connected"),
                            cx,
                        ))
                        .children(
                            connected_cards
                                .iter()
                                .map(|c| self.render_store_rail_row(c, primary_store, cx)),
                        )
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
                                .map(|c| self.render_store_rail_row(c, primary_store, cx)),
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
                    })
                    .when(hidden_count > 0 && self.hidden_open, |col| {
                        col.child(div().my_1().h(gpui_kit::px(1.)).w_full().bg(hairline))
                            .when(!inactive_cards.is_empty(), |col| {
                                col.child(Self::render_rail_heading(
                                    t("manage.accounts.section.inactive"),
                                    cx,
                                ))
                                .children(
                                    inactive_cards
                                        .iter()
                                        .map(|c| self.render_store_rail_row(c, primary_store, cx)),
                                )
                            })
                            .when(!undetected_importers.is_empty(), |col| {
                                col.child(
                                    div()
                                        .debug_selector(|| {
                                            "stores-undetected-importers-heading".into()
                                        })
                                        .child(Self::render_rail_heading(
                                            t("manage.accounts.section.importers_undetected"),
                                            cx,
                                        )),
                                )
                                .children(undetected_importers.iter().map(|&launcher| {
                                    self.render_importer_rail_row(launcher, false, false, cx)
                                }))
                            })
                    }),
            )
            .when(hidden_count > 0, |rail| {
                let open = self.hidden_open;
                rail.child(
                    h_flex()
                        .id("stores-hidden-toggle")
                        .debug_selector(|| "stores-hidden-toggle".into())
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2p5()
                        .border_t_1()
                        .border_color(hairline)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_muted))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hidden_open = !this.hidden_open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(muted)
                                .truncate()
                                .child(t_args(
                                    "manage.accounts.rail.hidden_toggle",
                                    &[("count", &hidden_count.to_string())],
                                )),
                        )
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(muted),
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
