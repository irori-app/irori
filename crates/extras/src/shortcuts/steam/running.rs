//! Check PID files and process names against one snapshot, independent of
//! the desktop and of the machine running the tests.
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;

use sysinfo::Pid;

pub(super) async fn detected<T>(
    steam: &Path,
    processes: &HashMap<Pid, T>,
    name: impl Fn(&T) -> &OsStr,
) -> bool {
    for pid_file in [steam.join("../steam.pid"), steam.join("steam.pid")] {
        let Ok(text) = tokio::fs::read_to_string(&pid_file).await else {
            continue;
        };
        if let Ok(pid) = text.trim().parse::<u32>()
            && pid > 0
            && processes.contains_key(&Pid::from_u32(pid))
        {
            return true;
        }
    }
    processes.values().any(|p| {
        matches!(
            name(p).to_string_lossy().to_ascii_lowercase().as_str(),
            "steam" | "steam.exe" | "steam_osx"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_live_nonzero_pid_in_either_file_counts() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("steam");
        std::fs::create_dir(&steam).unwrap();
        let parent = dir.path().join("steam.pid");
        let local = steam.join("steam.pid");
        let processes = HashMap::from([(Pid::from_u32(0), "idle"), (Pid::from_u32(123), "test")]);
        let detect = || detected(&steam, &processes, OsStr::new);
        for invalid in ["", "garbage", "0", "-1", "124", "4294967296"] {
            std::fs::write(&parent, invalid).unwrap();
            std::fs::write(&local, invalid).unwrap();
            assert!(!detect().await, "invalid or stale PID {invalid:?}");
        }
        std::fs::write(&local, " 123\n").unwrap();
        assert!(detect().await);
        std::fs::write(&local, "124").unwrap();
        std::fs::write(&parent, "123").unwrap();
        assert!(detect().await);
        assert!(!detected(&steam, &HashMap::<Pid, String>::new(), OsStr::new).await);
    }

    #[tokio::test]
    async fn exact_steam_names_work_without_a_pid_and_with_a_stale_pid() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("steam");
        std::fs::create_dir(&steam).unwrap();
        for stale_pid in [false, true] {
            if stale_pid {
                std::fs::write(steam.join("steam.pid"), "999").unwrap();
            }
            for (name, expected) in [
                ("steam", true),
                ("Steam.EXE", true),
                ("STEAM_OSX", true),
                ("steamwebhelper", false),
                ("steam.exe.bak", false),
                ("other", false),
            ] {
                let processes =
                    HashMap::from([(Pid::from_u32(1), "test"), (Pid::from_u32(2), name)]);
                assert_eq!(
                    detected(&steam, &processes, OsStr::new).await,
                    expected,
                    "{name}, stale PID: {stale_pid}"
                );
            }
        }
    }
}
