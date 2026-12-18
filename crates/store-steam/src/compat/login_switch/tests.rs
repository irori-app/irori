use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::registry::{
    read_registry_auto_login_user, registry_auto_login_user, resolve_registry_vdf,
    set_registry_auto_login_user, write_registry_auto_login_user,
};
use super::*;

const SAMPLE_VDF: &str = r#""users"
{
	"76561198000000001"
	{
		"AccountName"		"alice_main"
		"PersonaName"		"Alice"
		"RememberPassword"		"1"
		"WantsOfflineMode"		"0"
		"AllowAutoLogin"		"1"
		"MostRecent"		"1"
		"Timestamp"		"1700000000"
	}
	"76561198000000002"
	{
		"AccountName"		"bob_alt"
		"PersonaName"		"Bob"
		"RememberPassword"		"1"
		"MostRecent"		"0"
		"Timestamp"		"1690000000"
	}
	"76561198000000003"
	{
		"AccountName"		"charlie_noremem"
		"PersonaName"		"Charlie"
		"RememberPassword"		"0"
		"MostRecent"		"0"
		"Timestamp"		"1680000000"
	}
}
"#;

const SAMPLE_REGISTRY_VDF: &str = "\"Registry\"\n{\n\t\"HKCU\"\n\t{\n\t\t\"Software\"\n\t\t{\n\t\t\t\"Valve\"\n\t\t\t{\n\t\t\t\t\"Steam\"\n\t\t\t\t{\n\t\t\t\t\t// preserved comment\n\t\t\t\t\t\"language\"\t\t\"english\"\n\t\t\t\t\t\"AutoLoginUser\"\t\t\"alice_main\"\n\t\t\t\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\t\t\t\"ActiveProcess\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"pid\"\t\t\"0\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"HKLM\"\n\t{\n\t\t\"Software\"\n\t\t{\n\t\t\t\"Valve\"\n\t\t\t{\n\t\t\t\t\"Steam\"\n\t\t\t\t{\n\t\t\t\t\t\"InstallPath\"\t\t\"/home/alice/.local/share/Steam\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

struct FakeHost {
    steam_running: AtomicBool,
    shutdowns: AtomicUsize,
}

impl FakeHost {
    fn new(steam_running: bool) -> Self {
        Self {
            steam_running: AtomicBool::new(steam_running),
            shutdowns: AtomicUsize::new(0),
        }
    }
}

impl SwitchHost for FakeHost {
    async fn is_steam_running(&self) -> Result<bool> {
        Ok(self.steam_running.load(Ordering::SeqCst))
    }

    async fn shutdown_steam(&self, _steam_dir: &Path) -> Result<()> {
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
        self.steam_running.store(false, Ordering::SeqCst);
        Ok(())
    }

    async fn current_auto_login_user(&self, steam_dir: &Path) -> Result<Option<String>> {
        Ok(read_registry_auto_login_user(steam_dir))
    }

    async fn apply_auto_login_user(&self, steam_dir: &Path, account_name: &str) -> Result<bool> {
        write_registry_auto_login_user(steam_dir, account_name)
    }
}

#[test]
fn parses_local_users_and_remembered_flags() {
    let users = parse_local_users(SAMPLE_VDF);
    assert_eq!(users.len(), 3);
    assert!(users[0].most_recent);
    assert!(users[0].remember_password);
    assert_eq!(users[1].account_name, "bob_alt");
    assert!(users[1].remember_password);
    assert!(!users[1].most_recent);
    assert!(!users[2].remember_password);
}

#[test]
fn switches_most_recent_and_preserves_other_fields() {
    let edited = set_most_recent_user(SAMPLE_VDF, "76561198000000002", 1800000000).unwrap();
    let users = parse_local_users(&edited);
    let alice = users
        .iter()
        .find(|u| u.steamid == "76561198000000001")
        .unwrap();
    let bob = users
        .iter()
        .find(|u| u.steamid == "76561198000000002")
        .unwrap();
    let charlie = users
        .iter()
        .find(|u| u.steamid == "76561198000000003")
        .unwrap();
    assert!(!alice.most_recent);
    assert!(bob.most_recent);
    assert!(bob.allow_auto_login);
    assert!(!charlie.most_recent);
    assert!(edited.contains("\"WantsOfflineMode\"\t\t\"0\""));
    assert!(edited.contains("\"1800000000\""));
}

#[test]
fn refuses_account_without_remember_password_or_missing_account() {
    let err = set_most_recent_user(SAMPLE_VDF, "76561198000000003", 1800000000).unwrap_err();
    assert!(err.to_string().contains("Remember my password"));
    assert_eq!(
        SteamAutoLoginRequired::of(&err),
        Some(&SteamAutoLoginRequired::new(Some("Charlie".into())))
    );

    let err2 = set_most_recent_user(SAMPLE_VDF, "76561198999999999", 1800000000).unwrap_err();
    assert!(err2.to_string().contains("Remember my password"));
    assert_eq!(
        SteamAutoLoginRequired::of(&err2),
        Some(&SteamAutoLoginRequired::new(None))
    );
}

#[test]
fn edit_file_writes_backup_on_switch() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config");
    std::fs::create_dir_all(&cfg).unwrap();
    let file = cfg.join("loginusers.vdf");
    let backup = cfg.join("loginusers.vdf.irori-backup");
    std::fs::write(&file, SAMPLE_VDF).unwrap();

    let changed = edit_file(&file, &backup, |text| {
        set_most_recent_user(text, "76561198000000002", 1800000000)
    })
    .unwrap();
    assert!(changed);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), SAMPLE_VDF);
    let updated = parse_local_users(&std::fs::read_to_string(&file).unwrap());
    assert!(
        updated
            .iter()
            .find(|u| u.steamid == "76561198000000002")
            .unwrap()
            .most_recent
    );
}

#[test]
fn updates_existing_auto_login_user_preserving_all_other_bytes() {
    assert_eq!(
        registry_auto_login_user(SAMPLE_REGISTRY_VDF).as_deref(),
        Some("alice_main")
    );
    let out = set_registry_auto_login_user(SAMPLE_REGISTRY_VDF, "bob_alt").unwrap();
    assert_eq!(
        out,
        SAMPLE_REGISTRY_VDF.replace("\"alice_main\"", "\"bob_alt\""),
        "only the AutoLoginUser value bytes should change"
    );
    assert_eq!(registry_auto_login_user(&out).as_deref(), Some("bob_alt"));

    // Idempotent when already matching.
    assert_eq!(set_registry_auto_login_user(&out, "bob_alt").unwrap(), out);

    // Preserves Windows CRLF line endings.
    let crlf = SAMPLE_REGISTRY_VDF.replace('\n', "\r\n");
    let out_crlf = set_registry_auto_login_user(&crlf, "bob_alt").unwrap();
    assert!(!out_crlf.replace("\r\n", "").contains('\n'));
    assert_eq!(
        registry_auto_login_user(&out_crlf).as_deref(),
        Some("bob_alt")
    );
}

#[test]
fn inserts_missing_auto_login_user_inside_steam_block() {
    let without_key =
        SAMPLE_REGISTRY_VDF.replace("\t\t\t\t\t\"AutoLoginUser\"\t\t\"alice_main\"\n", "");
    assert_eq!(registry_auto_login_user(&without_key), None);

    let out = set_registry_auto_login_user(&without_key, "bob_alt").unwrap();
    assert_eq!(registry_auto_login_user(&out).as_deref(), Some("bob_alt"));
    assert!(out.contains("// preserved comment"));
    assert!(out.contains("\"language\"\t\t\"english\""));
    assert!(out.contains("\"InstallPath\"\t\t\"/home/alice/.local/share/Steam\""));
}

#[test]
fn creates_missing_intermediate_sections_in_registry_vdf() {
    let bare = "\"Registry\"\n{\n\t\"HKLM\"\n\t{\n\t\t\"Keep\"\t\t\"1\"\n\t}\n}\n";
    let out = set_registry_auto_login_user(bare, "bob_alt").unwrap();
    assert_eq!(registry_auto_login_user(&out).as_deref(), Some("bob_alt"));
    assert!(out.contains("\"Keep\"\t\t\"1\""));

    let inline = "\"registry\" { \"hkcu\" { \"software\" { \"valve\" { \"steam\" { } } } } }";
    let out_inline = set_registry_auto_login_user(inline, "bob_alt").unwrap();
    assert_eq!(
        registry_auto_login_user(&out_inline).as_deref(),
        Some("bob_alt")
    );
}

#[test]
fn refuses_corrupt_registry_vdf_and_invalid_account_names() {
    let truncated = SAMPLE_REGISTRY_VDF
        .get(..SAMPLE_REGISTRY_VDF.len() / 2)
        .unwrap_or_default();
    assert!(set_registry_auto_login_user(truncated, "bob_alt").is_err());
    assert!(set_registry_auto_login_user("", "bob_alt").is_err());
    assert!(set_registry_auto_login_user("\"Other\" { }", "bob_alt").is_err());
    assert!(set_registry_auto_login_user(SAMPLE_REGISTRY_VDF, "").is_err());
    assert!(set_registry_auto_login_user(SAMPLE_REGISTRY_VDF, "   ").is_err());
    assert!(set_registry_auto_login_user(SAMPLE_REGISTRY_VDF, "bob\nalt").is_err());
}

#[test]
fn write_registry_auto_login_user_backs_up_and_creates_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join("Steam");
    std::fs::create_dir_all(&steam_dir).unwrap();
    let reg_file = steam_dir.join("registry.vdf");
    let backup = steam_dir.join("registry.vdf.irori-backup");

    // Creates a valid registry.vdf when absent.
    assert!(write_registry_auto_login_user(&steam_dir, "alice_main").unwrap());
    assert!(reg_file.is_file());
    assert!(!backup.exists());
    assert_eq!(
        read_registry_auto_login_user(&steam_dir).as_deref(),
        Some("alice_main")
    );

    // Re-writing the same account is a no-op.
    assert!(!write_registry_auto_login_user(&steam_dir, "alice_main").unwrap());

    // Updating an existing registry.vdf writes `.irori-backup` and verifies read-back.
    std::fs::write(&reg_file, SAMPLE_REGISTRY_VDF).unwrap();
    assert!(write_registry_auto_login_user(&steam_dir, "bob_alt").unwrap());
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        SAMPLE_REGISTRY_VDF
    );
    assert_eq!(
        read_registry_auto_login_user(&steam_dir).as_deref(),
        Some("bob_alt")
    );
}

#[test]
fn resolves_registry_vdf_across_macos_linux_flatpak_snap_and_custom_layouts() {
    let home = tempfile::tempdir().unwrap();
    let h = home.path();

    // macOS: ~/Library/Application Support/Steam/registry.vdf (both absent and existing)
    let macos_steam = h.join("Library/Application Support/Steam");
    std::fs::create_dir_all(&macos_steam).unwrap();
    assert_eq!(
        resolve_registry_vdf(&macos_steam),
        Some(macos_steam.join("registry.vdf"))
    );
    std::fs::write(macos_steam.join("registry.vdf"), SAMPLE_REGISTRY_VDF).unwrap();
    assert_eq!(
        resolve_registry_vdf(&macos_steam),
        Some(macos_steam.join("registry.vdf"))
    );

    // Linux native: ~/.steam/steam -> ~/.steam/registry.vdf
    let linux_dot_steam = h.join(".steam/steam");
    let linux_debian = h.join(".steam/debian-installation");
    let linux_xdg = h.join(".local/share/Steam");
    let expected_linux = h.join(".steam/registry.vdf");
    assert_eq!(
        resolve_registry_vdf(&linux_dot_steam),
        Some(expected_linux.clone())
    );
    assert_eq!(
        resolve_registry_vdf(&linux_debian),
        Some(expected_linux.clone())
    );
    assert_eq!(resolve_registry_vdf(&linux_xdg), Some(expected_linux));

    // Flatpak: ~/.var/app/com.valvesoftware.Steam/.steam/registry.vdf
    let fp_root = h.join(".var/app/com.valvesoftware.Steam");
    let expected_flatpak = fp_root.join(".steam/registry.vdf");
    assert_eq!(
        resolve_registry_vdf(&fp_root.join(".local/share/Steam")),
        Some(expected_flatpak.clone())
    );
    assert_eq!(
        resolve_registry_vdf(&fp_root.join(".steam/steam")),
        Some(expected_flatpak.clone())
    );
    assert_eq!(
        resolve_registry_vdf(&fp_root.join("data/Steam")),
        Some(expected_flatpak)
    );

    // Snap: ~/snap/steam/common/.steam/registry.vdf
    let snap_root = h.join("snap/steam/common");
    let expected_snap = snap_root.join(".steam/registry.vdf");
    assert_eq!(
        resolve_registry_vdf(&snap_root.join(".local/share/Steam")),
        Some(expected_snap.clone())
    );
    assert_eq!(
        resolve_registry_vdf(&snap_root.join(".steam/steam")),
        Some(expected_snap)
    );

    // Custom / test layout: <custom>/registry.vdf (never touches real $HOME).
    let custom = h.join("custom-steam");
    assert_eq!(
        resolve_registry_vdf(&custom),
        Some(custom.join("registry.vdf"))
    );

    assert_eq!(resolve_registry_vdf(Path::new("")), None);
}

#[tokio::test]
async fn does_not_return_early_when_most_recent_matches_but_registry_diverges() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join(".local/share/Steam");
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::create_dir_all(dir.path().join(".steam")).unwrap();

    // Alice is already MostRecent == "1" in loginusers.vdf,
    // but registry.vdf still points AutoLoginUser at bob_alt.
    std::fs::write(steam_dir.join("config/loginusers.vdf"), SAMPLE_VDF).unwrap();
    let diverged_registry = SAMPLE_REGISTRY_VDF.replace("\"alice_main\"", "\"bob_alt\"");
    let reg_path = dir.path().join(".steam/registry.vdf");
    std::fs::write(&reg_path, &diverged_registry).unwrap();

    let host = FakeHost::new(true);
    let switched = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000001",
        false,
        false,
        1700000000,
        &host,
    )
    .await
    .unwrap();
    assert!(switched, "must not early-return when registry.vdf diverges");
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);
    assert_eq!(
        read_registry_auto_login_user(&steam_dir).as_deref(),
        Some("alice_main")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".steam/registry.vdf.irori-backup")).unwrap(),
        diverged_registry
    );

    // Once both loginusers.vdf and registry.vdf match, the next launch returns early
    // without shutting Steam down.
    host.steam_running.store(true, Ordering::SeqCst);
    let switched_again = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000001",
        false,
        false,
        1700000001,
        &host,
    )
    .await
    .unwrap();
    assert!(!switched_again);
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn switches_both_loginusers_and_registry_and_rejects_unremembered() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join("Library/Application Support/Steam");
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(steam_dir.join("config/loginusers.vdf"), SAMPLE_VDF).unwrap();
    std::fs::write(steam_dir.join("registry.vdf"), SAMPLE_REGISTRY_VDF).unwrap();

    // Charlie lacks RememberPassword: fails with SteamAutoLoginRequired without closing Steam.
    let host = FakeHost::new(true);
    let err = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000003",
        false,
        false,
        1800000000,
        &host,
    )
    .await
    .unwrap_err();
    assert_eq!(
        SteamAutoLoginRequired::of(&err),
        Some(&SteamAutoLoginRequired::new(Some("Charlie".into())))
    );
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 0);

    // Bob has RememberPassword: closes Steam and updates both files with backups.
    let switched = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000002",
        false,
        false,
        1800000000,
        &host,
    )
    .await
    .unwrap();
    assert!(switched);
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);
    assert_eq!(
        read_registry_auto_login_user(&steam_dir).as_deref(),
        Some("bob_alt")
    );
    assert!(
        local_users(&steam_dir)
            .into_iter()
            .find(|u| u.steamid == "76561198000000002")
            .unwrap()
            .most_recent
    );
    assert!(
        steam_dir
            .join("config/loginusers.vdf.irori-backup")
            .is_file()
    );
    assert!(steam_dir.join("registry.vdf.irori-backup").is_file());
}

#[test]
fn parses_windows_reg_query_output() {
    let stdout = "\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\r\n    AutoLoginUser    REG_SZ    alice_main\r\n\r\n";
    assert_eq!(
        parse_reg_query_auto_login_user(stdout).as_deref(),
        Some("alice_main")
    );

    let empty_val = "HKEY_CURRENT_USER\\Software\\Valve\\Steam\n    AutoLoginUser    REG_SZ    \n";
    assert_eq!(parse_reg_query_auto_login_user(empty_val), None);
    assert_eq!(parse_reg_query_auto_login_user("ERROR: not found"), None);
}

const NEWER_AUTOLOGIN_VDF: &str = "\"users\"\n{\n\t\"76561198000000011\"\n\t{\n\t\t\"AccountName\"\t\t\"alice_auto\"\n\t\t\"PersonaName\"\t\t\"Alice Auto\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"1\"\n\t\t\"timestamp\"\t\t\"1800000001\"\n\t}\n\t\"76561198000000012\"\n\t{\n\t\t\"AccountName\"\t\t\"bob_auto\"\n\t\t\"PersonaName\"\t\t\"Bob Auto\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"0\"\n\t\t\"timestamp\"\t\t\"1790000001\"\n\t}\n}\n";

#[test]
fn parses_and_switches_newer_autologin_format_without_most_recent() {
    let users = parse_local_users(NEWER_AUTOLOGIN_VDF);
    assert_eq!(users.len(), 2);
    assert!(users[0].most_recent);
    assert!(users[0].allow_auto_login);
    assert!(!users[1].most_recent);
    assert!(!users[1].allow_auto_login);

    let edited =
        set_most_recent_user(NEWER_AUTOLOGIN_VDF, "76561198000000012", 1800000000).unwrap();
    let switched = parse_local_users(&edited);
    let alice = switched
        .iter()
        .find(|u| u.steamid == "76561198000000011")
        .unwrap();
    let bob = switched
        .iter()
        .find(|u| u.steamid == "76561198000000012")
        .unwrap();
    assert!(!alice.most_recent);
    assert!(!alice.allow_auto_login);
    assert!(bob.most_recent);
    assert!(bob.allow_auto_login);

    // Check raw VDF keys: target receives legacy + newer keys, other user's AutoLogin cleared,
    // and lowercase `timestamp` updated in place without inserting a duplicate key.
    let doc = vdf::parse(&edited);
    let users_vdf = doc.get("users").unwrap();
    let alice_vdf = users_vdf.get("76561198000000011").unwrap();
    let bob_vdf = users_vdf.get("76561198000000012").unwrap();
    assert_eq!(alice_vdf.get("AutoLogin").and_then(Vdf::as_str), Some("0"));
    assert_eq!(bob_vdf.get("AutoLogin").and_then(Vdf::as_str), Some("1"));
    assert_eq!(bob_vdf.get("MostRecent").and_then(Vdf::as_str), Some("1"));
    assert_eq!(
        bob_vdf.get("AllowAutoLogin").and_then(Vdf::as_str),
        Some("1")
    );
    assert_eq!(
        bob_vdf.get("timestamp").and_then(Vdf::as_str),
        Some("1800000000")
    );
    assert_eq!(
        bob_vdf
            .entries()
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("timestamp"))
            .count(),
        1
    );

    // Idempotent when called again with the same target and timestamp.
    assert_eq!(
        set_most_recent_user(&edited, "76561198000000012", 1800000000).unwrap(),
        edited
    );
}

#[tokio::test]
async fn switches_newer_autologin_format_on_macos_steam_dir_registry_vdf() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join("Library/Application Support/Steam");
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(steam_dir.join("config/loginusers.vdf"), NEWER_AUTOLOGIN_VDF).unwrap();
    let macos_registry = SAMPLE_REGISTRY_VDF.replace("\"alice_main\"", "\"alice_auto\"");
    std::fs::write(steam_dir.join("registry.vdf"), &macos_registry).unwrap();

    assert_eq!(
        resolve_registry_vdf(&steam_dir),
        Some(steam_dir.join("registry.vdf"))
    );

    // Alice is already active via AutoLogin="1" and matching macOS registry.vdf: no shutdown.
    let host = FakeHost::new(true);
    let already_active = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000011",
        false,
        false,
        1800000005,
        &host,
    )
    .await
    .unwrap();
    assert!(!already_active);
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 0);

    // Switching to Bob closes Steam and updates both loginusers.vdf and macOS steam_dir/registry.vdf.
    let switched = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000012",
        false,
        false,
        1800000010,
        &host,
    )
    .await
    .unwrap();
    assert!(switched);
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);
    assert_eq!(
        read_registry_auto_login_user(&steam_dir).as_deref(),
        Some("bob_auto")
    );
    assert_eq!(
        std::fs::read_to_string(steam_dir.join("registry.vdf.irori-backup")).unwrap(),
        macos_registry
    );
    let updated = local_users(&steam_dir);
    assert!(
        !updated
            .iter()
            .find(|u| u.steamid == "76561198000000011")
            .unwrap()
            .most_recent
    );
    assert!(
        updated
            .iter()
            .find(|u| u.steamid == "76561198000000012")
            .unwrap()
            .most_recent
    );
}

#[tokio::test]
async fn does_not_return_early_when_autologin_conflicts_with_most_recent() {
    let dir = tempfile::tempdir().unwrap();
    let steam_dir = dir.path().join("Library/Application Support/Steam");
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();

    // Mixed state: Alice has MostRecent=1/AllowAutoLogin=1 but AutoLogin=0,
    // while Bob still carries AutoLogin=1.
    let conflicting_vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"alice_main\"\n\t\t\"PersonaName\"\t\t\"Alice\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"AllowAutoLogin\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t\t\"AutoLogin\"\t\t\"0\"\n\t\t\"Timestamp\"\t\t\"1700000000\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"AccountName\"\t\t\"bob_alt\"\n\t\t\"PersonaName\"\t\t\"Bob\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"0\"\n\t\t\"AutoLogin\"\t\t\"1\"\n\t\t\"Timestamp\"\t\t\"1690000000\"\n\t}\n}\n";
    std::fs::write(steam_dir.join("config/loginusers.vdf"), conflicting_vdf).unwrap();
    std::fs::write(steam_dir.join("registry.vdf"), SAMPLE_REGISTRY_VDF).unwrap();

    let host = FakeHost::new(true);
    let switched = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000001",
        false,
        false,
        1800000020,
        &host,
    )
    .await
    .unwrap();
    assert!(switched, "must repair conflicting AutoLogin flags");
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);

    let text = std::fs::read_to_string(steam_dir.join("config/loginusers.vdf")).unwrap();
    let doc = vdf::parse(&text);
    let users = doc.get("users").unwrap();
    assert_eq!(
        users
            .get("76561198000000001")
            .unwrap()
            .get("AutoLogin")
            .and_then(Vdf::as_str),
        Some("1")
    );
    assert_eq!(
        users
            .get("76561198000000002")
            .unwrap()
            .get("AutoLogin")
            .and_then(Vdf::as_str),
        Some("0")
    );

    // Once repaired, launching Alice again returns early without shutting down Steam.
    host.steam_running.store(true, Ordering::SeqCst);
    let switched_again = prepare_account_for_launch_with(
        &steam_dir,
        "76561198000000001",
        false,
        false,
        1800000021,
        &host,
    )
    .await
    .unwrap();
    assert!(!switched_again);
    assert_eq!(host.shutdowns.load(Ordering::SeqCst), 1);
}
