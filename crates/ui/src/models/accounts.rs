//! Connected store accounts and online connectivity snapshot.

use std::collections::BTreeMap;

use irori_core::{Runner, StoreAccount, UserInfo};

/// Accounts of every store and connectivity.
pub struct AccountsModel {
    pub users: BTreeMap<Runner, Option<UserInfo>>,
    /// Every account of each store with accounts, in the store's order.
    pub accounts: BTreeMap<Runner, Vec<StoreAccount>>,
    /// Stores whose saved login was refused, with the store's reason.
    pub expired: BTreeMap<Runner, String>,
    pub online: bool,
}

impl AccountsModel {
    pub fn user(&self, runner: &Runner) -> Option<&UserInfo> {
        self.users.get(runner).and_then(Option::as_ref)
    }

    /// The store's accounts (signed in, or signed out with games installed).
    pub fn accounts(&self, runner: &Runner) -> &[StoreAccount] {
        self.accounts.get(runner).map_or(&[], Vec::as_slice)
    }

    pub fn is_logged_in(&self, runner: &Runner) -> bool {
        self.user(runner).is_some()
    }

    /// The store refused the saved login; the user must log in again.
    pub fn login_expired(&self, runner: &Runner) -> Option<&str> {
        self.expired.get(runner).map(String::as_str)
    }

    /// Whether the user is signed in to a store with accounts.
    pub fn any_logged_in(&self) -> bool {
        self.users
            .iter()
            .any(|(r, u)| r.has_account() && u.is_some())
    }

    /// Whether any store or account slot has an expired login that needs attention.
    pub fn any_expired(&self) -> bool {
        !self.expired.is_empty()
            || self
                .accounts
                .values()
                .flatten()
                .any(|a| a.expired.is_some())
    }
}
