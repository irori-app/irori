use super::*;

fn basic(name: &str, parameters: &str) -> LaunchOption {
    LaunchOption::Basic {
        name: name.into(),
        parameters: parameters.into(),
    }
}

#[test]
fn one_or_no_option_starts_directly() {
    assert_eq!(decide(Vec::new(), None), LaunchChoice::Direct(None));
    let only = basic("Default", "");
    assert_eq!(
        decide(vec![only.clone()], Some(&basic("Gone", ""))),
        LaunchChoice::Direct(Some(only))
    );
}

#[test]
fn several_options_ask_with_last_used_preselected() {
    let options = vec![basic("Default", ""), basic("Safe mode", "-safe")];
    assert_eq!(
        decide(options.clone(), None),
        LaunchChoice::Ask {
            options: options.clone(),
            preselected: 0,
            remembered: false
        }
    );
    assert_eq!(
        decide(options.clone(), Some(&options[1])),
        LaunchChoice::Ask {
            options: options.clone(),
            preselected: 1,
            remembered: true
        }
    );
    // A remembered option that no longer exists falls back to the first.
    assert!(matches!(
        decide(options, Some(&basic("Old", ""))),
        LaunchChoice::Ask {
            preselected: 0,
            remembered: false,
            ..
        }
    ));
}

#[test]
fn labels_options() {
    crate::i18n::register();
    assert_eq!(option_text(&basic(" ", "")), ("Default".into(), None));
    assert_eq!(
        option_text(&basic("Safe mode", " -safe ")),
        ("Safe mode".into(), Some("-safe".into()))
    );
    assert_eq!(
        option_text(&LaunchOption::AltExe {
            executable: "bin/x64/Editor.exe".into()
        }),
        ("Editor.exe".into(), Some("bin/x64/Editor.exe".into()))
    );
    assert_eq!(
        option_text(&LaunchOption::Dlc {
            dlc_app_name: "d".into(),
            dlc_title: "Expansion".into()
        })
        .0,
        "Expansion"
    );
}
