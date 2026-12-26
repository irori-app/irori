use super::*;
use anyhow::Context as _;

#[test]
fn finds_an_expired_login_under_context() {
    let e = anyhow::Error::new(SessionExpired::new(Runner::Gog, "GOG answered 401"))
        .context("Could not refresh the GOG library");
    let found = SessionExpired::of(&e).expect("still visible under context");
    assert_eq!(found.runner, Runner::Gog);
    let other: anyhow::Result<()> = Err(anyhow::anyhow!("timed out")).context("refreshing");
    assert!(SessionExpired::of(&other.unwrap_err()).is_none());
}

#[test]
fn finds_an_approval_under_context_and_keeps_its_url_out_of_debug() {
    let url = "https://login.live.com/ppsecure/InlineConnect.srf?token=secret";
    let e = anyhow::Error::new(LoginApproval::new(url)).context("Signing in to Xbox");
    let found = LoginApproval::of(&e).expect("still visible under context");
    assert_eq!(found.url, url);
    assert!(!format!("{found:?}").contains("secret"));
    assert!(!format!("{e:#}").contains("secret"));
    assert!(LoginApproval::of(&anyhow::anyhow!("timed out")).is_none());
}

#[test]
fn native_store_descriptor_preserves_all_13_runners() {
    for runner in Runner::ALL {
        let desc = StoreDescriptor::native(
            runner.clone(),
            runner.manages_installs(),
            false,
            matches!(runner, Runner::Legendary | Runner::Gog),
            matches!(
                runner,
                Runner::Itch | Runner::Zoom | Runner::Recomp | Runner::Sideload
            ),
        );
        assert_eq!(desc.runner, runner);
        assert_eq!(desc.display_name, runner.store_name());
        assert_eq!(desc.short_name, runner.short_name());
        assert_eq!(desc.icon, StoreIconHint::Builtin);
        assert_eq!(
            desc.capabilities.manages_installs,
            runner.manages_installs()
        );
        assert_eq!(desc.capabilities.read_only, runner.is_read_only());
        assert_eq!(desc.capabilities.has_client, runner.has_client());
        assert_eq!(desc.capabilities.has_account, runner.has_account());
        assert_eq!(
            desc.capabilities.optional_account,
            runner.has_optional_account()
        );
        assert_eq!(
            desc.capabilities.refreshes_offline,
            matches!(
                runner,
                Runner::Steam
                    | Runner::Launchers
                    | Runner::Emulation
                    | Runner::Sideload
                    | Runner::Recomp
            )
        );
        assert_eq!(
            desc.capabilities.auto_group_copies,
            !matches!(runner, Runner::Sideload | Runner::Emulation)
        );
        assert_eq!(desc.capabilities.store_prepare, runner.has_store_prepare());
    }
}
