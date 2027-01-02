//! Bounded desktop snapshot codec. Files stay on the native side of the host.
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::Path,
};
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_GAMES: usize = 10_000;
pub const MAX_SESSIONS: usize = 50_000;
fn clean(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
}
pub fn validate(v: &Value) -> Result<()> {
    ensure!(
        v["irori_library"] == 1 && v.as_object().is_some_and(|o| o.len() == 2),
        "expected an Irori library snapshot"
    );
    let games = v["games"].as_array().context("missing games")?;
    ensure!(games.len() <= MAX_GAMES, "too many games");
    let mut keys = HashSet::new();
    let mut count = 0;
    for g in games {
        ensure!(
            g.as_object().is_some_and(|o| o.len() == 6)
                && clean(&g["title"])
                && clean(&g["key"])
                && keys.insert(g["key"].as_str()),
            "invalid game or repeated key"
        );
        let total = g["total"].as_u64().context("missing achievement total")?;
        ensure!(
            g["minutes"].is_u64() && g["unlocked"].as_u64().is_some_and(|v| v <= total),
            "invalid progress"
        );
        let sessions = g["sessions"].as_array().context("missing sessions")?;
        count += sessions.len();
        ensure!(
            count <= MAX_SESSIONS
                && sessions.iter().all(|s| s
                    .as_array()
                    .is_some_and(|a| a.len() == 2 && clean(&s[0]) && s[1].is_u64())),
            "invalid history"
        );
    }
    Ok(())
}

pub fn read_file(path: &Path) -> Result<Value> {
    ensure!(
        std::fs::symlink_metadata(path)?.is_file(),
        "choose a regular JSON file"
    );
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= MAX_BYTES, "snapshot exceeds 8 MiB");
    let value = serde_json::from_slice(&data)?;
    validate(&value)?;
    Ok(value)
}
pub fn save_file(path: &Path, value: &Value) -> Result<()> {
    validate(value)?;
    ensure!(
        serde_json::to_vec(value)?.len() <= MAX_BYTES,
        "snapshot exceeds 8 MiB"
    );
    let parent = path.parent().context("select a destination")?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    file.persist_noclobber(path)
        .context("choose a new file name")?;
    Ok(())
}
#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
