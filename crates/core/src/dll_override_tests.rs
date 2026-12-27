use super::*;

#[test]
fn modes_read_wine_and_lutris_spellings() {
    for (text, mode) in [
        ("n", DllMode::Native),
        ("native", DllMode::Native),
        ("B", DllMode::Builtin),
        ("n,b", DllMode::NativeThenBuiltin),
        ("native, builtin", DllMode::NativeThenBuiltin),
        ("builtin,native", DllMode::BuiltinThenNative),
        ("disabled", DllMode::Disabled),
        ("d", DllMode::Disabled),
        ("", DllMode::Disabled),
    ] {
        assert_eq!(DllMode::parse(text), Some(mode), "{text}");
    }
    for text in ["x", "n,n", "n,b,d", "native;builtin"] {
        assert_eq!(DllMode::parse(text), None, "{text}");
    }
}

#[test]
fn names_refuse_what_would_break_the_variable() {
    assert_eq!(dll_name(" d3d11.dll ").as_deref(), Some("d3d11.dll"));
    assert_eq!(
        dll_name("powershell.exe").as_deref(),
        Some("powershell.exe")
    );
    for bad in ["", " ", "a=b", "a;b", "a,b", "a b", "C:\\x.dll", "../x"] {
        assert_eq!(dll_name(bad), None, "{bad}");
    }
}

#[test]
fn several_names_share_a_mode() {
    let list = DllOverride::several("nvapi,nvapi64", "disabled").unwrap();
    assert_eq!(
        list,
        [
            DllOverride::new("nvapi", "d").unwrap(),
            DllOverride::new("nvapi64", "d").unwrap()
        ]
    );
    assert_eq!(DllOverride::several("nvapi", "maybe"), None);
    assert_eq!(DllOverride::several("", "n"), None);
}

#[test]
fn merging_replaces_the_same_dll() {
    let mut list = vec![
        DllOverride::new("dxgi", "n").unwrap(),
        DllOverride::new("d3d9", "b").unwrap(),
    ];
    merge(
        &mut list,
        [
            DllOverride::new("DXGI.dll", "b").unwrap(),
            DllOverride::new("xinput1_3", "n,b").unwrap(),
        ],
    );
    let pairs: Vec<_> = list.iter().filter_map(DllOverride::wine_pair).collect();
    assert_eq!(
        pairs,
        [
            ("DXGI.dll".to_string(), "b"),
            ("d3d9".to_string(), "b"),
            ("xinput1_3".to_string(), "n,b")
        ]
    );
    let broken = DllOverride {
        dll: "a b".into(),
        mode: "n".into(),
    };
    assert_eq!(broken.wine_pair(), None);
}

#[test]
fn wine_builtin_proxy_dlls_are_sorted_and_normalized() {
    assert!(WINE_BUILTIN_PROXY_DLLS.windows(2).all(|w| w[0] < w[1]));
    for &stem in WINE_BUILTIN_PROXY_DLLS {
        assert_eq!(stem, stem.to_ascii_lowercase());
        assert!(!stem.ends_with(".dll"));
        assert!(is_wine_builtin_proxy_dll(stem));
    }
    assert!(is_wine_builtin_proxy_dll("d3d8"));
    assert!(is_wine_builtin_proxy_dll("d3d9"));
    assert!(is_wine_builtin_proxy_dll("d3d12"));
    assert!(is_wine_builtin_proxy_dll("msimg32"));
    assert!(!is_wine_builtin_proxy_dll("vorbisfile"));
    assert!(!is_wine_builtin_proxy_dll("dxwrapper"));
}
