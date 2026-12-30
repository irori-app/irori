//! Step 1 of first-run onboarding ("Bring in your games"): two clear sections,
//! `On this computer` (detected launchers, local Steam library, and Emulators
//! and ROMs with one action per card and automatic primary focus progression)
//! and `Stores` (all 9 stores in a balanced 3x3 desktop / 2-column narrow grid).

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_core::Runner;
use irori_ui::i18n::t;
use irori_ui::models;

use super::OnboardingView;
use super::source_cards::{
    EmulationCardIds, SteamCardIds, StoreChipIds, XboxLocalCardIds, pack_grid_rows,
    render_emulation_card, render_launcher_card, render_steam_local_card, render_store_chip,
    render_xbox_local_card, section_heading,
};
use super::source_state::{
    LocalSourceId, OnboardingSourcesModel, local_grid_cols, store_grid_cols,
};
use crate::common::{PILL, row_between};
use irori_ui_dialogs::store_cards::{AccountSection, StoreCard, classify_card};

const STEAM_IDS: SteamCardIds = SteamCardIds {
    card: "onboarding-local-steam",
    connect: "onboarding-steam-connect",
    client: "onboarding-steam-client",
};

const XBOX_IDS: XboxLocalCardIds = XboxLocalCardIds {
    card: "onboarding-local-xbox",
    enable: "onboarding-xbox-enable",
};

const EMULATION_IDS: EmulationCardIds = EmulationCardIds {
    card: "onboarding-emulation-tile",
    roms: "onboarding-roms",
    setup: "onboarding-emulation-setup",
};

const STORE_IDS: StoreChipIds = StoreChipIds {
    signed_prefix: "onboarding-signed",
    login_prefix: "login",
    enable_login_prefix: "enable-login",
    steam_signed_sel: Some("onboarding-steam-signed-in"),
};

impl OnboardingView {
    fn disconnect_button(
        &self,
        id: String,
        label: SharedString,
        busy: bool,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let sel = id.clone();
        Button::new(SharedString::from(id))
            .debug_selector(move || sel.clone())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::Unlink)
            .label(label)
            .loading(busy)
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
    }

    fn render_onboarding_store_chip(
        &self,
        card: &StoreCard,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runner = card.runner.clone();
        let disconnecting = self.disconnecting.contains(&runner) || self.disconnecting_all;
        let disc_id = format!("onboarding-disconnect-{}", runner.id());
        let disc_sel = disc_id.clone();
        let disc_tip = t("manage.accounts.disconnect");
        let disconnect_btn = Button::new(SharedString::from(disc_id))
            .debug_selector(move || disc_sel.clone())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::Unlink)
            .accessibility_label(disc_tip.clone())
            .tooltip(disc_tip)
            .loading(disconnecting)
            .disabled(disconnecting)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.disconnect_store(runner.clone(), window, cx);
            }))
            .into_any_element();

        render_store_chip(card, online, &STORE_IDS, Some(disconnect_btn), cx)
    }

    pub(super) fn render_sources(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let online = models(cx).accounts.read(cx).online;
        let reading_steam = self.steam_ops.read(cx).reading;
        let vis_w_rems = f32::from(irori_ui::style::visible_size(window).width)
            / f32::from(window.rem_size()).max(1.0);
        let local_cols = local_grid_cols(vis_w_rems);
        let store_cols = store_grid_cols(vis_w_rems);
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
                    "onboarding-launcher",
                    "import",
                    launcher,
                    state,
                    model.primary_local == LocalSourceId::Launcher(launcher),
                    move |window, cx| {
                        if let Err(e) = view.update(cx, |this, cx| {
                            this.run_launcher_import(launcher, window, cx);
                        }) {
                            tracing::debug!("onboarding view dropped before import click: {e:#}");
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
                &STEAM_IDS,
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
                &XBOX_IDS,
                cx,
            ));
        }

        local_cards.push(render_emulation_card(
            self.rom_systems,
            self.installed_engines,
            false,
            model.primary_local == LocalSourceId::Emulation,
            &EMULATION_IDS,
            cx,
        ));

        // Never pad trailing local cards with blank spacers: an odd last card
        // stretches cleanly across the full row width.
        let local_rows = pack_grid_rows(local_cards, local_cols, false);

        let store_chips: Vec<AnyElement> = model
            .store_indices
            .iter()
            .filter_map(|&ix| self.stores.get(ix))
            .map(|card| self.render_onboarding_store_chip(card, online, cx))
            .collect();
        let store_rows = pack_grid_rows(store_chips, store_cols, true);

        let connected_runners: Vec<Runner> = self
            .stores
            .iter()
            .filter(|s| classify_card(s) == AccountSection::Connected)
            .map(|s| s.runner.clone())
            .collect();

        let locate_btn = Button::new("onboarding-locate-launcher")
            .debug_selector(|| "onboarding-locate-launcher".into())
            .xsmall()
            .ghost()
            .rounded(PILL)
            .icon(IconName::FolderSearch)
            .label(t("manage.onboarding.launcher.locate"))
            .on_click(cx.listener(|this, _, window, cx| this.locate_launcher(window, cx)));

        v_flex()
            .gap_4()
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xl()
                            .font_bold()
                            .child(t("manage.onboarding.stores.title")),
                    )
                    .when(!connected_runners.is_empty(), |row| {
                        let runners = connected_runners.clone();
                        row.child(self.disconnect_button(
                            "onboarding-disconnect-all".into(),
                            t("manage.accounts.disconnect_all"),
                            self.disconnecting_all,
                            move |this, window, cx| {
                                this.disconnect_all_stores(runners.clone(), window, cx)
                            },
                            cx,
                        ))
                    }),
            )
            .when(!online, |this| {
                this.child(Alert::warning(
                    "onboarding-offline",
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
                        .gap_2p5()
                        .child(section_heading(t("manage.found.stores.title"), cx))
                        .child(v_flex().gap_2p5().children(store_rows)),
                )
            })
            .into_any_element()
    }
}
