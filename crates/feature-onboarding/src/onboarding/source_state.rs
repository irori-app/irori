//! Headless view-model and primary-action progression for Onboarding Step 1
//! ("Bring in your games"): separates local sources (`On this computer`) from
//! store account sign-ins (`Stores`).

use irori_core::Runner;
use irori_ui::hooks::ImportSummary;
use irori_ui::store_ports::launchers::XboxStatus;

use super::launchers::{ImportState, Imports, Launcher};
use super::store_is_signed_in;
use irori_ui_dialogs::store_cards::StoreCard;

/// Identifies one card in the `On this computer` section so the primary accent
/// and initial keyboard/D-pad focus advance automatically as each local source
/// finishes importing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LocalSourceId {
    Launcher(Launcher),
    Steam,
    XboxApp,
    Emulation,
}

/// Pure layout model computed from `OnboardingView` state for Step 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OnboardingSourcesModel {
    pub(super) show_steam_local: bool,
    pub(super) show_xbox_local: bool,
    pub(super) primary_local: LocalSourceId,
    /// Indices into `stores`, with `Runner::Steam` placed first so all 9 stores
    /// form a balanced 3x3 desktop grid (2 columns on narrow viewports).
    pub(super) store_indices: Vec<usize>,
    /// Count of stores with a signed-in account (excluding local-only Steam).
    pub(super) signed_in_stores: usize,
}

impl OnboardingSourcesModel {
    #[cfg(test)]
    pub(super) fn build(launchers: &Imports, stores: &[StoreCard]) -> Self {
        Self::build_with_xbox(launchers, stores, None, false)
    }

    pub(super) fn build_with_xbox(
        launchers: &Imports,
        stores: &[StoreCard],
        xbox_status: Option<XboxStatus>,
        third_party_launchers: bool,
    ) -> Self {
        let steam_card = stores
            .iter()
            .find(|s| s.runner == Runner::Steam && !s.disabled);
        let show_steam_local = steam_card.is_some();
        let steam_actionable = steam_card.is_some_and(|card| {
            let signed_in = store_is_signed_in(card);
            let client = card.steam_client.as_ref();
            let loaded = client.is_some_and(|cl| cl.read_at.is_some());
            let suggest = client.is_some_and(|cl| cl.suggest());
            !signed_in && !loaded && (!card.steam_local || suggest)
        });

        let show_xbox_local =
            xbox_status.is_some_and(|x| x.supported && (x.games > 0 || x.app_installed));
        let xbox_actionable = show_xbox_local && !third_party_launchers;

        let first_idle_launcher = launchers
            .entries
            .iter()
            .find(|(_, st)| matches!(st, ImportState::Idle))
            .map(|(l, _)| *l);

        let primary_local = if let Some(l) = first_idle_launcher {
            LocalSourceId::Launcher(l)
        } else if steam_actionable {
            LocalSourceId::Steam
        } else if xbox_actionable {
            LocalSourceId::XboxApp
        } else {
            LocalSourceId::Emulation
        };

        let mut store_indices = Vec::with_capacity(stores.len());
        if let Some(steam_ix) = stores.iter().position(|s| s.runner == Runner::Steam) {
            store_indices.push(steam_ix);
        }
        for (ix, card) in stores.iter().enumerate() {
            if card.runner != Runner::Steam && !card.disabled {
                store_indices.push(ix);
            }
        }
        for (ix, card) in stores.iter().enumerate() {
            if card.runner != Runner::Steam && card.disabled {
                store_indices.push(ix);
            }
        }

        let signed_in_stores = stores.iter().filter(|s| store_is_signed_in(s)).count();

        Self {
            show_steam_local,
            show_xbox_local,
            primary_local,
            store_indices,
            signed_in_stores,
        }
    }
}

/// Compact comma-joined list of store names signed in by a Heroic import
/// (for example `"Epic Games, GOG"`), or `None` when none were brought over.
pub(super) fn heroic_stores_label(summary: &ImportSummary) -> Option<String> {
    if summary.stores.is_empty() {
        return None;
    }
    Some(summary.stores.join(", "))
}

/// Number of store columns for the `Stores` grid at `visible_width_rems`.
pub(super) fn store_grid_cols(visible_width_rems: f32) -> usize {
    if visible_width_rems >= 52.0 {
        3
    } else if visible_width_rems >= 32.0 {
        2
    } else {
        1
    }
}

/// Number of local source columns for `On this computer` at `visible_width_rems`.
pub(super) fn local_grid_cols(visible_width_rems: f32) -> usize {
    if visible_width_rems >= 42.0 { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use irori_core::StoreAccount;
    use irori_ui::hooks::LutrisSummary;

    use super::*;
    use crate::onboarding::launchers::ImportOutcome;

    fn card(runner: Runner, disabled: bool, signed_in: bool) -> StoreCard {
        StoreCard {
            runner: runner.clone(),
            user: signed_in.then(|| "Alex".into()),
            games: 0,
            installed: 0,
            disabled,
            steam_local: runner == Runner::Steam,
            expired: None,
            local: false,
            accounts: if signed_in {
                vec![StoreAccount {
                    slot: "main".into(),
                    account_id: "u1".into(),
                    display_name: "Alex".into(),
                    signed_in: true,
                    games: 10,
                    installed: 4,
                    expired: None,
                }]
            } else {
                Vec::new()
            },
            can_add: false,
            steam_client: (runner == Runner::Steam).then(|| {
                irori_ui::store_ports::steam::ClientLibraryState {
                    steam_found: true,
                    can_restart_steam: true,
                    signed_in,
                    ..Default::default()
                }
            }),
            steam_hidden: None,
            steam_hidden_chip: None,
            steam_waiting: None,
            xbox_live_connected: false,
        }
    }

    #[test]
    fn primary_local_advances_across_launchers_steam_and_emulation() {
        let mut imports = Imports::new(&[Launcher::Heroic, Launcher::Lutris]);
        let stores = vec![
            card(Runner::Legendary, false, false),
            card(Runner::Steam, false, false),
            card(Runner::Psn, true, false),
        ];

        let m1 = OnboardingSourcesModel::build(&imports, &stores);
        assert_eq!(m1.primary_local, LocalSourceId::Launcher(Launcher::Heroic));
        assert_eq!(m1.store_indices, vec![1, 0, 2]);
        assert_eq!(m1.signed_in_stores, 0);

        imports.finish(
            Launcher::Heroic,
            Ok(ImportOutcome::Heroic(ImportSummary {
                stores: vec!["Epic Games".into()],
                ..Default::default()
            })),
        );
        let m2 = OnboardingSourcesModel::build(&imports, &stores);
        assert_eq!(m2.primary_local, LocalSourceId::Launcher(Launcher::Lutris));

        imports.finish(
            Launcher::Lutris,
            Ok(ImportOutcome::Launcher(LutrisSummary::default())),
        );
        let m3 = OnboardingSourcesModel::build(&imports, &stores);
        assert_eq!(m3.primary_local, LocalSourceId::Steam);

        let signed_stores = vec![
            card(Runner::Legendary, false, true),
            card(Runner::Steam, false, true),
            card(Runner::Psn, true, false),
        ];
        let m4 = OnboardingSourcesModel::build(&imports, &signed_stores);
        assert_eq!(m4.primary_local, LocalSourceId::Emulation);
        assert_eq!(m4.signed_in_stores, 2);
    }

    #[test]
    fn zero_launchers_and_loaded_steam_highlights_emulation() {
        let imports = Imports::new(&[]);
        let mut steam = card(Runner::Steam, false, false);
        if let Some(cl) = steam.steam_client.as_mut() {
            cl.read_at = Some(1_700_000_000);
            cl.games = 38;
        }
        let stores = vec![steam];
        let model = OnboardingSourcesModel::build(&imports, &stores);
        assert!(model.show_steam_local);
        assert!(!model.show_xbox_local);
        assert_eq!(model.primary_local, LocalSourceId::Emulation);
        assert_eq!(model.signed_in_stores, 0);
    }

    #[test]
    fn windows_xbox_source_shows_and_advances_primary_highlight() {
        let imports = Imports::new(&[]);
        let stores = vec![card(Runner::Legendary, false, false)];
        let status = XboxStatus {
            supported: true,
            app_installed: true,
            games: 3,
        };

        let disabled =
            OnboardingSourcesModel::build_with_xbox(&imports, &stores, Some(status), false);
        assert!(disabled.show_xbox_local);
        assert_eq!(disabled.primary_local, LocalSourceId::XboxApp);

        let enabled =
            OnboardingSourcesModel::build_with_xbox(&imports, &stores, Some(status), true);
        assert!(enabled.show_xbox_local);
        assert_eq!(enabled.primary_local, LocalSourceId::Emulation);

        let unsupported = OnboardingSourcesModel::build_with_xbox(
            &imports,
            &stores,
            Some(XboxStatus {
                supported: false,
                app_installed: false,
                games: 0,
            }),
            false,
        );
        assert!(!unsupported.show_xbox_local);
    }
}
