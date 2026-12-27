use super::*;

const LIST_ALL: &str = "Using winetricks 20250102 - sha256sum: abc
===== apps =====
7zip                     7-Zip 24.09 (Igor Pavlov, 2024) [downloadable]
===== benchmarks =====
3dmark03                 3D Mark 03 (Futuremark, 2003)
===== dlls =====
d3dx9                    MS d3dx9_??.dll from DirectX 9 redistributable (Microsoft, 2010) [downloadable]
vcrun2019                Visual C++ 2015-2019 libraries (Microsoft, 2019) [downloadable]
===== fonts =====
corefonts                MS Arial, Courier, Times fonts (Microsoft, 2008) [downloadable]
===== prefix =====
apps
dlls
===== settings =====
autostart_winedbg=disabled Prevent winedbg from launching when an unhandled exception occurs
bad                      Fake verb that always returns false
win10                    Set Windows version to Windows 10
";

#[test]
fn list_all_keeps_installable_categories() {
    let verbs = parse_list_all(LIST_ALL);
    let names: Vec<&str> = verbs.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "7zip",
            "d3dx9",
            "vcrun2019",
            "corefonts",
            "autostart_winedbg=disabled",
            "win10"
        ]
    );
    let vc = &verbs[2];
    assert_eq!(vc.category, VerbCategory::Dlls);
    assert_eq!(
        vc.description,
        "Visual C++ 2015-2019 libraries (Microsoft, 2019)"
    );
    assert_eq!(
        verbs[4].description,
        "Prevent winedbg from launching when an unhandled exception occurs"
    );
}

#[test]
fn search_matches_all_tokens_and_ranks_name_prefixes_first() {
    let verbs = parse_list_all(LIST_ALL);
    let names = |q: &str, c| {
        filter_verbs(&verbs, q, c)
            .into_iter()
            .map(|i| verbs[i].name.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("VCRUN", None), vec!["vcrun2019"]);
    assert_eq!(names("microsoft fonts", None), vec!["corefonts"]);
    assert_eq!(names("", Some(VerbCategory::Settings)).len(), 2);
    // "win10" starts with "win"; "autostart_winedbg" only contains it.
    assert_eq!(
        names("win", Some(VerbCategory::Settings)),
        vec!["win10", "autostart_winedbg=disabled"]
    );
    assert!(names("nothing like this", None).is_empty());
}

#[test]
fn winetricks_log_is_deduplicated() {
    assert_eq!(
        parse_winetricks_log("vcrun2019\n\ncorefonts\nvcrun2019\n-q\n"),
        vec!["vcrun2019".to_string(), "corefonts".to_string()]
    );
}
