use super::*;
use crate::env::HostEnv;
use crate::prefix::wine_spec;
use irori_core::WineKind;
use irori_settings_schema::{AppSettings, GameSettings, WineInstallation};

#[test]
fn forwards_other_programs_links() {
    for uri in [
        "ddnet:[::1]:8303",
        "anotherscheme:xyz",
        "someapp://join/1234?pass=abc",
        "steam://run/440",
        "Battle.Net://start",
        "x-game+launch:42",
        "mailto:me@example.com",
    ] {
        assert!(is_forwarded_uri(uri), "{uri}");
    }
}

#[test]
fn keeps_links_irori_opens_itself() {
    for uri in [
        "irori://launch/gog/1",
        "heroic://launch?appName=foo&runner=legendary",
        "HEROIC://launch/foo",
        "lutris:quake",
        "nxm://skyrim/mods/1/files/2",
        "ror2mm://v1/install/thunderstore.io/a/b/1.0.0/",
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
        "MAGNET:?xt=urn:btih:ABCDEF",
        "file:///home/me/setup.exe",
        "http://example.com",
        "https://example.com/page",
        "javascript:alert(1)",
        "data:text/html,hi",
        "about:blank",
    ] {
        assert!(!is_forwarded_uri(uri), "{uri}");
    }
}

#[test]
fn paths_commands_and_drives_are_not_links() {
    for arg in [
        "C:\\Games\\game.exe",
        "C:/Games/game.exe",
        "c:",
        "/home/me/setup.exe",
        "./a:b",
        "setup.exe",
        "refresh",
        "--launch",
        "-l",
        "gog/123",
        "1password:",
        "-x:y",
        "ddnet:",
        "",
    ] {
        assert!(!is_forwarded_uri(arg), "{arg}");
    }
}

#[test]
fn links_a_uri_never_holds_are_refused() {
    assert!(!is_forwarded_uri("ddnet:a b"));
    assert!(!is_forwarded_uri("ddnet:a\"b"));
    assert!(!is_forwarded_uri("ddnet:a\nb"));
    assert!(!is_forwarded_uri("ddnet:a\tb"));
    let long = format!("ddnet:{}", "a".repeat(MAX_LEN));
    assert!(!is_forwarded_uri(&long));
}

#[test]
fn scheme_is_lower_case_and_needs_two_characters() {
    assert_eq!(scheme("DDNet:1"), Some("ddnet".into()));
    assert_eq!(scheme("a+b-c.d:1"), Some("a+b-c.d".into()));
    assert_eq!(scheme("C:\\x"), None);
    assert_eq!(scheme("9p:x"), None);
    assert_eq!(scheme("no colon"), None);
}

fn context(kind: WineKind, umu: bool) -> WineContext {
    let bin = match kind {
        WineKind::Proton => "/p/GE/proton",
        _ => "/usr/bin/wine",
    };
    WineContext::new(
        WineInstallation {
            bin: bin.into(),
            kind,
            name: "build".into(),
            ..Default::default()
        },
        "/pfx".into(),
        umu,
        "/usr/bin/umu-run".into(),
    )
}

#[test]
fn wine_starts_the_link_as_one_argument() {
    let uri = "ddnet:[::1]:8303";
    let (app, gs, host) = (
        AppSettings::default(),
        GameSettings::default(),
        HostEnv::default(),
    );
    let spec = |wc: &WineContext| wine_spec(&app, &gs, wc, &wine_command(wc, uri), &host);

    let wine = context(WineKind::Wine, false);
    let s = spec(&wine);
    assert_eq!(s.program, std::path::PathBuf::from("/usr/bin/wine"));
    assert_eq!(s.args, ["start", uri]);
    assert!(!s.env.contains_key("UMU_CONTAINER_NSENTER"));

    let proton = context(WineKind::Proton, false);
    let s = spec(&proton);
    assert_eq!(s.args, ["runinprefix", "start", "/wait", uri]);
    assert_eq!(s.env["PROTON_VERB"], "runinprefix");
    assert!(!s.env.contains_key("UMU_CONTAINER_NSENTER"));

    let umu = context(WineKind::Proton, true);
    let s = spec(&umu);
    assert_eq!(s.program, std::path::PathBuf::from("/usr/bin/umu-run"));
    assert_eq!(s.args, ["start", "/wait", uri]);
    assert_eq!(s.env["PROTON_VERB"], "runinprefix");
    assert_eq!(s.env["UMU_CONTAINER_NSENTER"], "1");
}
