//! Applying a planned application set to Sunshine/Apollo, uploading covers
//! when needed, and learning whether the target host runs inside Flatpak from
//! the cover paths Sunshine itself returns.

use std::path::Path;

use anyhow::{Context as _, Result};
use irori_sunshine::client::{Client, Place};
use irori_sunshine::plan::{self, Step, Wanted};
use irori_sunshine::{cover, detect};

use super::{CoverRecord, SunshineReport, SunshineState};

/// Detect whether the running Sunshine is Flatpak from existing app
/// `image-path` entries. Only treats Sunshine/Apollo's own config cover
/// directories as a definitive non-Flatpak signal so custom user folders like
/// `~/Pictures/covers/` never trigger a false negative.
pub(super) fn detect_flatpak_from_app_paths<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Option<bool> {
    let mut saw_native_sunshine_cover = false;
    for path in paths {
        if detect::is_flatpak_path(path) {
            return Some(true);
        }
        let lower = path.to_ascii_lowercase().replace('\\', "/");
        if lower.contains("/.config/sunshine/covers/")
            || lower.contains("/sunshine/config/covers/")
            || lower.contains("/apollo/config/covers/")
        {
            saw_native_sunshine_cover = true;
        }
    }
    saw_native_sunshine_cover.then_some(false)
}

/// Detect whether the running Sunshine is Flatpak from paths returned directly
/// by `POST /api/covers/upload` (which always point into Sunshine's own
/// `appdata()/covers/` directory).
pub(super) fn detect_flatpak_from_uploaded_paths<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Option<bool> {
    let mut saw_any = false;
    for path in paths {
        if path.is_empty() {
            continue;
        }
        saw_any = true;
        if detect::is_flatpak_path(path) {
            return Some(true);
        }
    }
    saw_any.then_some(false)
}

pub(super) fn apply_flatpak_wrapping(wanted: &[Wanted], flatpak_host: bool) -> Vec<Wanted> {
    wanted
        .iter()
        .map(|w| Wanted {
            cmd: if flatpak_host {
                plan::wrap_flatpak_host(&w.cmd)
            } else {
                plan::unwrap_flatpak_host(&w.cmd)
            },
            ..w.clone()
        })
        .collect()
}

pub(super) struct ExtensionPreserve<'a> {
    pub suppressed: bool,
    pub pending_consent: &'a std::collections::HashSet<String>,
}

/// Apply `wanted` to `client`, learning from Sunshine's own cover paths when
/// the host runs as a Flatpak (which also covers remote hosts and sandboxed
/// Irori installs that cannot read `~/.var/app/dev.lizardbyte.app.Sunshine`).
pub(super) async fn sync_for_target(
    client: &Client,
    wanted: &[Wanted],
    program: &str,
    host_key: &str,
    preserve: ExtensionPreserve<'_>,
    state: &mut SunshineState,
) -> Result<(SunshineReport, Vec<Wanted>)> {
    let initial = client.apps().await?;
    let mut effective: Vec<Wanted> = wanted.to_vec();
    if let Some(is_fp) = detect_flatpak_from_app_paths(
        initial
            .iter()
            .filter_map(|a| a.get("image-path").and_then(serde_json::Value::as_str)),
    ) {
        state.host_flatpak.insert(host_key.to_string(), is_fp);
        effective = apply_flatpak_wrapping(&effective, is_fp);
    }
    let mut uploaded_paths = Vec::new();
    let mut report = sync_with_initial(
        client,
        initial,
        &effective,
        program,
        &preserve,
        state,
        &mut uploaded_paths,
    )
    .await?;
    if let Some(is_fp) =
        detect_flatpak_from_uploaded_paths(uploaded_paths.iter().map(String::as_str))
    {
        state.host_flatpak.insert(host_key.to_string(), is_fp);
        let adjusted = apply_flatpak_wrapping(&effective, is_fp);
        if adjusted != effective {
            effective = adjusted;
            let follow_initial = client.apps().await?;
            let mut extra_paths = Vec::new();
            let follow = sync_with_initial(
                client,
                follow_initial,
                &effective,
                program,
                &preserve,
                state,
                &mut extra_paths,
            )
            .await?;
            report.added += follow.added;
            report.updated += follow.updated;
            report.removed += follow.removed;
            report.failed.extend(follow.failed);
        }
    }
    Ok((report, effective))
}

/// Apply what `wanted` asks of Sunshine through `client`, one step at a
/// time against a fresh list. A step that fails is reported and the rest go
/// on; only reaching Sunshine at all fails the sync.
#[cfg(test)]
pub(super) async fn sync(
    client: &Client,
    wanted: &[Wanted],
    program: &str,
    state: &mut SunshineState,
) -> Result<SunshineReport> {
    let initial = client.apps().await?;
    let mut uploaded = Vec::new();
    let empty = std::collections::HashSet::new();
    let preserve = ExtensionPreserve {
        suppressed: false,
        pending_consent: &empty,
    };
    sync_with_initial(
        client,
        initial,
        wanted,
        program,
        &preserve,
        state,
        &mut uploaded,
    )
    .await
}

async fn sync_with_initial(
    client: &Client,
    current: Vec<serde_json::Value>,
    wanted: &[Wanted],
    program: &str,
    preserve: &ExtensionPreserve<'_>,
    state: &mut SunshineState,
    uploaded_paths: &mut Vec<String>,
) -> Result<SunshineReport> {
    let mut report = SunshineReport::default();
    let mut steps = plan::steps_preserving(
        &current,
        wanted,
        program,
        preserve.suppressed,
        preserve.pending_consent,
    );
    // A new cover is an update too.
    for w in wanted {
        let listed = steps.iter().any(|s| match s {
            Step::Add(x) | Step::Update(x) => x.id == w.id,
            Step::Remove(_) => false,
        });
        if !listed
            && let Some(app) = plan::find(&current, &w.id, program)
            && cover_wanted(app, w, state.covers.get(&w.id))
        {
            steps.push(Step::Update(w.clone()));
        }
    }
    for step in steps {
        let current = client.apps().await?;
        let outcome = match &step {
            Step::Add(w) => {
                let image = give_cover(client, None, w, state, uploaded_paths).await;
                client
                    .save(plan::merged(None, w, image.as_deref()), None)
                    .await
            }
            Step::Update(w) => match plan::index_of(&current, &w.id, program) {
                Some(index) => {
                    let app = &current[index];
                    let image = give_cover(client, Some(app), w, state, uploaded_paths).await;
                    client
                        .save(
                            plan::merged(Some(app), w, image.as_deref()),
                            Some(Place { index, app }),
                        )
                        .await
                }
                None => Ok(()),
            },
            Step::Remove(mark) => match plan::index_of(&current, mark, program) {
                Some(index) => client
                    .delete(Place {
                        index,
                        app: &current[index],
                    })
                    .await
                    .map(|()| {
                        state.covers.remove(mark);
                    }),
                None => Ok(()),
            },
        };
        match (outcome, &step) {
            (Ok(()), Step::Add(_)) => report.added += 1,
            (Ok(()), Step::Update(_)) => report.updated += 1,
            (Ok(()), Step::Remove(_)) => report.removed += 1,
            (Err(e), Step::Add(w) | Step::Update(w)) => {
                report.failed.push(format!("{}: {e:#}", w.name));
            }
            (Err(e), Step::Remove(mark)) => report.failed.push(format!("{mark}: {e:#}")),
        }
    }
    Ok(report)
}

/// Whether `app` should get Irori's cover for `w`: it has none, or the one
/// Irori gave it is out of date or gone. A picture the user chose stays.
fn cover_wanted(app: &serde_json::Value, w: &Wanted, given: Option<&CoverRecord>) -> bool {
    let Some(url) = &w.cover else { return false };
    let image = app
        .get("image-path")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    match given {
        _ if image.is_empty() => true,
        Some(record) if record.path == image => &record.url != url || !Path::new(image).exists(),
        // The user's own picture.
        _ => false,
    }
}

/// Give Sunshine the cover of `w` when it wants one, and say its path. A
/// cover that can't be made leaves the application without one.
async fn give_cover(
    client: &Client,
    app: Option<&serde_json::Value>,
    w: &Wanted,
    state: &mut SunshineState,
    uploaded_paths: &mut Vec<String>,
) -> Option<String> {
    let url = w.cover.clone()?;
    let wanted = match app {
        Some(app) => cover_wanted(app, w, state.covers.get(&w.id)),
        None => true,
    };
    if !wanted {
        return None;
    }
    let made = async {
        let bytes = cover::fetch(&url).await?;
        let png = irori_core::task::spawn_blocking(move || cover::to_cover(&bytes))
            .await
            .context("Could not make the cover")??;
        client.upload_cover(&plan::cover_key(&w.id), &png).await
    }
    .await;
    match made {
        Ok(path) => {
            uploaded_paths.push(path.clone());
            state.covers.insert(
                w.id.clone(),
                CoverRecord {
                    url,
                    path: path.clone(),
                },
            );
            Some(path)
        }
        Err(e) => {
            tracing::info!("Sunshine cover of {}: {e:#}", w.name);
            None
        }
    }
}
