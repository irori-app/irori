//! Optional Linux SC Controller (`sc-controller` / `scc-daemon`) integration.
//!
//! Talks strictly over the local user UNIX domain socket
//! (`$XDG_CONFIG_HOME/scc/daemon.socket`) when an external `scc-daemon` process
//! is already running. Keeps SC Controller (GPL-2.0) completely isolated as an
//! external process from Irori (GPL-3.0-or-later) and performs zero I/O on
//! non-Linux hosts or when the socket is absent.

#[cfg(any(target_os = "linux", test))]
use std::collections::BTreeSet;
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(any(target_os = "linux", test))]
use std::path::PathBuf;

/// Discovery snapshot for an external Linux SC Controller installation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScControllerStatus {
    /// True when the local `scc-daemon` UNIX socket is present.
    pub available: bool,
    /// Available `.sccprofile` profile names (sorted, without extension).
    pub profiles: Vec<String>,
}

/// Validate an SC Controller profile name (rejecting empty values, leading `-`,
/// control characters, and path separators/traversal).
#[cfg(any(target_os = "linux", test))]
fn is_valid_profile_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed != name
        || trimmed.starts_with('-')
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
    {
        return false;
    }
    !trimmed
        .chars()
        .any(|c| matches!(c, '/' | '\\' | '\0' | '\n' | '\r'))
}

/// Extract a profile name or full `.sccprofile` path from an `scc-daemon`
/// status line (`Current profile: <path>` or `Profile: <path>`).
#[cfg(any(target_os = "linux", test))]
fn parse_current_profile_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let rest = trimmed
        .strip_prefix("Current profile:")
        .or_else(|| trimmed.strip_prefix("Profile:"))?;
    let value = rest.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("none") || value.contains(['\0', '\n', '\r'])
    {
        return None;
    }
    Some(value.to_owned())
}

/// List valid `.sccprofile` profile names across `dirs`, deduplicated and
/// sorted case-insensitively.
#[cfg(any(target_os = "linux", test))]
fn list_profiles_in_dirs(dirs: &[PathBuf]) -> Vec<String> {
    let mut seen_lower = BTreeSet::new();
    let mut names = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("sccprofile") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_valid_profile_name(stem) {
                continue;
            }
            if seen_lower.insert(stem.to_ascii_lowercase()) {
                names.push(stem.to_owned());
            }
        }
    }
    names.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    names
}

/// Resolve a validated profile name to an existing `.sccprofile` path inside
/// `dirs`, checking earlier directories first.
#[cfg(any(target_os = "linux", test))]
fn resolve_profile_path_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if !is_valid_profile_name(name) {
        return None;
    }
    let filename = format!("{name}.sccprofile");
    for dir in dirs {
        let candidate = dir.join(&filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn scc_config_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("scc"));
        }
    }
    dirs::config_dir().map(|d| d.join("scc"))
}

#[cfg(target_os = "linux")]
fn daemon_socket_path() -> Option<PathBuf> {
    scc_config_dir().map(|d| d.join("daemon.socket"))
}

#[cfg(target_os = "linux")]
fn profile_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(cfg) = scc_config_dir() {
        dirs.push(cfg.join("profiles"));
    }
    dirs.push(PathBuf::from("/usr/share/scc/default_profiles"));
    dirs
}

/// Detect whether `scc-daemon` is reachable and list discovered profiles.
/// Safe to call from a background worker; never spawns subprocesses.
pub fn detect() -> ScControllerStatus {
    #[cfg(target_os = "linux")]
    {
        let Some(socket) = daemon_socket_path() else {
            return ScControllerStatus::default();
        };
        if !socket.exists() {
            return ScControllerStatus::default();
        }
        let profiles = list_profiles_in_dirs(&profile_search_dirs());
        ScControllerStatus {
            available: true,
            profiles,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        ScControllerStatus::default()
    }
}

/// Active per-game SC Controller profile override to be restored on game exit.
#[derive(Debug)]
pub struct ScControllerSession {
    #[cfg(target_os = "linux")]
    socket_path: PathBuf,
    #[cfg(target_os = "linux")]
    previous_profile: Option<String>,
}

#[cfg(target_os = "linux")]
const SOCKET_IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "linux")]
async fn exchange_profile_command(
    socket_path: &Path,
    target_profile_path: &str,
) -> anyhow::Result<Option<String>> {
    use anyhow::{Context as _, bail};
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    use tokio::net::UnixStream;

    if target_profile_path.contains(['\0', '\n', '\r']) {
        bail!("invalid SC Controller profile path");
    }

    let io_future = async {
        let stream = UnixStream::connect(socket_path)
            .await
            .with_context(|| format!("connecting to {}", socket_path.display()))?;
        let (reader, mut writer) = stream.into_split();
        let mut lines = BufReader::new(reader).lines();

        let mut previous_profile = None;
        while let Some(line) = lines.next_line().await? {
            if let Some(current) = parse_current_profile_line(&line) {
                previous_profile = Some(current);
            }
            if line.trim() == "Ready." {
                break;
            }
        }

        let cmd = format!("Profile: {target_profile_path}\n");
        writer.write_all(cmd.as_bytes()).await?;
        writer.flush().await?;

        while let Some(line) = lines.next_line().await? {
            let trimmed = line.trim();
            if trimmed == "OK." || trimmed.starts_with("Current profile:") {
                return Ok(previous_profile);
            }
            if let Some(reason) = trimmed.strip_prefix("Fail:") {
                bail!("scc-daemon rejected profile: {}", reason.trim());
            }
        }
        Ok(previous_profile)
    };

    tokio::time::timeout(SOCKET_IO_TIMEOUT, io_future)
        .await
        .context("timed out waiting for scc-daemon")?
}

impl ScControllerSession {
    /// Apply an optional SC Controller profile unless `isolated` is true.
    pub(crate) async fn apply_for(isolated: bool, profile_name: Option<&str>) -> Option<Self> {
        if isolated {
            return None;
        }
        Self::apply(profile_name).await
    }

    /// Restore an optional SC Controller session if one was applied.
    pub(crate) async fn restore_opt(session: Option<Self>) {
        if let Some(scc) = session {
            scc.restore().await;
        }
    }

    /// Apply an optional SC Controller profile before/on game launch.
    /// Logs a warning and returns `None` on any error without blocking launch.
    #[cfg(target_os = "linux")]
    pub(crate) async fn apply(profile_name: Option<&str>) -> Option<Self> {
        let name = profile_name.map(str::trim).filter(|s| !s.is_empty())?;
        if !is_valid_profile_name(name) {
            tracing::warn!(
                profile = name,
                "ignoring invalid SC Controller profile name"
            );
            return None;
        }
        let socket_path = daemon_socket_path()?;
        if !socket_path.exists() {
            return None;
        }
        let dirs = profile_search_dirs();
        let target_path = resolve_profile_path_in_dirs(name, &dirs)?;
        let target_str = target_path.to_str()?;
        Self::apply_on_socket(socket_path, target_str).await
    }

    /// Apply an optional SC Controller profile (no-op on non-Linux hosts).
    #[cfg(not(target_os = "linux"))]
    pub(crate) async fn apply(_profile_name: Option<&str>) -> Option<Self> {
        None
    }

    #[cfg(target_os = "linux")]
    async fn apply_on_socket(socket_path: PathBuf, target_profile_path: &str) -> Option<Self> {
        match exchange_profile_command(&socket_path, target_profile_path).await {
            Ok(previous_profile) => {
                tracing::info!(
                    profile = target_profile_path,
                    previous = ?previous_profile,
                    "applied SC Controller profile for game session"
                );
                Some(Self {
                    socket_path,
                    previous_profile,
                })
            }
            Err(err) => {
                tracing::warn!(
                    profile = target_profile_path,
                    error = %err,
                    "failed to apply SC Controller profile"
                );
                None
            }
        }
    }

    /// Restore the profile that was active before this game session started.
    pub(crate) async fn restore(self) {
        #[cfg(target_os = "linux")]
        {
            let Some(previous) = self.previous_profile else {
                return;
            };
            if let Err(err) = exchange_profile_command(&self.socket_path, &previous).await {
                tracing::warn!(
                    profile = previous,
                    error = %err,
                    "failed to restore previous SC Controller profile"
                );
            } else {
                tracing::info!(
                    profile = previous,
                    "restored previous SC Controller profile after game exit"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_profile_names_and_rejects_traversal_and_flags() {
        assert!(is_valid_profile_name("Desktop"));
        assert!(is_valid_profile_name("Elden Ring (Gyro)"));
        assert!(!is_valid_profile_name(""));
        assert!(!is_valid_profile_name("   "));
        assert!(!is_valid_profile_name(" Desktop "));
        assert!(!is_valid_profile_name("-help"));
        assert!(!is_valid_profile_name("../evil"));
        assert!(!is_valid_profile_name("foo/bar"));
        assert!(!is_valid_profile_name("foo\\bar"));
        assert!(!is_valid_profile_name("foo\nbar"));
    }

    #[test]
    fn lists_and_resolves_sccprofiles_with_user_priority() {
        let dir = tempfile::tempdir().unwrap();
        let user_dir = dir.path().join("user");
        let sys_dir = dir.path().join("sys");
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::create_dir_all(&sys_dir).unwrap();

        std::fs::write(user_dir.join("Zelda.sccprofile"), "{}").unwrap();
        std::fs::write(user_dir.join("Desktop.sccprofile"), "{}").unwrap();
        std::fs::write(user_dir.join("ignored.txt"), "x").unwrap();
        std::fs::write(sys_dir.join("desktop.sccprofile"), "{}").unwrap();
        std::fs::write(sys_dir.join("Xbox Controller.sccprofile"), "{}").unwrap();

        let dirs = vec![user_dir.clone(), sys_dir.clone()];
        let listed = list_profiles_in_dirs(&dirs);
        assert_eq!(listed, vec!["Desktop", "Xbox Controller", "Zelda"]);

        assert_eq!(
            resolve_profile_path_in_dirs("Desktop", &dirs),
            Some(user_dir.join("Desktop.sccprofile"))
        );
        assert_eq!(
            resolve_profile_path_in_dirs("Xbox Controller", &dirs),
            Some(sys_dir.join("Xbox Controller.sccprofile"))
        );
        assert_eq!(resolve_profile_path_in_dirs("../Desktop", &dirs), None);
    }

    #[test]
    fn parses_daemon_current_profile_lines() {
        assert_eq!(
            parse_current_profile_line(
                "Current profile: /home/u/.config/scc/profiles/Desktop.sccprofile\n"
            ),
            Some("/home/u/.config/scc/profiles/Desktop.sccprofile".to_owned())
        );
        assert_eq!(
            parse_current_profile_line("Profile: /usr/share/scc/default_profiles/Xbox.sccprofile"),
            Some("/usr/share/scc/default_profiles/Xbox.sccprofile".to_owned())
        );
        assert_eq!(parse_current_profile_line("Current profile: None"), None);
        assert_eq!(parse_current_profile_line("Ready."), None);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn unix_socket_apply_and_restore_round_trip() {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
        use tokio::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("daemon.socket");
        let listener = UnixListener::bind(&sock).unwrap();

        let server = tokio::spawn(async move {
            let mut applied = Vec::new();
            for current in ["/tmp/Desktop.sccprofile", "/tmp/Game.sccprofile"] {
                let (stream, _) = listener.accept().await.unwrap();
                let (reader, mut writer) = stream.into_split();
                writer
                    .write_all(
                        format!("SCCDaemon\nCurrent profile: {current}\nReady.\n").as_bytes(),
                    )
                    .await
                    .unwrap();
                let mut lines = BufReader::new(reader).lines();
                let line = lines.next_line().await.unwrap().unwrap();
                applied.push(line);
                writer.write_all(b"OK.\n").await.unwrap();
            }
            applied
        });

        let session = ScControllerSession::apply_on_socket(sock, "/tmp/Game.sccprofile")
            .await
            .expect("session applied");
        session.restore().await;

        let commands = server.await.unwrap();
        assert_eq!(
            commands,
            vec![
                "Profile: /tmp/Game.sccprofile",
                "Profile: /tmp/Desktop.sccprofile",
            ]
        );
    }
}
