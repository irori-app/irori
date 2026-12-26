use super::*;

fn accounts(users: &[(Runner, bool)]) -> AccountsModel {
    let local = || UserInfo {
        account_id: "local".into(),
        display_name: "Local".into(),
    };
    AccountsModel {
        users: users
            .iter()
            .map(|(runner, signed_in)| (runner.clone(), signed_in.then(local)))
            .collect(),
        accounts: BTreeMap::new(),
        expired: BTreeMap::new(),
        online: true,
    }
}

#[test]
fn stores_without_accounts_do_not_count_as_logged_in() {
    let fresh = accounts(&[
        (Runner::Legendary, false),
        (Runner::Gog, false),
        (Runner::Steam, true),
        (Runner::Sideload, true),
        (Runner::Emulation, true),
        (Runner::Launchers, true),
    ]);
    assert!(!fresh.any_logged_in());

    let signed_in = accounts(&[(Runner::Gog, true), (Runner::Emulation, true)]);
    assert!(signed_in.any_logged_in());
}
