use super::*;

const LIBRARY: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"/home/u/.local/share/Steam"
		"label"		""
		"apps"
		{
			"228980"		"128606066"
		}
	}
	// second drive
	"1"
	{
		"path"		"/mnt/games/Steam\\Library"
	}
}
"#;

#[test]
fn parses_library_folders() {
    let doc = parse(LIBRARY);
    assert_eq!(
        library_folders(&doc),
        vec![
            PathBuf::from("/home/u/.local/share/Steam"),
            PathBuf::from("/mnt/games/Steam\\Library")
        ]
    );
    let apps = doc
        .get("libraryfolders")
        .and_then(|l| l.get("0"))
        .and_then(|l| l.get("apps"))
        .unwrap();
    assert_eq!(apps.get("228980").and_then(Vdf::as_str), Some("128606066"));
}

#[test]
fn parses_old_format_and_unquoted_tokens() {
    let doc =
        parse("LibraryFolders { \"TimeNextStatsReport\" \"1\" \"1\" \"/data/steam\" key value }");
    assert_eq!(library_folders(&doc), vec![PathBuf::from("/data/steam")]);
    assert_eq!(
        doc.get("libraryfolders")
            .and_then(|l| l.get("key"))
            .and_then(Vdf::as_str),
        Some("value")
    );
}

#[test]
fn tolerates_garbage() {
    assert_eq!(library_folders(&parse("")), Vec::<PathBuf>::new());
    assert_eq!(
        library_folders(&parse("\"libraryfolders\" { \"0\" {")),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn parses_windows_escaped_and_unescaped_library_paths() {
    let text = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
	"2"
	{
		"path"		"E:\\"
	}
	"3"
	{
		"path"		"D:\SteamLibrary"
	}
	"4"
	{
		"path"		"D:\new"
	}
	"5"
	{
		"path"		"D:\test"
	}
	"6"
	{
		"path"		"D:\"
	}
	"7"
	{
		"path"		"  F:  "
	}
	"8"
	{
		"path"		"   "
	}
	""
	{
		"path"		"G:\\ShouldBeIgnored"
	}
}
"#;
    let doc = parse(text);
    assert_eq!(
        library_folders(&doc),
        vec![
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"D:\SteamLibrary"),
            PathBuf::from(r"E:\"),
            PathBuf::from(r"D:\SteamLibrary"),
            PathBuf::from(r"D:\new"),
            PathBuf::from(r"D:\test"),
            PathBuf::from(r"D:\"),
            PathBuf::from(r"F:\"),
        ]
    );
}

#[test]
fn parses_config_vdf_base_install_folders() {
    let text = r#"
"InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"BaseInstallFolder_1"		"D:\\SteamLibrary"
				"baseinstallfolder_2"		"E:\Games"
				"BaseInstallFolder_3"		"F:"
				"BaseInstallFolder_"		"G:\\Ignored"
				"BaseInstallFolder_abc"		"H:\\Ignored"
			}
		}
	}
}
"#;
    let doc = parse(text);
    assert_eq!(
        config_library_folders(&doc),
        vec![
            PathBuf::from(r"D:\SteamLibrary"),
            PathBuf::from(r"E:\Games"),
            PathBuf::from(r"F:\"),
        ]
    );
}

#[test]
fn libraries_are_existing_and_unique_across_config_and_steamapps_vdfs() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam.join("config")).unwrap();
    let lib_config_only = dir.path().join("lib_d");
    let lib_steamapps = dir.path().join("lib_e");
    let lib_legacy = dir.path().join("lib_f");
    for lib in [&lib_config_only, &lib_steamapps, &lib_legacy] {
        std::fs::create_dir_all(lib).unwrap();
    }
    let esc = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            esc(&steam),
            esc(&lib_config_only),
        ),
    )
    .unwrap();
    std::fs::write(
        steam.join("steamapps/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} \"2\" {{ \"path\" \"/nonexistent/x\" }} }}",
            esc(&steam),
            esc(&lib_steamapps),
        ),
    )
    .unwrap();
    std::fs::write(
        steam.join("config/config.vdf"),
        format!(
            "\"InstallConfigStore\" {{ \"Software\" {{ \"Valve\" {{ \"Steam\" {{ \"BaseInstallFolder_1\" \"{}\" \"BaseInstallFolder_2\" \"{}\" }} }} }} }}",
            esc(&lib_config_only),
            esc(&lib_legacy),
        ),
    )
    .unwrap();

    let libs = steam_libraries(&steam);
    let ours: Vec<_> = libs.iter().filter(|p| p.starts_with(dir.path())).collect();
    assert_eq!(
        ours,
        vec![&steam, &lib_config_only, &lib_steamapps, &lib_legacy]
    );
}

#[test]
fn windows_dedup_key_folds_case_slashes_and_verbatim_prefix() {
    assert_eq!(
        windows_dedup_key(r"\\?\D:\SteamLibrary\"),
        windows_dedup_key("d:/steamlibrary")
    );
    assert_eq!(windows_dedup_key(r"\\?\E:\"), windows_dedup_key("e:/"));
}

#[test]
fn latest_proton_vdf_gets_stable_name_and_display_name() {
    let manifest = r#"
"compatibilitytools"
{
  "compat_tools"
  {
    "GE-Proton10-20" // Internal name of this tool
    {
      "install_path" "."
      "display_name" "GE-Proton10-20"
      "from_oslist"  "windows"
      "to_oslist"    "linux"
    }
  }
  "extra" "kept"
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let vdf_path = dir.path().join("compatibilitytool.vdf");
    std::fs::write(&vdf_path, manifest).unwrap();

    rewrite_compat_tool_file(dir.path(), "GE-Proton-latest");

    let written = std::fs::read_to_string(&vdf_path).unwrap();
    let doc = parse(&written);
    let tools = doc
        .get("compatibilitytools")
        .and_then(|c| c.get("compat_tools"))
        .unwrap();
    assert_eq!(tools.entries().len(), 1);
    assert_eq!(tools.entries()[0].0, "GE-Proton-latest");

    let entry = tools.get("GE-Proton-latest").unwrap();
    assert_eq!(
        entry.get("display_name").and_then(Vdf::as_str),
        Some("GE-Proton-latest")
    );
    assert_eq!(entry.get("install_path").and_then(Vdf::as_str), Some("."));
    assert_eq!(
        entry.get("from_oslist").and_then(Vdf::as_str),
        Some("windows")
    );
    assert_eq!(entry.get("to_oslist").and_then(Vdf::as_str), Some("linux"));
    assert_eq!(
        doc.get("compatibilitytools")
            .and_then(|c| c.get("extra"))
            .and_then(Vdf::as_str),
        Some("kept")
    );
}

#[test]
fn latest_proton_vdf_adds_display_name_when_missing() {
    let manifest = r#"
"compatibilitytools"
{
  "compat_tools"
  {
    "cachyos-10.0-20261101-slr"
    {
      "install_path" "."
      "from_oslist" "windows"
      "to_oslist" "linux"
    }
  }
}
"#;
    let rewritten = rewrite_compat_tool_vdf_text(manifest, "Proton-CachyOS-latest").unwrap();
    let doc = parse(&rewritten);
    let entry = doc
        .get("compatibilitytools")
        .and_then(|c| c.get("compat_tools"))
        .and_then(|t| t.get("Proton-CachyOS-latest"))
        .unwrap();
    assert_eq!(
        entry.get("display_name").and_then(Vdf::as_str),
        Some("Proton-CachyOS-latest")
    );
    assert_eq!(entry.get("install_path").and_then(Vdf::as_str), Some("."));
}

#[test]
fn latest_proton_vdf_handles_utf8_bom_and_escaping_round_trip() {
    let manifest = concat!(
        "\u{feff}",
        "\"compatibilitytools\"\n",
        "{\n",
        "  \"compat_tools\"\n",
        "  {\n",
        "    \"Old \\\"Tool\\\" \\\\ 1\"\n",
        "    {\n",
        "      \"install_path\" \".\"\n",
        "      \"display_name\" \"Old\"\n",
        "      \"note\" \"line1\\nline2\\t\\\\end\\\"!\"\n",
        "    }\n",
        "  }\n",
        "}\n",
    );
    let stable = "My \"Proton\" \\ build";
    let rewritten = rewrite_compat_tool_vdf_text(manifest, stable).unwrap();
    let doc = parse(&rewritten);
    let entry = doc
        .get("compatibilitytools")
        .and_then(|c| c.get("compat_tools"))
        .and_then(|t| t.get(stable))
        .unwrap();
    assert_eq!(
        entry.get("display_name").and_then(Vdf::as_str),
        Some(stable)
    );
    assert_eq!(
        entry.get("note").and_then(Vdf::as_str),
        Some("line1\nline2\t\\end\"!")
    );
}

#[test]
fn latest_proton_vdf_rejects_bad_stable_names() {
    let manifest = r#"
"compatibilitytools"
{
  "compat_tools"
  {
    "GE-Proton10-20"
    {
      "install_path" "."
      "display_name" "GE-Proton10-20"
    }
  }
}
"#;
    for bad in [
        "",
        " ",
        " GE-Proton-latest",
        "GE-Proton-latest ",
        "bad\nname",
        "bad\tname",
    ] {
        assert!(
            rewrite_compat_tool_vdf_text(manifest, bad).is_none(),
            "expected None for {bad:?}"
        );
    }
}

#[test]
fn latest_proton_vdf_leaves_missing_duplicate_or_unexpected_manifests_untouched() {
    let dir = tempfile::tempdir().unwrap();
    rewrite_compat_tool_file(dir.path(), "GE-Proton-latest");
    assert!(!dir.path().join("compatibilitytool.vdf").exists());

    let vdf_path = dir.path().join("compatibilitytool.vdf");
    let multi = r#"
"compatibilitytools"
{
  "compat_tools"
  {
    "ToolA" { "install_path" "." "display_name" "ToolA" }
    "ToolB" { "install_path" "." "display_name" "ToolB" }
  }
}
"#;
    let dup_compat_tools = r#"
"compatibilitytools"
{
  "compat_tools" { "ToolA" { "install_path" "." "display_name" "ToolA" } }
  "compat_tools" "stray"
}
"#;
    let dup_root = r#"
"compatibilitytools" { "compat_tools" { "ToolA" { "install_path" "." } } }
"compatibilitytools" { "compat_tools" { "ToolB" { "install_path" "." } } }
"#;
    let unrelated = "\"other\" { \"foo\" \"bar\" }\n";

    for case in [multi, dup_compat_tools, dup_root, unrelated] {
        std::fs::write(&vdf_path, case).unwrap();
        rewrite_compat_tool_file(dir.path(), "GE-Proton-latest");
        assert_eq!(std::fs::read_to_string(&vdf_path).unwrap(), case);
    }
}

#[test]
fn latest_proton_vdf_stays_identical_across_updates() {
    let make_manifest = |version: &str| {
        format!(
            "\"compatibilitytools\"\n{{\n  \"compat_tools\"\n  {{\n    \"{version}\"\n    {{\n      \"install_path\" \".\"\n      \"display_name\" \"{version}\"\n      \"from_oslist\" \"windows\"\n      \"to_oslist\" \"linux\"\n    }}\n  }}\n}}\n"
        )
    };
    let first =
        rewrite_compat_tool_vdf_text(&make_manifest("GE-Proton10-20"), "GE-Proton-latest").unwrap();
    let second =
        rewrite_compat_tool_vdf_text(&make_manifest("GE-Proton10-21"), "GE-Proton-latest").unwrap();
    assert_eq!(first, second);
}

#[cfg(unix)]
#[test]
fn latest_proton_vdf_replaces_read_only_file() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let vdf_path = dir.path().join("compatibilitytool.vdf");
    std::fs::write(
        &vdf_path,
        "\"compatibilitytools\" { \"compat_tools\" { \"GE-Proton10-20\" { \"install_path\" \".\" \"display_name\" \"GE-Proton10-20\" } } }\n",
    )
    .unwrap();
    std::fs::set_permissions(&vdf_path, std::fs::Permissions::from_mode(0o444)).unwrap();

    rewrite_compat_tool_file(dir.path(), "GE-Proton-latest");

    let written = std::fs::read_to_string(&vdf_path).unwrap();
    let doc = parse(&written);
    assert_eq!(
        doc.get("compatibilitytools")
            .and_then(|c| c.get("compat_tools"))
            .and_then(|t| t.get("GE-Proton-latest"))
            .and_then(|e| e.get("display_name"))
            .and_then(Vdf::as_str),
        Some("GE-Proton-latest")
    );
}
