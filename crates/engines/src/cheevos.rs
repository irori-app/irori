//! Signing emulators in to RetroAchievements with the user's account, by
//! writing the settings each one documents for it:
//!
//! - RetroArch: `cheevos_*` in the `retroarch.cfg` Irori runs it with.
//! - PCSX2: `[Achievements]` in `inis/PCSX2.ini`, the token in
//!   `inis/secrets.ini`.
//! - PPSSPP: `[Achievements]` in `PSP/SYSTEM/ppsspp.ini`, the token in
//!   `ppsspp_retroachievements.dat` beside it.
//! - Dolphin: `[Achievements]` in `Config/RetroAchievements.ini`.
//! - DuckStation keeps its token encrypted with a key of this computer, so
//!   Irori only turns achievements on and the user signs in there.
//! - Flycast: `[achievements]` in `emu.cfg`.
//!
//! The token is the one RetroAchievements gives emulators at sign-in (not
//! the Web API key). Existing settings are kept; only these keys change.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::discovery::{Installation, Origin};
use crate::host::Os;
use irori_core_io::json_store;

/// Engines Irori can sign in or turn achievements on for.
pub const SUPPORTED: [&str; 6] = [
    "retroarch",
    "pcsx2",
    "ppsspp",
    "dolphin",
    "duckstation",
    "flycast",
];

/// The account an emulator signs in with.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    /// The emulators' token (`dorequest.php?r=login2`).
    pub token: String,
    /// Hardcore mode: no save states, rewinding or cheats.
    pub hardcore: bool,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("username", &self.username)
            .field("hardcore", &self.hardcore)
            .finish_non_exhaustive()
    }
}

/// Optional behaviour overrides when signing an emulator in to
/// RetroAchievements.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SignInOptions {
    /// Turn off the emulator's native RetroAchievements on-screen popups when
    /// true (default `false` leaves native notifications untouched).
    pub suppress_osd: bool,
}

/// What signing an engine in did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Signed in; the settings file written.
    SignedIn(PathBuf),
    /// Achievements turned on; the user signs in inside the emulator.
    Enabled(PathBuf),
}

/// Folders the emulators keep their settings under, resolved once so
/// tests can point them at a temporary folder.
#[derive(Debug, Clone)]
pub struct Roots {
    pub os: Os,
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`, else `~/.config`.
    pub xdg_config: PathBuf,
    /// The user's Documents folder.
    pub documents: PathBuf,
    /// Irori's folder for RetroArch's settings.
    pub retroarch_home: PathBuf,
    /// Base directory for isolated portable engine homes (`<data>/engines/home`).
    pub engine_homes: PathBuf,
}

impl Roots {
    pub fn current() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        Self {
            os: Os::current(),
            documents: dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
            xdg_config,
            retroarch_home: crate::retroarch::home(),
            engine_homes: irori_core::Paths::get().data.join("engines").join("home"),
            home,
        }
    }

    /// Persistent isolated home folder for `engine` (`<data>/engines/home/<id>`).
    pub fn engine_home(&self, engine: &str) -> PathBuf {
        self.engine_homes.join(engine)
    }

    /// A Flatpak's `~/.config`.
    fn flatpak_config(&self, app: &str) -> PathBuf {
        self.home.join(".var/app").join(app).join("config")
    }
}

/// If `install` is a managed installation whose manifest declares an active
/// [`crate::portable::PortableLayout`] on `roots.os`, return its isolated
/// `<data>/engines/home/<id>` directory together with the layout kind.
fn isolated_home(
    engine: &str,
    install: &Installation,
    roots: &Roots,
) -> Option<(PathBuf, crate::portable::PortableLayout)> {
    if install.origin != Origin::Managed {
        return None;
    }
    let manifest = crate::engine(engine)?;
    let layout = crate::portable::active_layout(&manifest, roots.os)?.clone();
    Some((roots.engine_home(engine), layout))
}

/// Whether a managed Windows install or user-adopted external portable folder
/// runs in portable mode (its settings beside the program).
fn portable_dir(install: &Installation, roots: &Roots) -> Option<PathBuf> {
    if install.origin == Origin::ExternalPortable {
        return install.dir.clone();
    }
    (roots.os == Os::Windows && install.origin == Origin::Managed)
        .then(|| install.dir.clone())
        .flatten()
}

/// Settings folder of PCSX2 (holding `inis/`, `gamesettings/`, `cheats/`, `textures/`).
pub(crate) fn pcsx2_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("pcsx2", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("net.pcsx2.PCSX2").join("PCSX2"),
        (Os::Linux, _) => roots.xdg_config.join("PCSX2"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/PCSX2"),
        (Os::Windows, _) => roots.documents.join("PCSX2"),
    }
}

/// PPSSPP's `memstick` root (holding `PSP/SYSTEM`, `PSP/Cheats`, `PSP/TEXTURES`).
pub(crate) fn ppsspp_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("ppsspp", install, roots) {
        dir.join("memstick")
    } else if let Some(dir) = portable_dir(install, roots) {
        dir.join("memstick")
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => {
                roots.flatpak_config("org.ppsspp.PPSSPP").join("ppsspp")
            }
            (Os::Windows, _) => roots.documents.join("PPSSPP"),
            _ => roots.xdg_config.join("ppsspp"),
        }
    }
}

/// PPSSPP's `PSP/SYSTEM` folder.
fn ppsspp_system(install: &Installation, roots: &Roots) -> PathBuf {
    ppsspp_root(install, roots).join("PSP").join("SYSTEM")
}

/// Dolphin's user data folder (holding `Config/`, `GameSettings/`, `Load/Textures/`).
pub(crate) fn dolphin_user_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("dolphin", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("User");
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .home
            .join(".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu"),
        (Os::Linux, _) => roots.home.join(".local/share/dolphin-emu"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/Dolphin"),
        (Os::Windows, _) => roots.documents.join("Dolphin Emulator"),
    }
}

/// Dolphin's folder of `.ini` files.
pub(crate) fn dolphin_config(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("dolphin", install, roots) {
        return dir.join("Config");
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("User").join("Config");
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .flatpak_config("org.DolphinEmu.dolphin-emu")
            .join("dolphin-emu"),
        (Os::Linux, _) => roots.xdg_config.join("dolphin-emu"),
        (Os::Macos, _) => roots
            .home
            .join("Library/Application Support/Dolphin/Config"),
        (Os::Windows, _) => roots.documents.join("Dolphin Emulator").join("Config"),
    }
}

/// DuckStation's user data folder (holding `settings.ini`, `cheats/`, `gamesettings/`, `textures/`).
pub(crate) fn duckstation_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("duckstation", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .flatpak_config("org.duckstation.DuckStation")
            .join("duckstation"),
        (Os::Linux, _) => {
            if std::env::var_os("XDG_CONFIG_HOME").is_some() {
                roots.xdg_config.join("duckstation")
            } else {
                roots.home.join(".local/share/duckstation")
            }
        }
        (Os::Macos, _) => roots.home.join("Library/Application Support/DuckStation"),
        (Os::Windows, _) => roots.documents.join("DuckStation"),
    }
}

/// RPCS3's config/user folder (holding `patches/patch.yml` and `config/patch_config.yml`).
pub(crate) fn rpcs3_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("rpcs3", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("net.rpcs3.RPCS3").join("rpcs3"),
        (Os::Linux, _) => roots.xdg_config.join("rpcs3"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/rpcs3"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/rpcs3"),
    }
}

/// Azahar's user data folder (holding `load/textures/` and `config/qt-config.ini`).
pub fn azahar_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("azahar", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .home
            .join(".var/app/org.azahar_emu.Azahar/data/azahar-emu"),
        (Os::Linux, _) => roots.home.join(".local/share/azahar-emu"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/Azahar"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/Azahar"),
    }
}

/// DuckStation's `settings.ini`.
fn duckstation_settings(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, layout)) = isolated_home("duckstation", install, roots)
        && layout.preserves_file("settings.ini")
    {
        return dir.join("settings.ini");
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("settings.ini");
    }
    let root = match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .flatpak_config("org.duckstation.DuckStation")
            .join("duckstation"),
        (Os::Linux, _) => {
            // DuckStation reads XDG_CONFIG_HOME only when it is set.
            if std::env::var_os("XDG_CONFIG_HOME").is_some() {
                roots.xdg_config.join("duckstation")
            } else {
                roots.home.join(".local/share/duckstation")
            }
        }
        (Os::Macos, _) => roots.home.join("Library/Application Support/DuckStation"),
        (Os::Windows, _) => roots.documents.join("DuckStation"),
    };
    root.join("settings.ini")
}

/// Flycast's `emu.cfg`.
fn flycast_config(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("flycast", install, roots) {
        return dir.join("emu.cfg");
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("emu.cfg");
    }
    let root = match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("org.flycast.Flycast").join("flycast"),
        (Os::Linux, _) => roots.xdg_config.join("flycast"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/Flycast"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/Flycast"),
    };
    root.join("emu.cfg")
}

/// Set `key = value` in `[section]` of an INI text, keeping everything
/// else; the section is added when missing.
pub fn set_ini(text: &str, section: &str, pairs: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let header = format!("[{section}]");
    let start = match lines.iter().position(|l| l.trim() == header) {
        Some(i) => i,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.len() - 1
        }
    };
    for (key, value) in pairs {
        let end = lines
            .get(start + 1..)
            .and_then(|rest| rest.iter().position(|l| l.trim_start().starts_with('[')))
            .map_or(lines.len(), |p| start + 1 + p);
        let line = format!("{key} = {value}");
        let found = lines.get(start + 1..end).and_then(|section_lines| {
            section_lines.iter().position(|l| {
                l.split_once('=')
                    .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            })
        });
        match found {
            Some(i) => {
                if let Some(slot) = lines.get_mut(start + 1 + i) {
                    *slot = line;
                }
            }
            None => {
                // After the section's last setting, before blank lines.
                let mut at = end;
                while at > start + 1 && lines.get(at - 1).is_some_and(|prev| prev.trim().is_empty())
                {
                    at -= 1;
                }
                lines.insert(at, line);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn update_ini(path: &Path, section: &str, pairs: &[(&str, String)]) -> Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let text = set_ini(&text, section, pairs);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    json_store::write_bytes(path, text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

fn flag(on: bool, style: Bool) -> String {
    match (style, on) {
        (Bool::Lower, true) => "true".into(),
        (Bool::Lower, false) => "false".into(),
        (Bool::Title, true) => "True".into(),
        (Bool::Title, false) => "False".into(),
        (Bool::YesNo, true) => "yes".into(),
        (Bool::YesNo, false) => "no".into(),
    }
}

#[derive(Clone, Copy)]
enum Bool {
    Lower,
    Title,
    YesNo,
}

/// Sign the engine `engine` (installed as `install`) in with `login`.
/// Blocking: writes files.
pub fn sign_in(
    engine: &str,
    install: &Installation,
    login: &Login,
    roots: &Roots,
) -> Result<Outcome> {
    sign_in_with_options(engine, install, login, &SignInOptions::default(), roots)
}

/// Sign the engine `engine` (installed as `install`) in with `login` and
/// optional [`SignInOptions`]. Blocking: writes files.
pub fn sign_in_with_options(
    engine: &str,
    install: &Installation,
    login: &Login,
    options: &SignInOptions,
    roots: &Roots,
) -> Result<Outcome> {
    let now = irori_core::util::unix_now().to_string();
    let user = login.username.trim().to_string();
    match engine {
        "retroarch" => {
            let cfg = roots.retroarch_home.join("retroarch.cfg");
            if let Some(dir) = cfg.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut pairs = vec![
                ("cheevos_enable", "true".into()),
                ("cheevos_username", user),
                ("cheevos_token", login.token.clone()),
                // RetroArch signs in with the token; a stale password
                // would replace it.
                ("cheevos_password", String::new()),
                (
                    "cheevos_hardcore_mode_enable",
                    flag(login.hardcore, Bool::Lower),
                ),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("cheevos_visibility_unlock", "false".into()),
                    ("cheevos_visibility_mastery", "false".into()),
                    ("cheevos_visibility_account", "false".into()),
                    ("cheevos_visibility_lboard_start", "false".into()),
                    ("cheevos_visibility_lboard_submit", "false".into()),
                    ("cheevos_visibility_lboard_cancel", "false".into()),
                    ("cheevos_visibility_lboard_trackers", "false".into()),
                    ("cheevos_visibility_progress_tracker", "false".into()),
                    ("cheevos_visibility_summary", "0".into()),
                ]);
            }
            crate::retroarch::write_config(&cfg, &pairs)?;
            Ok(Outcome::SignedIn(cfg))
        }
        "pcsx2" => {
            let inis = pcsx2_root(install, roots).join("inis");
            let main = inis.join("PCSX2.ini");
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Lower)),
                ("ChallengeMode", flag(login.hardcore, Bool::Lower)),
                ("Username", user),
                ("LoginTimestamp", now),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("Notifications", flag(false, Bool::Lower)),
                    ("LeaderboardNotifications", flag(false, Bool::Lower)),
                    ("Overlays", flag(false, Bool::Lower)),
                ]);
            }
            update_ini(&main, "Achievements", &pairs)?;
            update_ini(
                &inis.join("secrets.ini"),
                "Achievements",
                &[("Token", login.token.clone())],
            )?;
            Ok(Outcome::SignedIn(main))
        }
        "ppsspp" => {
            let system = ppsspp_system(install, roots);
            let ini = system.join("ppsspp.ini");
            let mut pairs = vec![
                ("AchievementsEnable", flag(true, Bool::Title)),
                (
                    "AchievementsChallengeMode",
                    flag(login.hardcore, Bool::Title),
                ),
                ("AchievementsUserName", user),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("AchievementsUnlockPos", "-1".into()),
                    ("AchievementsLeaderboardTrackerPos", "-1".into()),
                    ("AchievementsLeaderboardStartedOrFailedPos", "-1".into()),
                    ("AchievementsLeaderboardSubmittedPos", "-1".into()),
                    ("AchievementsProgressPos", "-1".into()),
                    ("AchievementsChallengePos", "-1".into()),
                ]);
            }
            update_ini(&ini, "Achievements", &pairs)?;
            json_store::write_bytes(
                &system.join("ppsspp_retroachievements.dat"),
                login.token.as_bytes(),
            )?;
            Ok(Outcome::SignedIn(ini))
        }
        "dolphin" => {
            let ini = dolphin_config(install, roots).join("RetroAchievements.ini");
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Title)),
                ("HardcoreEnabled", flag(login.hardcore, Bool::Title)),
                ("Username", user),
                ("ApiToken", login.token.clone()),
            ];
            if options.suppress_osd {
                pairs.push(("ProgressEnabled", flag(false, Bool::Title)));
            }
            update_ini(&ini, "Achievements", &pairs)?;
            Ok(Outcome::SignedIn(ini))
        }
        "duckstation" => {
            let ini = duckstation_settings(install, roots);
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Lower)),
                ("ChallengeMode", flag(login.hardcore, Bool::Lower)),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("Notifications", flag(false, Bool::Lower)),
                    ("LeaderboardNotifications", flag(false, Bool::Lower)),
                    ("Overlays", flag(false, Bool::Lower)),
                ]);
            }
            update_ini(&ini, "Cheevos", &pairs)?;
            Ok(Outcome::Enabled(ini))
        }
        "flycast" => {
            let cfg = flycast_config(install, roots);
            update_ini(
                &cfg,
                "achievements",
                &[
                    ("Enabled", flag(true, Bool::YesNo)),
                    ("HardcoreMode", flag(login.hardcore, Bool::YesNo)),
                    ("UserName", user),
                    ("Token", login.token.clone()),
                ],
            )?;
            Ok(Outcome::SignedIn(cfg))
        }
        other => anyhow::bail!("Irori can't sign {other} in to RetroAchievements"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(origin: Origin, dir: Option<PathBuf>) -> Installation {
        Installation {
            engine: "x".into(),
            origin,
            version: None,
            program: PathBuf::from("/bin/x"),
            flatpak: None,
            dir,
            size: 0,
        }
    }

    fn roots(tmp: &Path, os: Os) -> Roots {
        Roots {
            os,
            home: tmp.join("home"),
            xdg_config: tmp.join("home/.config"),
            documents: tmp.join("home/Documents"),
            retroarch_home: tmp.join("irori/retroarch"),
            engine_homes: tmp.join("irori/engines/home"),
        }
    }

    fn login() -> Login {
        Login {
            username: "player".into(),
            token: "TOKEN".into(),
            hardcore: true,
        }
    }

    #[test]
    fn ini_updates_keep_other_settings() {
        let text =
            "[UI]\nTheme = dark\n\n[Achievements]\nEnabled = false\nOther = 1\n\n[Next]\nA = b\n";
        let out = set_ini(
            text,
            "Achievements",
            &[("Enabled", "true".into()), ("Username", "p".into())],
        );
        assert_eq!(
            out,
            "[UI]\nTheme = dark\n\n[Achievements]\nEnabled = true\nOther = 1\nUsername = p\n\n[Next]\nA = b\n"
        );
        assert_eq!(
            set_ini("", "Cheevos", &[("Enabled", "true".into())]),
            "[Cheevos]\nEnabled = true\n"
        );
    }

    #[test]
    fn writes_each_emulator_where_it_reads() {
        let _ = crate::test_root("cheevos-paths");
        let tmp = tempfile::tempdir().unwrap();
        let r = roots(tmp.path(), Os::Linux);
        let sys = install(Origin::System, None);

        let Outcome::SignedIn(cfg) = sign_in("retroarch", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        let text = std::fs::read_to_string(cfg).unwrap();
        assert!(text.contains("cheevos_token = \"TOKEN\""));
        assert!(text.contains("cheevos_hardcore_mode_enable = \"true\""));

        sign_in("pcsx2", &sys, &login(), &r).unwrap();
        let inis = tmp.path().join("home/.config/PCSX2/inis");
        assert!(
            std::fs::read_to_string(inis.join("PCSX2.ini"))
                .unwrap()
                .contains("Username = player")
        );
        assert!(
            std::fs::read_to_string(inis.join("secrets.ini"))
                .unwrap()
                .contains("Token = TOKEN")
        );

        let flatpak = install(Origin::Flatpak, None);
        sign_in("ppsspp", &flatpak, &login(), &r).unwrap();
        let system = tmp
            .path()
            .join("home/.var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SYSTEM");
        assert_eq!(
            std::fs::read_to_string(system.join("ppsspp_retroachievements.dat")).unwrap(),
            "TOKEN"
        );
        assert!(
            std::fs::read_to_string(system.join("ppsspp.ini"))
                .unwrap()
                .contains("AchievementsEnable = True")
        );

        sign_in("dolphin", &sys, &login(), &r).unwrap();
        let ini = tmp
            .path()
            .join("home/.config/dolphin-emu/RetroAchievements.ini");
        assert!(
            std::fs::read_to_string(ini)
                .unwrap()
                .contains("ApiToken = TOKEN")
        );

        assert!(matches!(
            sign_in("duckstation", &flatpak, &login(), &r).unwrap(),
            Outcome::Enabled(_)
        ));

        let Outcome::SignedIn(flycast_cfg) = sign_in("flycast", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(flycast_cfg, tmp.path().join("home/.config/flycast/emu.cfg"));
        let fc = std::fs::read_to_string(&flycast_cfg).unwrap();
        assert!(fc.contains("[achievements]"));
        assert!(fc.contains("Enabled = yes"));
        assert!(fc.contains("HardcoreMode = yes"));
        assert!(fc.contains("UserName = player"));
        assert!(fc.contains("Token = TOKEN"));

        let Outcome::SignedIn(fc_fp) = sign_in("flycast", &flatpak, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(
            fc_fp,
            tmp.path()
                .join("home/.var/app/org.flycast.Flycast/config/flycast/emu.cfg")
        );

        assert!(sign_in("mgba", &sys, &login(), &r).is_err());
    }

    #[test]
    fn portable_layout_managed_installs_write_to_isolated_engine_home() {
        let _ = crate::test_root("cheevos-portable");
        let tmp = tempfile::tempdir().unwrap();
        let r = roots(tmp.path(), Os::Windows);
        let dir = tmp.path().join("engines/dolphin/2509");
        let managed = install(Origin::Managed, Some(dir.clone()));

        let Outcome::SignedIn(ini) = sign_in("dolphin", &managed, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(
            ini,
            r.engine_home("dolphin")
                .join("Config/RetroAchievements.ini")
        );

        let Outcome::SignedIn(pcsx2_ini) = sign_in("pcsx2", &managed, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(pcsx2_ini, r.engine_home("pcsx2").join("inis/PCSX2.ini"));

        // DuckStation preserves `settings.ini` inside `engine_home` alongside
        // its linked portable directories so settings survive upgrades.
        let Outcome::Enabled(ds_ini) = sign_in("duckstation", &managed, &login(), &r).unwrap()
        else {
            panic!()
        };
        assert_eq!(ds_ini, r.engine_home("duckstation").join("settings.ini"));

        let other = install(Origin::Windows, None);
        let Outcome::SignedIn(ini) = sign_in("pcsx2", &other, &login(), &r).unwrap() else {
            panic!()
        };
        assert!(ini.starts_with(tmp.path().join("home/Documents/PCSX2")));
        assert!(!format!("{:?}", login()).contains("TOKEN"));
    }

    #[test]
    fn suppress_osd_option_turns_off_native_notifications_only_when_enabled() {
        let _ = crate::test_root("cheevos-osd");
        let tmp = tempfile::tempdir().unwrap();
        let r = roots(tmp.path(), Os::Linux);
        let sys = install(Origin::System, None);

        // Default leaves OSD keys untouched.
        let Outcome::SignedIn(ra_cfg) = sign_in("retroarch", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        let default_ra = std::fs::read_to_string(&ra_cfg).unwrap();
        assert!(!default_ra.contains("cheevos_visibility_unlock"));

        let opts = SignInOptions { suppress_osd: true };
        sign_in_with_options("retroarch", &sys, &login(), &opts, &r).unwrap();
        let suppressed_ra = std::fs::read_to_string(&ra_cfg).unwrap();
        assert!(suppressed_ra.contains("cheevos_visibility_unlock = \"false\""));
        assert!(suppressed_ra.contains("cheevos_visibility_summary = \"0\""));

        let Outcome::SignedIn(pcsx2_ini) =
            sign_in_with_options("pcsx2", &sys, &login(), &opts, &r).unwrap()
        else {
            panic!()
        };
        let pcsx2_text = std::fs::read_to_string(pcsx2_ini).unwrap();
        assert!(pcsx2_text.contains("Notifications = false"));
        assert!(pcsx2_text.contains("Overlays = false"));

        let Outcome::SignedIn(ppsspp_ini) =
            sign_in_with_options("ppsspp", &sys, &login(), &opts, &r).unwrap()
        else {
            panic!()
        };
        let ppsspp_text = std::fs::read_to_string(ppsspp_ini).unwrap();
        assert!(ppsspp_text.contains("AchievementsUnlockPos = -1"));
    }
}
