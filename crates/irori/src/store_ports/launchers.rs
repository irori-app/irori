//! `LaunchersPort` implementation backed by `irori_launchers::LaunchersStore`.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{EnvVar, OpContext, Store as _, WineInstallation};
use irori_launchers::LaunchersStore;
use irori_ui::store_ports::launchers::{
    LauncherKind, LauncherSetup, LauncherSignIn, LauncherStatus, LaunchersPort, XboxAccountStatus,
    XboxFriend, XboxFriends, XboxOnlineState, XboxStatus,
};

struct LaunchersPortImpl(Arc<LaunchersStore>);

pub(super) fn new(store: Arc<LaunchersStore>) -> Arc<dyn LaunchersPort> {
    Arc::new(LaunchersPortImpl(store))
}

fn to_store_kind(kind: LauncherKind) -> irori_launchers::LauncherKind {
    match kind {
        LauncherKind::BattleNet => irori_launchers::LauncherKind::BattleNet,
        LauncherKind::EaApp => irori_launchers::LauncherKind::EaApp,
        LauncherKind::Ubisoft => irori_launchers::LauncherKind::Ubisoft,
        LauncherKind::Rockstar => irori_launchers::LauncherKind::Rockstar,
    }
}

fn from_store_kind(kind: irori_launchers::LauncherKind) -> LauncherKind {
    match kind {
        irori_launchers::LauncherKind::BattleNet => LauncherKind::BattleNet,
        irori_launchers::LauncherKind::EaApp => LauncherKind::EaApp,
        irori_launchers::LauncherKind::Ubisoft => LauncherKind::Ubisoft,
        irori_launchers::LauncherKind::Rockstar => LauncherKind::Rockstar,
    }
}

fn from_sign_in(s: irori_launchers::LauncherSignIn) -> LauncherSignIn {
    match s {
        irori_launchers::LauncherSignIn::SignedIn => LauncherSignIn::SignedIn,
        irori_launchers::LauncherSignIn::SignedOut => LauncherSignIn::SignedOut,
        irori_launchers::LauncherSignIn::Unknown => LauncherSignIn::Unknown,
    }
}

#[irori_core::async_trait]
impl LaunchersPort for LaunchersPortImpl {
    fn default_prefix(&self, launcher: LauncherKind) -> PathBuf {
        self.0.default_prefix(to_store_kind(launcher))
    }

    fn statuses(&self) -> Vec<LauncherStatus> {
        self.0
            .statuses()
            .into_iter()
            .map(|s| LauncherStatus {
                launcher: from_store_kind(s.launcher),
                setup: s.setup.map(|st| LauncherSetup {
                    prefix: st.prefix,
                    wine: st.wine,
                    set_up_at: st.set_up_at,
                    settings: st.settings,
                }),
                installed: s.installed,
                games: s.games,
                sign_in: from_sign_in(s.sign_in),
            })
            .collect()
    }

    fn xbox_status(&self) -> XboxStatus {
        let s = self.0.xbox_status();
        XboxStatus {
            supported: s.supported,
            app_installed: s.app_installed,
            games: s.games,
        }
    }

    fn xbox_account_status(&self) -> XboxAccountStatus {
        let s = self.0.xbox_account_status();
        XboxAccountStatus {
            available: s.available,
            gamertag: s.gamertag,
            expired: s.expired,
            titles: s.titles,
        }
    }

    fn has_xbox_account(&self) -> bool {
        self.0.has_xbox_account()
    }

    async fn xbox_friends(&self, force: bool) -> Result<Option<XboxFriends>> {
        Ok(self.0.xbox_friends(force).await?.map(|f| XboxFriends {
            list: f
                .list
                .into_iter()
                .map(|item| XboxFriend {
                    xuid: item.xuid,
                    gamertag: item.gamertag,
                    picture: item.picture,
                    state: match item.state {
                        irori_launchers::XboxOnlineState::Online => XboxOnlineState::Online,
                        irori_launchers::XboxOnlineState::Away => XboxOnlineState::Away,
                        irori_launchers::XboxOnlineState::Offline => XboxOnlineState::Offline,
                    },
                    playing: item.playing,
                    follows_back: item.follows_back,
                    favorite: item.favorite,
                })
                .collect(),
            read_at: f.read_at,
        }))
    }

    async fn open_xbox_app(&self) -> Result<()> {
        self.0.open_xbox_app().await
    }

    fn wine_launchers(&self) -> Vec<LauncherKind> {
        self.0
            .wine_launchers()
            .into_iter()
            .map(from_store_kind)
            .collect()
    }

    fn known_launchers(&self) -> Vec<LauncherKind> {
        self.0
            .known_launchers()
            .into_iter()
            .map(from_store_kind)
            .collect()
    }

    fn program(&self, launcher: LauncherKind) -> Option<PathBuf> {
        self.0.program(to_store_kind(launcher))
    }

    async fn set_up(
        &self,
        launcher: LauncherKind,
        wine: Option<WineInstallation>,
        prefix: Option<PathBuf>,
        ctx: &OpContext,
    ) -> Result<()> {
        self.0
            .set_up(to_store_kind(launcher), wine, prefix, ctx)
            .await
    }

    async fn open(&self, launcher: LauncherKind) -> Result<()> {
        self.0.open(to_store_kind(launcher)).await
    }

    async fn adopt(
        &self,
        launcher: LauncherKind,
        prefix: PathBuf,
        wine: Option<WineInstallation>,
    ) -> Result<()> {
        self.0.adopt(to_store_kind(launcher), prefix, wine).await
    }

    async fn close(&self, launcher: LauncherKind) -> Result<()> {
        self.0.close(to_store_kind(launcher)).await
    }

    fn wine_settings(&self, launcher: LauncherKind) -> Option<(WineInstallation, Vec<EnvVar>)> {
        self.0.wine_settings(to_store_kind(launcher))
    }

    async fn set_wine_settings(
        &self,
        launcher: LauncherKind,
        wine: WineInstallation,
        variables: Vec<EnvVar>,
    ) -> Result<()> {
        self.0
            .set_wine_settings(to_store_kind(launcher), wine, variables)
            .await
    }

    async fn forget(&self, launcher: LauncherKind) -> Result<()> {
        self.0.forget(to_store_kind(launcher)).await
    }

    async fn refresh(&self, full: bool) -> Result<()> {
        self.0.refresh(full).await
    }

    async fn logout(&self) -> Result<()> {
        self.0.logout().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{AppSettings, EventBus, WineKind};

    #[test]
    fn launcher_kind_and_sign_in_conversions_round_trip() {
        assert_eq!(
            irori_ui::store_ports::launchers::XBOX_APP,
            irori_launchers::XBOX_APP
        );
        assert_eq!(
            LauncherKind::ALL.len(),
            irori_launchers::LauncherKind::ALL.len()
        );
        for kind in LauncherKind::ALL {
            let store_kind = to_store_kind(kind);
            assert_eq!(from_store_kind(store_kind), kind);
            assert_eq!(kind.id(), store_kind.id());
            assert_eq!(kind.display_name(), store_kind.display_name());
            assert_eq!(LauncherKind::from_id(kind.id()), Some(kind));
        }
        assert_eq!(
            from_sign_in(irori_launchers::LauncherSignIn::SignedIn),
            LauncherSignIn::SignedIn
        );
        assert_eq!(
            from_sign_in(irori_launchers::LauncherSignIn::SignedOut),
            LauncherSignIn::SignedOut
        );
        assert_eq!(
            from_sign_in(irori_launchers::LauncherSignIn::Unknown),
            LauncherSignIn::Unknown
        );
    }

    #[tokio::test]
    async fn launchers_port_offline_status_adopt_wine_settings_and_forget() {
        let dir = tempfile::tempdir().unwrap();
        let store = LaunchersStore::with_dirs(
            EventBus::new(),
            Arc::new(|| Arc::new(AppSettings::default())),
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        let port = new(store);

        assert!(!port.has_xbox_account());
        assert_eq!(port.xbox_account_status().gamertag, None);
        assert_eq!(port.xbox_status().games, 0);
        assert!(port.known_launchers().is_empty());
        assert!(
            !port
                .default_prefix(LauncherKind::BattleNet)
                .as_os_str()
                .is_empty()
        );
        assert_eq!(port.statuses().len(), LauncherKind::ALL.len());
        assert!(port.wine_settings(LauncherKind::BattleNet).is_none());

        // Adopt a prefix containing a fake Battle.net executable, update wine settings, then forget.
        let prefix = dir.path().join("bnet-prefix");
        let bnet_exe = prefix.join("drive_c/Program Files (x86)/Battle.net/Battle.net.exe");
        std::fs::create_dir_all(bnet_exe.parent().unwrap()).unwrap();
        std::fs::write(&bnet_exe, b"MZ").unwrap();

        let wine = WineInstallation {
            bin: "/opt/proton/bin/wine".into(),
            name: "Test Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        };
        if cfg!(windows) {
            // Windows discovers native launchers directly instead of adopting Wine prefixes.
            let err = port
                .adopt(LauncherKind::BattleNet, prefix.clone(), Some(wine.clone()))
                .await
                .unwrap_err();
            assert!(
                format!("{err:#}").contains("Windows"),
                "expected Windows-specific error from adopt, got {err:#}"
            );
            return;
        }
        port.adopt(LauncherKind::BattleNet, prefix.clone(), Some(wine.clone()))
            .await
            .unwrap();
        assert_eq!(port.known_launchers(), vec![LauncherKind::BattleNet]);

        let statuses = port.statuses();
        let bnet = statuses
            .iter()
            .find(|s| s.launcher == LauncherKind::BattleNet)
            .expect("BattleNet status present");
        let setup = bnet.setup.as_ref().expect("setup persisted after adopt");
        assert_eq!(setup.prefix, prefix);
        assert_eq!(setup.wine.name, "Test Proton");

        let vars = vec![EnvVar {
            key: "DXVK_HUD".into(),
            value: "fps".into(),
        }];
        port.set_wine_settings(LauncherKind::BattleNet, wine.clone(), vars.clone())
            .await
            .unwrap();
        let (saved_wine, saved_vars) = port
            .wine_settings(LauncherKind::BattleNet)
            .expect("wine settings saved");
        assert_eq!(saved_wine.name, wine.name);
        assert_eq!(saved_vars, vars);

        port.forget(LauncherKind::BattleNet).await.unwrap();
        assert!(port.wine_settings(LauncherKind::BattleNet).is_none());
    }
}
