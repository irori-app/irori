//! On-demand Linux built-in panel brightness via `/sys/class/backlight` and
//! `org.freedesktop.login1.Session.SetBrightness` (`zbus` with `async-io`).
//!
//! No polling is performed; the UI queries brightness only when opening the
//! System tab. Values are clamped to `5..=100` percent so panels that cut power
//! at raw 0 cannot leave the user on a black screen.

use std::path::Path;

use anyhow::Result;

use crate::Backend;

/// Minimum allowed brightness percentage (5%).
pub const MIN_BRIGHTNESS_PERCENT: u8 = 5;

/// Snapshot of the active built-in backlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brightness {
    pub name: String,
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BacklightEntry {
    name: String,
    rank: u8,
    raw: u32,
    max: u32,
}

/// Convert a raw sysfs brightness reading to a clamped percentage (`5..=100`).
pub fn raw_to_percent(raw: u32, max: u32) -> u8 {
    if max == 0 {
        return 100;
    }
    let scaled = (u64::from(raw) * 100 + u64::from(max) / 2) / u64::from(max);
    (scaled.min(100) as u8).max(MIN_BRIGHTNESS_PERCENT)
}

/// Convert a requested percentage (`5..=100`) to a raw sysfs value.
pub fn percent_to_raw(percent: u8, max: u32) -> u32 {
    if max == 0 {
        return 0;
    }
    let clamped = percent.clamp(MIN_BRIGHTNESS_PERCENT, 100);
    let raw = (u64::from(clamped) * u64::from(max) + 50) / 100;
    (raw as u32).clamp(1, max)
}

fn type_rank(kind: &str) -> u8 {
    match kind.trim() {
        "firmware" => 0,
        "platform" => 1,
        "raw" => 2,
        _ => 3,
    }
}

/// Pick the best backlight device under `root` (`firmware` > `platform` > `raw`,
/// then alphabetical by directory name).
pub fn pick_backlight(root: &Path) -> Option<Brightness> {
    pick_backlight_entry(root).map(|e| Brightness {
        name: e.name,
        percent: raw_to_percent(e.raw, e.max),
    })
}

fn pick_backlight_entry(root: &Path) -> Option<BacklightEntry> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<BacklightEntry> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(max_str) = std::fs::read_to_string(path.join("max_brightness")) else {
            continue;
        };
        let Ok(max) = max_str.trim().parse::<u32>() else {
            continue;
        };
        if max == 0 {
            continue;
        }
        let raw = std::fs::read_to_string(path.join("brightness"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(max);
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        let candidate = BacklightEntry {
            name,
            rank: type_rank(&kind),
            raw: raw.min(max),
            max,
        };
        let replace = match &best {
            None => true,
            Some(cur) => (candidate.rank, &candidate.name) < (cur.rank, &cur.name),
        };
        if replace {
            best = Some(candidate);
        }
    }
    best
}

#[cfg(target_os = "linux")]
mod platform {
    use std::path::Path;

    use anyhow::{Context as _, Result};
    use ashpd::zbus::{Connection, Proxy};

    use super::{
        Brightness, MIN_BRIGHTNESS_PERCENT, percent_to_raw, pick_backlight_entry, raw_to_percent,
    };

    const BACKLIGHT_ROOT: &str = "/sys/class/backlight";
    const LOGIND: &str = "org.freedesktop.login1";
    const OWN_SESSION: &str = "/org/freedesktop/login1/session/auto";

    pub(super) async fn read() -> Option<Brightness> {
        irori_core::task::spawn_blocking(|| {
            pick_backlight_entry(Path::new(BACKLIGHT_ROOT)).map(|e| Brightness {
                name: e.name,
                percent: raw_to_percent(e.raw, e.max),
            })
        })
        .await
        .ok()
        .flatten()
    }

    pub(super) async fn write(percent: u8) -> Result<u8> {
        let entry =
            irori_core::task::spawn_blocking(|| pick_backlight_entry(Path::new(BACKLIGHT_ROOT)))
                .await
                .context("Backlight reader worker failed")?
                .context("No backlight device found")?;
        let clamped = percent.clamp(MIN_BRIGHTNESS_PERCENT, 100);
        let raw = percent_to_raw(clamped, entry.max);
        let system = Connection::system()
            .await
            .context("Could not connect to system bus for logind")?;
        let session = Proxy::new(
            &system,
            LOGIND,
            OWN_SESSION,
            "org.freedesktop.login1.Session",
        )
        .await
        .context("Could not reach org.freedesktop.login1.Session")?;
        session
            .call::<_, _, ()>("SetBrightness", &("backlight", entry.name.as_str(), raw))
            .await
            .context("logind refused SetBrightness")?;
        Ok(clamped)
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use anyhow::Result;

    use super::Brightness;

    pub(super) async fn read() -> Option<Brightness> {
        None
    }

    pub(super) async fn write(_percent: u8) -> Result<u8> {
        anyhow::bail!("Brightness control is unavailable on this platform")
    }
}

impl Backend {
    /// The built-in panel's brightness in percent; `None` without a backlight.
    pub async fn brightness(&self) -> Option<Brightness> {
        if self.isolated {
            return None;
        }
        platform::read().await
    }

    /// Set the panel's brightness (5 to 100%); returns the level applied.
    pub async fn set_brightness(&self, percent: u8) -> Result<u8> {
        if self.isolated {
            return Ok(percent.clamp(MIN_BRIGHTNESS_PERCENT, 100));
        }
        platform::write(percent).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "irori-brightness-test-{label}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = irori_core::fs_guard::remove_temp_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test backlight root");
        dir
    }

    fn write_dev(root: &Path, name: &str, kind: &str, raw: u32, max: u32) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).expect("create dev dir");
        std::fs::write(d.join("type"), format!("{kind}\n")).expect("write type");
        std::fs::write(d.join("brightness"), format!("{raw}\n")).expect("write brightness");
        std::fs::write(d.join("max_brightness"), format!("{max}\n")).expect("write max");
    }

    #[test]
    fn picks_backlight_by_type_priority_and_returns_none_when_empty() {
        let root = unique_dir("priority");
        assert_eq!(pick_backlight(&root), None);

        write_dev(&root, "intel_backlight", "raw", 400, 800);
        assert_eq!(
            pick_backlight(&root),
            Some(Brightness {
                name: "intel_backlight".into(),
                percent: 50,
            })
        );

        write_dev(&root, "thinkpad_screen", "platform", 7, 10);
        assert_eq!(
            pick_backlight(&root),
            Some(Brightness {
                name: "thinkpad_screen".into(),
                percent: 70,
            })
        );

        write_dev(&root, "acpi_video0", "firmware", 9, 10);
        assert_eq!(
            pick_backlight(&root),
            Some(Brightness {
                name: "acpi_video0".into(),
                percent: 90,
            })
        );

        let _ = irori_core::fs_guard::remove_temp_dir_all(&root);
    }

    #[test]
    fn clamps_conversions_to_five_percent_floor() {
        assert_eq!(raw_to_percent(0, 1000), MIN_BRIGHTNESS_PERCENT);
        assert_eq!(raw_to_percent(10, 1000), MIN_BRIGHTNESS_PERCENT);
        assert_eq!(raw_to_percent(500, 1000), 50);
        assert_eq!(raw_to_percent(1000, 1000), 100);
        assert_eq!(raw_to_percent(5, 0), 100);

        assert_eq!(percent_to_raw(0, 1000), 50);
        assert_eq!(percent_to_raw(3, 1000), 50);
        assert_eq!(percent_to_raw(100, 1000), 1000);
        assert_eq!(percent_to_raw(0, 10), 1);
        assert_eq!(percent_to_raw(50, 0), 0);
    }
}
