//! `LaunchersPort` implementation backed by `irori_launchers::LaunchersStore`.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use irori_core::Store as _;
use irori_launchers::{
    LauncherKind as StoreKind, LauncherSignIn as RawSignIn, LaunchersStore,
    XboxOnlineState as RawOnlineState,
};
use irori_settings_schema::{EnvVar, OpContext, WineInstallation};
use irori_ui::store_ports::launchers::{
    LauncherKind, LauncherSetup, LauncherSignIn, LauncherStatus, LaunchersPort, XboxAccountStatus,
    XboxFriend, XboxFriends, XboxOnlineState, XboxStatus,
};

struct LaunchersPortImpl(Arc<LaunchersStore>);

pub(super) fn new(store: Arc<LaunchersStore>) -> Arc<dyn LaunchersPort> {
    Arc::new(LaunchersPortImpl(store))
}

bidir_enum!(from_store_kind, to_store_kind, StoreKind, LauncherKind, { BattleNet, EaApp, Ubisoft, Rockstar, TapTap });
oneway_enum!(from_sign_in, RawSignIn => LauncherSignIn, { SignedIn, SignedOut, Unknown });
oneway_enum!(from_online_state, RawOnlineState => XboxOnlineState, { Online, Away, Offline });

fn map_kinds(kinds: Vec<StoreKind>) -> Vec<LauncherKind> {
    kinds.into_iter().map(from_store_kind).collect()
}

#[irori_core::async_trait]
impl LaunchersPort for LaunchersPortImpl {
    fn default_prefix(&self, launcher: LauncherKind) -> PathBuf {
        self.0.default_prefix(to_store_kind(launcher))
    }
    fn statuses(&self) -> Vec<LauncherStatus> {
        self.0.statuses().into_iter().map(|s| move_fields!(s => LauncherStatus {
            installed, games;
            launcher: from_store_kind(s.launcher),
            setup: s.setup.map(|st| move_fields!(st => LauncherSetup { prefix, wine, set_up_at, settings })),
            sign_in: from_sign_in(s.sign_in),
        })).collect()
    }
    fn xbox_status(&self) -> XboxStatus {
        let s = self.0.xbox_status();
        move_fields!(s => XboxStatus { supported, app_installed, games })
    }
    fn xbox_account_status(&self) -> XboxAccountStatus {
        let s = self.0.xbox_account_status();
        move_fields!(s => XboxAccountStatus { available, gamertag, expired, titles })
    }
    fn has_xbox_account(&self) -> bool {
        self.0.has_xbox_account()
    }
    async fn xbox_friends(&self, force: bool) -> Result<Option<XboxFriends>> {
        Ok(self.0.xbox_friends(force).await?.map(|f| XboxFriends {
            list: f.list.into_iter().map(|i| move_fields!(i => XboxFriend {
                xuid, gamertag, picture, playing, follows_back, favorite;
                state: from_online_state(i.state),
            })).collect(),
            read_at: f.read_at,
        }))
    }
    async fn open_xbox_app(&self) -> Result<()> {
        self.0.open_xbox_app().await
    }
    fn wine_launchers(&self) -> Vec<LauncherKind> {
        map_kinds(self.0.wine_launchers())
    }
    fn known_launchers(&self) -> Vec<LauncherKind> {
        map_kinds(self.0.known_launchers())
    }
    fn program(&self, launcher: LauncherKind) -> Option<PathBuf> {
        self.0.program(to_store_kind(launcher))
    }
    async fn set_up(&self, launcher: LauncherKind, wine: Option<WineInstallation>, prefix: Option<PathBuf>, ctx: &OpContext) -> Result<()> {
        self.0.set_up(to_store_kind(launcher), wine, prefix, ctx).await
    }
    async fn open(&self, launcher: LauncherKind) -> Result<()> {
        self.0.open(to_store_kind(launcher)).await
    }
    async fn adopt(&self, launcher: LauncherKind, prefix: PathBuf, wine: Option<WineInstallation>) -> Result<()> {
        self.0.adopt(to_store_kind(launcher), prefix, wine).await
    }
    async fn close(&self, launcher: LauncherKind) -> Result<()> {
        self.0.close(to_store_kind(launcher)).await
    }
    fn wine_settings(&self, launcher: LauncherKind) -> Option<(WineInstallation, Vec<EnvVar>)> {
        self.0.wine_settings(to_store_kind(launcher))
    }
    async fn set_wine_settings(&self, launcher: LauncherKind, wine: WineInstallation, variables: Vec<EnvVar>) -> Result<()> {
        self.0.set_wine_settings(to_store_kind(launcher), wine, variables).await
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
#[path = "launchers_tests.rs"]
mod tests;
