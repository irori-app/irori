use super::*;

#[test]
fn moving_up_swaps_with_the_one_before() {
    let named = |n: &str| UserAction {
        name: n.into(),
        target: "x".into(),
        ..Default::default()
    };
    let list = vec![named("a"), named("b"), named("c")];
    let names = |l: Vec<UserAction>| l.into_iter().map(|a| a.name).collect::<Vec<_>>();
    assert_eq!(names(moved_up(list.clone(), 2)), ["a", "c", "b"]);
    assert_eq!(names(moved_up(list.clone(), 0)), ["a", "b", "c"]);
    assert_eq!(names(moved_up(list, 9)), ["a", "b", "c"]);
}

#[test]
fn steam_proton_games_allow_prefix_in_actions_on_linux_only() {
    use irori_core::{InstallPlatform, Runner};
    assert!(prefix_possible_for(
        Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(!prefix_possible_for(
        Runner::Steam,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux,
    ));
    assert!(!prefix_possible_for(
        Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Mac,
    ));
    assert!(!prefix_possible_for(
        Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Windows,
    ));
    assert!(!prefix_possible_for(
        Runner::Launchers,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(prefix_possible_for(
        Runner::Gog,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(!prefix_possible_for(
        Runner::Gog,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux,
    ));
    assert!(!prefix_possible_for(
        Runner::Gog,
        Some(InstallPlatform::Windows),
        HostPlatform::Windows,
    ));
}
