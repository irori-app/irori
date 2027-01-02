//! Extension art writes (`host.library.set_art`), local game creation validation
//! (`host.library.add_local` -> `SideloadBridge`), and path lookup (`host.library.find_by_path`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{Paths, game::GameOverrides, paths::sanitize};
use irori_core_io::json_store;
use irori_extensions::FileHandleStore;
use irori_extensions::host_api::media_sys::validate_image_bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{LibrarySnapshot, UserData, UserDataService};

use super::batch_undo::{ExtensionUndoLedger, UndoKind, parse_game_id};
use super::query::visible_with_scopes;
use super::{ExtensionScopes, R_PATHS, safe_text};

const MAX_ART_BATCH: usize = 100;
const MAX_ART_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ArtUndoItem {
    pub key: String,
    pub kind: String,
    pub prev_val: Option<String>,
    pub prev_owner: Option<String>,
}

#[derive(Deserialize)]
struct SetArtItem {
    key: String,
    kind: String,
    #[serde(default)]
    source: Option<Value>,
}

fn owners_path() -> PathBuf {
    Paths::get().state_dir().join("ext-art-owners.json")
}

fn art_slot_mut<'a>(ov: &'a mut GameOverrides, kind: &str) -> Result<&'a mut Option<String>> {
    match kind {
        "cover" => Ok(&mut ov.art_cover),
        "coverSquare" => Ok(&mut ov.art_square),
        "coverWide" => Ok(&mut ov.art_wide),
        "hero" => Ok(&mut ov.art_background),
        "logo" => Ok(&mut ov.art_logo),
        _ => bail!("unsupported art kind '{kind}'"),
    }
}

pub(crate) fn set_art(
    ud: &UserDataService,
    lib: &LibrarySnapshot,
    ext_id: &str,
    scopes: ExtensionScopes,
    files: Option<&FileHandleStore>,
    params: Value,
    hash: fn(&[u8]) -> String,
) -> Result<Value> {
    let label = params
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("Set artwork")
        .to_owned();
    let items: Vec<SetArtItem> = match params.get("items") {
        Some(arr) => serde_json::from_value(arr.clone()).context("invalid set_art items")?,
        None => vec![serde_json::from_value(params).context("invalid set_art params")?],
    };
    ensure!(
        (1..=MAX_ART_BATCH).contains(&items.len()),
        "set_art requires 1..=100 items"
    );

    let snap = ud.snapshot();
    let mut owners: BTreeMap<String, String> =
        json_store::read(&owners_path())?.unwrap_or_default();
    let (mut prepared, mut skipped) = (Vec::new(), 0usize);

    for item in items {
        let id = parse_game_id(&item.key)?;
        lib.entry_of(&id)
            .filter(|g| {
                g.key_str().as_str() == item.key
                    && visible_with_scopes(g, &snap, scopes, lib.hidden_locked)
            })
            .context("unavailable game")?;
        let okey = format!("{}|{}", item.key, item.kind);
        let cur_owner = owners.get(&okey).map(String::as_str);
        let mut dummy = snap.overrides.get(&item.key).cloned().unwrap_or_default();
        if art_slot_mut(&mut dummy, &item.kind)?.is_some() && cur_owner != Some(ext_id) {
            skipped += 1;
            continue;
        }
        let next_val = match item.source {
            None if cur_owner != Some(ext_id) => {
                skipped += 1;
                continue;
            }
            None => None,
            Some(src) => {
                let handle = src
                    .get("handle")
                    .and_then(Value::as_str)
                    .context("missing art handle")?;
                let bytes = files
                    .context("file handles unavailable")?
                    .read_file_bounded(
                        ext_id,
                        handle,
                        src.get("rel").and_then(Value::as_str),
                        MAX_ART_BYTES,
                    )?;
                let ext = validate_image_bytes(&bytes)?;
                let digest = hash(&bytes);
                let dir = Paths::get()
                    .data
                    .join("covers")
                    .join("ext")
                    .join(sanitize(ext_id));
                std::fs::create_dir_all(&dir)?;
                let dest = dir.join(format!("{}.{ext}", digest.get(..16).unwrap_or(&digest)));
                let tmp = dir.join(format!(".art-{}.tmp", uuid::Uuid::new_v4().simple()));
                std::fs::write(&tmp, &bytes)?;
                std::fs::rename(&tmp, &dest)?;
                Some(dest.to_string_lossy().into_owned())
            }
        };
        prepared.push((item.key, item.kind, next_val));
    }

    let mut before = Vec::new();
    ud.update(None, |d| {
        for (key, kind, next) in &prepared {
            let okey = format!("{key}|{kind}");
            let prev_owner = owners.get(&okey).cloned();
            let ov = d.overrides.entry(key.clone()).or_default();
            if let Ok(slot) = art_slot_mut(ov, kind) {
                let prev_val = std::mem::replace(slot, next.clone());
                if next.is_some() {
                    owners.insert(okey, ext_id.to_owned());
                } else {
                    owners.remove(&okey);
                }
                before.push(ArtUndoItem {
                    key: key.clone(),
                    kind: kind.clone(),
                    prev_val,
                    prev_owner,
                });
            }
            if ov.is_empty() {
                d.overrides.remove(key);
            }
        }
    });
    json_store::write(&owners_path(), &owners)?;
    let undo_id = (!before.is_empty())
        .then(|| ExtensionUndoLedger::push(ext_id, label, UndoKind::ArtSet { before }))
        .transpose()?;
    Ok(json!({ "updated": prepared.len(), "skipped": skipped, "undo_id": undo_id }))
}

pub(crate) fn restore_art(ud: &UserDataService, before: Vec<ArtUndoItem>) -> Result<()> {
    let mut owners: BTreeMap<String, String> =
        json_store::read(&owners_path())?.unwrap_or_default();
    ud.update(None, |d| {
        for item in before {
            let okey = format!("{}|{}", item.key, item.kind);
            let ov = d.overrides.entry(item.key.clone()).or_default();
            if let Ok(slot) = art_slot_mut(ov, &item.kind) {
                *slot = item.prev_val;
            }
            if ov.is_empty() {
                d.overrides.remove(&item.key);
            }
            if let Some(o) = item.prev_owner {
                owners.insert(okey, o);
            } else {
                owners.remove(&okey);
            }
        }
    });
    json_store::write(&owners_path(), &owners)?;
    Ok(())
}

pub(crate) fn prepare_add_local(
    ext_id: &str,
    files: Option<&FileHandleStore>,
    p: Value,
) -> Result<(String, PathBuf, String)> {
    let s = |k: &str| p.get(k).and_then(Value::as_str);
    let title = safe_text(s("title").context("missing 'title'")?, 200);
    ensure!(!title.is_empty(), "invalid local game title");
    let (_, path) = files
        .context("file handles unavailable")?
        .resolve_confined(
            ext_id,
            s("handle").context("missing 'handle'")?,
            s("rel"),
            false,
        )?;
    let m = std::fs::symlink_metadata(&path)?;
    ensure!(
        !m.file_type().is_symlink() && (m.is_file() || m.is_dir()),
        "target must be a file or dir"
    );
    Ok((
        title,
        path,
        s("label").unwrap_or("Add local game").to_owned(),
    ))
}

pub(crate) fn find_by_path(
    lib: &LibrarySnapshot,
    user: &UserData,
    ext_id: &str,
    scopes: ExtensionScopes,
    files: Option<&FileHandleStore>,
    p: Value,
) -> Result<Value> {
    let s = |k: &str| p.get(k).and_then(Value::as_str);
    let target = if let Some(h) = s("handle") {
        files
            .context("file handles unavailable")?
            .resolve_confined(ext_id, h, s("rel"), false)?
            .1
    } else if let Some(raw) = s("path") {
        ensure!(scopes.has_r(R_PATHS), "missing library.read.paths");
        PathBuf::from(raw)
    } else {
        bail!("find_by_path requires {{ handle, rel? }} or {{ path }}");
    };
    let needle = std::fs::canonicalize(&target).unwrap_or(target);
    let matches: Vec<Value> = lib
        .games
        .iter()
        .filter(|g| visible_with_scopes(g, user, scopes, lib.hidden_locked))
        .filter(|g| {
            g.install_path().is_some_and(|ip| {
                let c = std::fs::canonicalize(&ip).unwrap_or(ip);
                c == needle || needle.starts_with(&c)
            })
        })
        .map(|g| json!({ "key": g.key_str().as_str(), "title": safe_text(&g.title, 240) }))
        .collect();
    Ok(json!({ "matches": matches }))
}
