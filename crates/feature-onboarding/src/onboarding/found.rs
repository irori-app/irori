//! "Found on this computer": what the empty library shows instead of a bare
//! message. Reuses the same `On this computer` + `Stores` card architecture as
//! Onboarding Step 1 (one primary highlight at a time, 1-line launcher
//! summaries, all 9 stores) plus a compact `PC launchers` footer strip. Looking
//! reads the disk off the UI thread when the view opens; nothing is added or
//! imported until the user clicks.
//!
//! The library draws it through `irori_ui::hooks::found_sources`, since
//! the library doesn't depend on the management screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::Runner;
use irori_settings_schema::LauncherPaths;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};

use super::launchers::{self, Imports, Launcher};
use super::outline_pill;
use super::source_cards::{
    EmulationCardIds, SteamCardIds, StoreChipIds, XboxLocalCardIds, pack_grid_rows,
    render_emulation_card, render_launcher_card, render_steam_local_card, render_store_chip,
    render_xbox_local_card, section_heading,
};
use super::source_state::{
    LocalSourceId, OnboardingSourcesModel, local_grid_cols, store_grid_cols,
};
use crate::common::{PILL, row_between};
use irori_ui_dialogs::store_cards::{StoreCard, store_cards};

/// Matches `crates/irori/src/sidebar.rs` so column breakpoints account for the
/// expanded vs. collapsed navigation rail around the library pane.
const SIDEBAR_NARROW_REM: f32 = 68.0;
const SIDEBAR_EXPANDED_REM: f32 = 13.75;
const SIDEBAR_COLLAPSED_REM: f32 = 4.25;

const FOUND_STEAM_IDS: SteamCardIds = SteamCardIds {
    card: "found-steam",
    connect: "found-steam-connect",
    client: "found-steam-client",
};

const FOUND_XBOX_IDS: XboxLocalCardIds = XboxLocalCardIds {
    card: "found-xbox",
    enable: "found-xbox-enable",
};

const FOUND_EMULATION_IDS: EmulationCardIds = EmulationCardIds {
    card: "found-emulation",
    roms: "found-roms",
    setup: "found-emulation-setup",
};

const FOUND_STORE_IDS: StoreChipIds = StoreChipIds {
    signed_prefix: "found-signed",
    login_prefix: "found-login",
    enable_login_prefix: "found-enable-login",
    steam_signed_sel: None,
};

/// What the background look found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    /// Systems with ROMs not yet in the library.
    pub(crate) rom_systems: usize,
    /// Emulators installed.
    pub(crate) engines: usize,
}

/// Content width available to the empty library card after subtracting the
/// outer shell sidebar width at `visible_width_rems`.
pub(crate) fn content_width_rems(visible_width_rems: f32) -> f32 {
    let rail = if visible_width_rems >= SIDEBAR_NARROW_REM {
        SIDEBAR_EXPANDED_REM
    } else {
        SIDEBAR_COLLAPSED_REM
    };
    (visible_width_rems - rail).max(24.0)
}

/// The view the empty library shows.
pub struct FoundSourcesView {
    looked: Option<Looked>,
    launchers: Imports,
    launcher_paths: LauncherPaths,
    stores: Vec<StoreCard>,
    steam_ops: Entity<irori_ui_dialogs::store_cards::SteamLibraryOps>,
    _subscriptions: Vec<Subscription>,
}

/// Make the view for the library's empty state.
pub fn found_sources_view(window: &mut Window, cx: &mut App) -> AnyView {
    crate::i18n::register();
    cx.new(|cx| FoundSourcesView::new(window, cx)).into()
}

impl FoundSourcesView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = Self::with_state(Vec::new(), None, window, cx);
        let b = irori_ui::backend(cx);
        let look = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let (_, plan) = b.rom_sources().await;
            Ok(Looked {
                rom_systems: plan.add.len(),
                engines: statuses.iter().filter(|s| s.is_installed()).count(),
            })
        });
        this.probe_launchers(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let looked = look.await.ok();
            if let Err(e) = this.update(cx, |this, cx| {
                this.looked = looked.or(Some(Looked::default()));
                cx.notify();
            }) {
                tracing::debug!(
                    "found sources view dropped before emulation probe finished: {e:#}"
                );
            }
        })
        .detach();
        this
    }

    pub(crate) fn with_state(
        found: Vec<Launcher>,
        looked: Option<Looked>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::i18n::register();
        let m = models(cx).clone();
        let steam_ops = irori_ui_dialogs::store_cards::steam_library_ops(cx);
        let launcher_paths = m.settings.read(cx).app.launcher_paths.clone();
        let subscriptions = vec![
            cx.observe(&m.accounts, |this, _, cx| {
                this.stores = store_cards(cx);
                cx.notify();
            }),
            cx.observe(&m.library, |this, _, cx| {
                this.stores = store_cards(cx);
                cx.notify();
            }),
            cx.observe_in(&m.settings, window, |this, settings, window, cx| {
                let paths = settings.read(cx).app.launcher_paths.clone();
                this.stores = store_cards(cx);
                if paths != this.launcher_paths {
                    this.launcher_paths = paths;
                    this.probe_launchers(window, cx);
                }
                cx.notify();
            }),
            cx.observe(&steam_ops, |_, _, cx| cx.notify()),
        ];
        Self {
            looked,
            launchers: Imports::new(&found),
            launcher_paths,
            stores: store_cards(cx),
            steam_ops,
            _subscriptions: subscriptions,
        }
    }

    fn probe_launchers(&self, window: &mut Window, cx: &mut Context<Self>) {
        let found = launchers::detect_in_background(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await.unwrap_or_default();
            if let Err(e) = this.update(cx, |this, cx| {
                this.launchers.sync_detected(&found);
                cx.notify();
            }) {
                tracing::debug!("found sources view dropped before launcher probe finished: {e:#}");
            }
        })
        .detach();
    }

    fn run_import(&mut self, launcher: Launcher, window: &mut Window, cx: &mut Context<Self>) {
        launchers::spawn_import(|v| &mut v.launchers, launcher, self, window, cx);
    }

    fn locate_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        launchers::spawn_locate_launcher(|v: &mut Self| &mut v.launchers, window, cx);
    }

    fn render_pc_launchers(&self, cx: &App) -> AnyElement {
        let c = UiColors::of(cx);
        let mut buttons: Vec<AnyElement> = irori_ui::store_ports::launchers::LauncherKind::ALL
            .into_iter()
            .map(|kind| {
                let icon = StoreLogo::of_launcher(kind.id())
                    .map(StoreLogo::icon)
                    .unwrap_or_else(|| Icon::new(IconName::Rocket));
                let id = format!("found-launcher-{}", kind.id());
                let sel = id.clone();
                outline_pill(SharedString::from(id), kind.display_name().into())
                    .debug_selector(move || sel.clone())
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        irori_ui::hooks::request_store_launcher(kind, cx);
                        navigate(Route::Stores, cx);
                    })
                    .into_any_element()
            })
            .collect();
        if !cfg!(target_os = "linux") && irori_ui::store_ports::launchers_port(cx).is_some() {
            buttons.push(
                outline_pill(
                    "found-launcher-xbox",
                    irori_ui::store_ports::launchers::XBOX_APP.into(),
                )
                .debug_selector(|| "found-launcher-xbox".into())
                .icon(irori_ui_dialogs::store_cards::store_icon(&Runner::Xbox))
                .on_click(|_, _, cx| {
                    irori_ui::hooks::request_store_xbox_app(cx);
                    navigate(Route::Stores, cx);
                })
                .into_any_element(),
            );
        }
        h_flex()
            .id("found-pc-launchers")
            .debug_selector(|| "found-pc-launchers".into())
            .w_full()
            .pt_3p5()
            .border_t_1()
            .border_color(c.hairline)
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2p5()
            .child(section_heading(
                t("manage.accounts.section.wine_launchers"),
                cx,
            ))
            .child(h_flex().gap_1p5().flex_wrap().children(buttons))
            .into_any_element()
    }
}

impl Render for FoundSourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let accounts = models(cx).accounts.read(cx);
        let online = accounts.online;
        let signed_in = accounts.any_logged_in();
        let reading_steam = self.steam_ops.read(cx).reading;

        let vis_w_rems = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size()).max(1.0);
        let avail_w_rems = content_width_rems(vis_w_rems);
        let local_cols = local_grid_cols(avail_w_rems);
        let store_cols = store_grid_cols(avail_w_rems);

        let xbox_status = irori_ui::store_ports::launchers_port(cx).map(|s| s.xbox_status());
        let third_party_launchers = models(cx).settings.read(cx).app.third_party_launchers;
        let model = OnboardingSourcesModel::build_with_xbox(
            &self.launchers,
            &self.stores,
            xbox_status,
            third_party_launchers,
        );

        let mut local_cards: Vec<AnyElement> = self
            .launchers
            .entries
            .iter()
            .map(|(launcher, state)| {
                let launcher = *launcher;
                let view = cx.entity().downgrade();
                render_launcher_card(
                    "found-importer",
                    "found-import",
                    launcher,
                    state,
                    model.primary_local == LocalSourceId::Launcher(launcher),
                    move |window, cx| {
                        if let Err(e) = view.update(cx, |this, cx| {
                            this.run_import(launcher, window, cx);
                        }) {
                            tracing::debug!(
                                "found sources view dropped before import click: {e:#}"
                            );
                        }
                    },
                    cx,
                )
            })
            .collect();

        if model.show_steam_local
            && let Some(steam) = self.stores.iter().find(|s| s.runner == Runner::Steam)
        {
            local_cards.push(render_steam_local_card(
                steam,
                reading_steam,
                model.primary_local == LocalSourceId::Steam,
                &FOUND_STEAM_IDS,
                cx,
            ));
        }

        if model.show_xbox_local
            && let Some(status) = xbox_status
        {
            local_cards.push(render_xbox_local_card(
                status,
                third_party_launchers,
                model.primary_local == LocalSourceId::XboxApp,
                &FOUND_XBOX_IDS,
                cx,
            ));
        }

        let looked = self.looked.unwrap_or_default();
        local_cards.push(render_emulation_card(
            looked.rom_systems,
            looked.engines,
            self.looked.is_none(),
            model.primary_local == LocalSourceId::Emulation,
            &FOUND_EMULATION_IDS,
            cx,
        ));

        // Stretch an odd trailing local card across the full row width.
        let local_rows = pack_grid_rows(local_cards, local_cols, false);

        let store_chips: Vec<AnyElement> = model
            .store_indices
            .iter()
            .filter_map(|&ix| self.stores.get(ix))
            .map(|card| render_store_chip(card, online, &FOUND_STORE_IDS, None, cx))
            .collect();
        let store_rows = pack_grid_rows(store_chips, store_cols, true);

        let locate_btn = Button::new("found-locate-launcher")
            .debug_selector(|| "found-locate-launcher".into())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::FolderSearch)
            .label(t("manage.onboarding.launcher.locate"))
            .on_click(cx.listener(|this, _, window, cx| this.locate_launcher(window, cx)));

        v_flex()
            .id("found-sources-card")
            .debug_selector(|| "found-sources-card".into())
            .w_full()
            .p_5()
            .gap_4()
            .rounded(cx.theme().radius_lg)
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .when(signed_in, |col| {
                col.child(
                    div().child(
                        Tag::secondary()
                            .xsmall()
                            .child(t("manage.found.loading_hint")),
                    ),
                )
            })
            .when(!online, |col| {
                col.child(Alert::warning(
                    "found-offline",
                    t("manage.onboarding.stores.offline"),
                ))
            })
            .child(
                v_flex()
                    .gap_2p5()
                    .child(
                        row_between()
                            .gap_2()
                            .child(section_heading(
                                t("manage.onboarding.sources.on_this_computer"),
                                cx,
                            ))
                            .child(locate_btn),
                    )
                    .child(v_flex().gap_2p5().children(local_rows)),
            )
            .when(!store_rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .id("found-stores")
                        .debug_selector(|| "found-stores".into())
                        .gap_2p5()
                        .child(section_heading(t("manage.found.stores.title"), cx))
                        .child(v_flex().gap_2p5().children(store_rows)),
                )
            })
            .child(self.render_pc_launchers(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_width_accounts_for_sidebar_collapse_threshold() {
        // 1280px / 18px = 71.11 rem -> expanded sidebar leaves 57.36 rem (2 local / 3 store cols).
        let deck = content_width_rems(1280.0 / 18.0);
        assert_eq!(local_grid_cols(deck), 2);
        assert_eq!(store_grid_cols(deck), 3);

        // 960px / 18px = 53.33 rem -> collapsed sidebar leaves 49.08 rem (2 local / 2 store cols).
        let narrow = content_width_rems(960.0 / 18.0);
        assert_eq!(local_grid_cols(narrow), 2);
        assert_eq!(store_grid_cols(narrow), 2);
    }
}
