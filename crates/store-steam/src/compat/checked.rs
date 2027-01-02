//! Per-account Steam launch history and compare-before-write checks.
use super::{edit_file, launch_options, localconfig_file, steam_running};
use anyhow::{Context as _, Result, ensure};
use irori_core_io::json_store;
use irori_settings_schema::steam_sync::{LaunchOptionsState, LaunchRecord};
use std::path::{Path, PathBuf};

fn history(root: &Path, file: &Path, app: &str) -> Result<PathBuf> {
    let user = file
        .ancestors()
        .nth(2)
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .context("Missing Steam user")?
        .parse::<u64>()?;
    let id = app.parse::<u32>()?;
    Ok(root
        .join("launch-options")
        .join(user.to_string())
        .join(format!("{id}.json")))
}

pub(crate) async fn launch_options_state(
    steam_dir: &Path,
    steamid: Option<String>,
    app_id: &str,
    root: &Path,
) -> Result<LaunchOptionsState> {
    let (dir, root, id) = (steam_dir.to_owned(), root.to_owned(), app_id.to_string());
    let mut state = irori_core::task::spawn_blocking(move || -> Result<LaunchOptionsState> {
        let file = localconfig_file(&dir, steamid.as_deref())?;
        let text = std::fs::read_to_string(&file).context("Reading Steam localconfig.vdf")?;
        super::mapping::parse_strict(&text).context("Invalid Steam localconfig.vdf")?;
        let record: Option<LaunchRecord> = json_store::read(&history(&root, &file, &id)?)?;
        ensure!(
            record.as_ref().is_none_or(|r| r.version == 1),
            "Unknown Steam launch history version"
        );
        Ok(LaunchOptionsState {
            account_file: file,
            record,
            line: launch_options::launch_options(&text, &id),
            ..Default::default()
        })
    })
    .await??;
    state.steam_running = steam_running().await?;
    state.can_close_steam = !irori_core::platform::in_steam_gamepad_ui();
    Ok(state)
}

pub(crate) async fn persist_launch(
    root: &Path,
    app: &str,
    state: LaunchOptionsState,
    line: Option<String>,
    managed: bool,
) -> Result<()> {
    let (root, app) = (root.to_owned(), app.to_string());
    if steam_running().await? {
        return Err(super::SteamRunning.into());
    }
    irori_core::task::spawn_blocking(move || commit(&root, &app, &state, line, managed)).await?
}

fn commit(
    root: &Path,
    app: &str,
    state: &LaunchOptionsState,
    line: Option<String>,
    managed: bool,
) -> Result<()> {
    let file = &state.account_file;
    let path = history(root, file, app)?;
    let original = state.original().map(str::to_owned);
    let backup = file.with_file_name("localconfig.vdf.irori-backup");
    edit_file(file, &backup, |text| {
        ensure!(
            launch_options::launch_options(text, app) == state.line
                && json_store::read::<LaunchRecord>(&path)? == state.record,
            "Steam launch options changed"
        );
        launch_options::set_launch_options(text, app, line.as_deref())
    })?;
    if managed && original != line {
        json_store::write(
            &path,
            &LaunchRecord {
                version: 1,
                original,
                applied: line,
            },
        )?;
    } else if state.record.is_some() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_survives_edits_and_wrong_revision_cannot_overwrite() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let file = root.join("123/config/localconfig.vdf");
        json_store::write_bytes(&file,br#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" { "620" { "LaunchOptions" "-novid" } } } } } }"#)?;
        let mut state = LaunchOptionsState {
            account_file: file.clone(),
            line: Some("-novid".into()),
            ..Default::default()
        };
        let path = history(root, &file, "620")?;
        assert_ne!(
            path,
            history(root, &root.join("124/config/localconfig.vdf"), "620")?
        );
        assert_ne!(path, history(root, &file, "621")?);
        for value in ["A=1 %command% -novid", "A=2 %command% -novid"] {
            commit(root, "620", &state, Some(value.into()), true)?;
            assert!(commit(root, "620", &state, None, true).is_err());
            state.record = json_store::read(&path)?;
            state.line = Some(value.into());
            assert_eq!(state.original(), Some("-novid"));
        }
        commit(root, "620", &state, Some("-novid".into()), true)?;
        assert!(!path.exists());
        assert_eq!(
            launch_options::launch_options(&std::fs::read_to_string(file)?, "620").as_deref(),
            Some("-novid")
        );
        Ok(())
    }
}
