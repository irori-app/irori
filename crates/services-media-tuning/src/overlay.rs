//! Session-only HUD control. Calls are serialized by the overlay.
use anyhow::{Context as _, Result};
use irori_core::GameId;
use irori_services::mangohud::MangoState;

/// Read, or compare and replace, only the transient file for this launch.
/// Never fall back to the Steam or global profile, even for undo.
pub async fn overlay_mangohud(
    backend: irori_services::Backend,
    id: GameId,
    started: std::time::Instant,
    change: Option<(MangoState, MangoState)>,
) -> Result<Option<MangoState>> {
    backend
        .clone()
        .spawn_blocking(move || {
            #[cfg(windows)]
            {
                let rtss = crate::Svc(backend.clone()).rtss();
                anyhow::ensure!(
                    backend.session_started(&id) == Some(started),
                    "Session changed"
                );
                let current = rtss.session_state(&id);
                if let Some((expected, next)) = change {
                    anyhow::ensure!(
                        current == Some(expected)
                            && !next.limits
                            && next.fps_limit == expected.fps_limit
                            && backend.session_started(&id) == Some(started),
                        "RTSS state changed"
                    );
                    let result = rtss.set_session_state(&id, next)?;
                    anyhow::ensure!(
                        result == next && rtss.session_state(&id) == Some(next),
                        "RTSS visibility unconfirmed"
                    );
                    return Ok(Some(result));
                }
                Ok(current)
            }
            #[cfg(not(windows))]
            edit_session(&id, change, || {
                backend.session_started(&id) == Some(started)
            })
        })
        .await
        .context("MangoHud session unavailable")?
}

#[cfg(not(windows))]
fn edit_session(
    id: &GameId,
    change: Option<(MangoState, MangoState)>,
    same_launch: impl Fn() -> bool,
) -> Result<Option<MangoState>> {
    use irori_runtime::mangohud::{read_session, write_session};
    anyhow::ensure!(same_launch(), "Session changed");
    let current = read_session(id);
    if let Some((expected, next)) = change {
        anyhow::ensure!(
            current == Some(expected)
                && expected.limits == next.limits
                && (expected.limits || expected.fps_limit == next.fps_limit),
            "MangoHud state changed"
        );
        anyhow::ensure!(same_launch(), "Session changed");
        write_session(id, next)?;
        anyhow::ensure!(
            read_session(id) == Some(next),
            "MangoHud write was not verified"
        );
        return Ok(Some(next));
    }
    Ok(current)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use irori_runtime::mangohud::{session_config, session_path};
    use std::fs;
    #[test]
    fn temporary_cap_never_overwrites_a_profile_or_a_newer_change() -> Result<()> {
        crate::tests::isolate_paths();
        let id = GameId::new(irori_core::Runner::Steam, "test-overlay");
        let path = session_path(&id);
        let old = MangoState {
            visible: false,
            limits: true,
            fps_limit: Some(171),
        };
        let new = MangoState {
            fps_limit: Some(45),
            ..old
        };
        assert_eq!(edit_session(&id, None, || true)?, None);
        assert!(edit_session(&id, Some((old, new)), || true).is_err());
        assert!(!path.exists());
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, session_config("gpu_temp\n", old))?;
        assert!(edit_session(&id, Some((old, new)), || false).is_err());
        assert_eq!(edit_session(&id, Some((old, new)), || true)?, Some(new));
        let external = MangoState {
            visible: true,
            ..new
        };
        fs::write(&path, session_config("gpu_temp\n", external))?;
        assert!(edit_session(&id, Some((new, old)), || true).is_err());
        assert_eq!(edit_session(&id, None, || true)?, Some(external));
        let locked = MangoState {
            limits: false,
            fps_limit: None,
            ..external
        };
        fs::write(&path, session_config("gpu_temp\n", locked))?;
        assert!(edit_session(&id, Some((locked, new)), || true).is_err());
        assert!(fs::read_to_string(&path)?.contains("gpu_temp"));
        fs::remove_file(path)?;
        Ok(())
    }
}
