//! The same bounded, branch-discarding history for both appearance editors.
//! Call once per committed action, not for individual drag events.
pub const STEPS: usize = 100;

pub fn record<T>(past: &mut Vec<T>, future: &mut Vec<T>, before: T) {
    future.clear();
    past.push(before);
    let overflow = past.len().saturating_sub(STEPS);
    past.drain(..overflow);
}

pub fn step<T>(past: &mut Vec<T>, future: &mut Vec<T>, forward: bool, current: T) -> Option<T> {
    let (from, to) = if forward {
        (future, past)
    } else {
        (past, future)
    };
    let target = from.pop()?;
    to.push(current);
    Some(target)
}

fn recent_index() -> Option<std::path::PathBuf> {
    Some(
        irori_core::Paths::try_get()?
            .config
            .join("studio-recent.json"),
    )
}

/// Read recently opened Theme Studio project directories from config storage.
pub fn recent_projects() -> Vec<std::path::PathBuf> {
    recent_index()
        .map(|p| irori_core_io::json_store::read_or_default(&p))
        .unwrap_or_default()
}

/// Persist recently opened Theme Studio project directories to config storage.
pub fn remember_projects(paths: &[&std::path::Path]) {
    if let Some(path) = recent_index()
        && let Err(e) = irori_core_io::json_store::write(&path, &paths)
    {
        tracing::warn!("Cannot save recent studio projects: {e}");
    }
}
