//! Converting nile's state (as Heroic keeps it) into Irori's files.
//!
//! nile stores, in its config dir: `current_user.json` (`user_id`, `name`),
//! the device registration in `<md5(user_id)>.enc` (AES-256-CBC, key
//! `sha256(user_id)`, IV encrypted with AES-ECB in the first block) or in a
//! plain `user.json` (older versions), `library.json` (raw entitlements),
//! `installed.json` (`[{id, version, path, size}]`) and the installed builds'
//! manifests in `manifests/<id>.raw`.

use std::collections::BTreeSet;
use std::path::Path;

use aes::cipher::{BlockCipherDecrypt as _, BlockModeDecrypt as _, KeyInit as _, KeyIvInit as _};
use anyhow::{Context as _, Result, bail};
use irori_amazon_api::{Credentials, Entitlement};
use md5::{Digest as _, Md5};
use serde::Deserialize;
use serde_json::Value;
use sha2::Sha256;

use crate::state::{InstalledGame, Layout};

#[derive(Debug, Default, Deserialize)]
struct NileUser {
    #[serde(default)]
    user_id: String,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct NileInstalled {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    size: Option<u64>,
}

/// What was carried over.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub login: bool,
    pub installs: usize,
}

/// Decrypt one of nile's `.enc` files.
fn decrypt(bytes: &[u8], user_id: &str) -> Result<Vec<u8>> {
    if bytes.len() < 32 || !bytes.len().is_multiple_of(16) {
        bail!("the encrypted login is truncated");
    }
    let key: [u8; 32] = Sha256::digest(user_id.as_bytes()).into();
    let iv_slice: [u8; 16] = bytes[..16]
        .try_into()
        .map_err(|_| anyhow::anyhow!("the encrypted login is truncated"))?;
    let mut iv = aes::Block::from(iv_slice);
    aes::Aes256::new(&key.into()).decrypt_block(&mut iv);
    cbc::Decryptor::<aes::Aes256>::new(&key.into(), &iv)
        .decrypt_padded_vec::<aes::cipher::block_padding::Pkcs7>(&bytes[16..])
        .map_err(|_| anyhow::anyhow!("the encrypted login does not belong to this account"))
}

/// Irori credentials from nile's device registration record.
fn credentials(record: &Value, fallback_name: &str) -> Option<Credentials> {
    let s = |path: &str| {
        record
            .pointer(path)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let num = |path: &str| {
        let v = record.pointer(path)?;
        v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
    };
    let obtained = num("/NILE/token_obtain_time").unwrap_or(0.0);
    let expires_in = num("/tokens/bearer/expires_in").unwrap_or(0.0);
    Some(Credentials {
        access_token: s("/tokens/bearer/access_token").unwrap_or_default(),
        refresh_token: s("/tokens/bearer/refresh_token")?,
        expires_at: (obtained + expires_in).max(0.0) as u64,
        device_serial: s("/extensions/device_info/device_serial_number")?,
        user_id: s("/extensions/customer_info/user_id")?,
        display_name: s("/extensions/customer_info/given_name")
            .unwrap_or_else(|| fallback_name.to_string()),
    })
}

/// Delete nile's login from a folder kept as a backup. Its `.enc` file is no
/// protection: the key derives from the user id in the file beside it.
pub(crate) fn remove_nile_login(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if (name == "user.json" || name == "current_user.json" || name.ends_with(".enc"))
            && let Err(e) = std::fs::remove_file(&path)
        {
            tracing::warn!("removing {}: {e}", path.display());
        }
    }
}

fn read_login(nile_dir: &Path) -> Result<Option<Credentials>> {
    let user: NileUser =
        irori_core_io::json_store::read(&nile_dir.join("current_user.json"))?.unwrap_or_default();
    let record: Option<Value> = if !user.user_id.is_empty() {
        let name = format!("{:x}.enc", Md5::digest(user.user_id.as_bytes()));
        match std::fs::read(nile_dir.join(name)) {
            Ok(bytes) => Some(serde_json::from_slice(&decrypt(&bytes, &user.user_id)?)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).context("reading nile's login"),
        }
    } else {
        None
    };
    let record = match record {
        Some(r) => Some(r),
        None => irori_core_io::json_store::read::<Value>(&nile_dir.join("user.json"))?,
    };
    Ok(record.and_then(|r| credentials(&r, &user.name)))
}

/// Convert nile's state in `nile_dir` into Irori's files in `layout`.
///
/// * The login and owned-games list are taken only when Irori has no login,
///   so an Irori login is never replaced.
/// * Install records are merged (Irori's own entries win), with the
///   installed builds' manifests.
pub fn import_nile_dir(nile_dir: &Path, layout: &Layout) -> Result<Imported> {
    let mut imported = Imported::default();
    if !nile_dir.is_dir() {
        return Ok(imported);
    }
    if layout.read_credentials().is_none()
        && let Some(creds) = read_login(nile_dir)?
    {
        layout.write_credentials(&creds)?;
        imported.login = true;
        if let Some(list) =
            irori_core_io::json_store::read::<Vec<Entitlement>>(&nile_dir.join("library.json"))
                .ok()
                .flatten()
        {
            layout.write_entitlements(&irori_amazon_api::library::dedupe(list))?;
        }
    }

    imported.installs = merge_installs(nile_dir, layout, None)?;
    Ok(imported)
}

/// Add nile's installs that Irori does not know yet, with their manifests,
/// and return how many were added.
///
/// With `seen` (background sync), every install whose folder exists is noted
/// in it, and only installs neither noted before nor already in Irori are
/// added: a game the user took out of Irori is not brought back, and an
/// install whose folder is gone is skipped until it is there.
fn merge_installs(
    nile_dir: &Path,
    layout: &Layout,
    mut seen: Option<&mut BTreeSet<String>>,
) -> Result<usize> {
    let nile_installed: Vec<NileInstalled> =
        irori_core_io::json_store::read(&nile_dir.join("installed.json"))?.unwrap_or_default();
    if nile_installed.is_empty() {
        return Ok(0);
    }
    let before_seen = seen.as_deref().cloned().unwrap_or_default();
    let mut installed = layout.read_installed();
    let mut added = 0;
    for game in nile_installed {
        if game.id.is_empty() || game.path.is_empty() {
            continue;
        }
        if let Some(seen) = seen.as_deref_mut() {
            if !Path::new(&game.path).is_dir() {
                continue;
            }
            seen.insert(game.id.clone());
            if before_seen.contains(&game.id) {
                continue;
            }
        }
        if installed.contains_key(&game.id) {
            continue;
        }
        let manifest = nile_dir.join("manifests").join(format!("{}.raw", game.id));
        if let Ok(bytes) = std::fs::read(&manifest) {
            layout.write_manifest(&game.id, &bytes)?;
        }
        installed.insert(
            game.id,
            InstalledGame {
                version: game.version,
                path: game.path.into(),
                size: game.size.unwrap_or(0),
            },
        );
        added += 1;
    }
    if added > 0 {
        layout.write_installed(&installed)?;
    }
    Ok(added)
}

/// Add the installs nile lists that are new since the last sync (see
/// [`merge_installs`]); the login and library are left alone.
pub(crate) fn import_unseen_installs(
    nile_dir: &Path,
    layout: &Layout,
    seen: &mut BTreeSet<String>,
) -> Result<usize> {
    if !nile_dir.is_dir() {
        return Ok(0);
    }
    merge_installs(nile_dir, layout, Some(seen))
}

impl crate::AmazonStore {
    /// Background sync: add unseen Heroic Amazon installs under `files_lock`,
    /// update the in-memory install map, and refresh the library only if a
    /// newly imported game is missing from cached entitlements.
    pub async fn sync_heroic_installs(
        &self,
        heroic_config_dir: &Path,
        seen: &mut BTreeSet<String>,
    ) -> Result<usize> {
        use irori_core::{Event, Runner, Store as _};

        let _guard = self.files_lock.lock().await;
        let nile_dir = heroic_config_dir.join("nile_config").join("nile");
        let layout = self.layout.clone();
        let mut local_seen = std::mem::take(seen);
        let (local_seen, result, reloaded) = Self::blocking(move || {
            let result = import_unseen_installs(&nile_dir, &layout, &mut local_seen);
            let reloaded = matches!(result, Ok(n) if n > 0).then(|| layout.read_installed());
            (local_seen, result, reloaded)
        })
        .await?;
        *seen = local_seen;
        let added = result.context("Could not read the Amazon Games installs from Heroic")?;
        if let Some(reloaded) = reloaded {
            let needs_refresh = {
                let mut state = self.state.write();
                state.installed = reloaded;
                state
                    .installed
                    .keys()
                    .any(|id| !state.entitlements.contains_key(id))
            };
            self.rebuild_library();
            drop(_guard);
            self.bus.emit(Event::LibraryChanged(Runner::Nile));
            if needs_refresh
                && self.is_logged_in()
                && let Err(e) = self.refresh(false).await
            {
                tracing::warn!("refreshing Amazon Games after Heroic sync: {e:#}");
            }
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use aes::cipher::{BlockCipherEncrypt as _, BlockModeEncrypt as _};

    use super::*;

    /// Encrypt like nile's `Config.write(..., JSONENC)`.
    fn encrypt(plain: &[u8], user_id: &str) -> Vec<u8> {
        let key: [u8; 32] = Sha256::digest(user_id.as_bytes()).into();
        let iv = aes::Block::from([9u8; 16]);
        let body = cbc::Encryptor::<aes::Aes256>::new(&key.into(), &iv)
            .encrypt_padded_vec::<aes::cipher::block_padding::Pkcs7>(plain);
        let mut enc_iv = iv;
        aes::Aes256::new(&key.into()).encrypt_block(&mut enc_iv);
        [enc_iv.as_slice(), &body].concat()
    }

    #[test]
    fn decrypts_frozen_pre_migration_nile_enc_vector() {
        // Generated independently with OpenSSL AES-256-ECB + AES-256-CBC-PKCS7
        // matching nile's format (and pre-0.2 cbc / pre-0.9 aes).
        let enc = hex::decode(
            "c42b259d1d855f6a0ebc477fb1827705e86b8b8808a343f129d6022bb5b056a36617921329bfa4fa0b81b33af2862c09",
        )
        .unwrap();
        let plain = decrypt(&enc, "amzn1.account.FROZEN").unwrap();
        assert_eq!(plain, br#"{"token":"frozen-nile-v01"}"#);
        assert_eq!(
            encrypt(br#"{"token":"frozen-nile-v01"}"#, "amzn1.account.FROZEN"),
            enc
        );
    }

    fn record() -> Value {
        serde_json::json!({
            "tokens": {"bearer": {"access_token": "Atna|a", "refresh_token": "Atnr|r", "expires_in": "3600"}},
            "extensions": {
                "device_info": {"device_serial_number": "SERIAL"},
                "customer_info": {"given_name": "Radu", "user_id": "amzn1.account.X"}},
            "NILE": {"token_obtain_time": 1000.5}
        })
    }

    #[test]
    fn imports_encrypted_login_installs_and_manifests() {
        let tmp = tempfile::tempdir().unwrap();
        let nile = tmp.path().join("nile");
        std::fs::create_dir_all(nile.join("manifests")).unwrap();
        let uid = "amzn1.account.X";
        std::fs::write(
            nile.join("current_user.json"),
            br#"{"name": "Radu", "user_id": "amzn1.account.X"}"#,
        )
        .unwrap();
        std::fs::write(
            nile.join(format!("{:x}.enc", Md5::digest(uid))),
            encrypt(record().to_string().as_bytes(), uid),
        )
        .unwrap();
        std::fs::write(
            nile.join("library.json"),
            br#"[{"id":"e1","product":{"id":"a","title":"A","sku":"S"}}]"#,
        )
        .unwrap();
        std::fs::write(
            nile.join("installed.json"),
            br#"[{"id":"a","version":"1","path":"/h/A"},{"id":"b","version":"2","path":"/h/B","size":10}]"#,
        )
        .unwrap();
        std::fs::write(nile.join("manifests/b.raw"), b"manifest").unwrap();

        let layout = Layout::new(tmp.path().join("irori"));
        let mut existing = crate::state::Installed::new();
        existing.insert(
            "a".into(),
            InstalledGame {
                version: "9".into(),
                path: "/e/A".into(),
                size: 0,
            },
        );
        layout.write_installed(&existing).unwrap();

        let imported = import_nile_dir(&nile, &layout).unwrap();
        assert_eq!(
            imported,
            Imported {
                login: true,
                installs: 1
            }
        );
        let creds = layout.read_credentials().unwrap();
        assert_eq!(creds.refresh_token, "Atnr|r");
        assert_eq!(creds.device_serial, "SERIAL");
        assert_eq!(creds.display_name, "Radu");
        assert_eq!(creds.expires_at, 4600);
        assert_eq!(
            layout.read_entitlements()[0].product.sku.as_deref(),
            Some("S")
        );
        let installed = layout.read_installed();
        assert_eq!(installed["a"].path, Path::new("/e/A"));
        assert_eq!(installed["b"].size, 10);
        assert_eq!(layout.read_manifest("b").unwrap(), b"manifest");

        // A second import keeps Irori's login.
        let again = import_nile_dir(&nile, &layout).unwrap();
        assert_eq!(again, Imported::default());
        assert!(
            import_nile_dir(&tmp.path().join("missing"), &layout).unwrap() == Imported::default()
        );
    }

    #[test]
    fn imports_legacy_plain_login_and_rejects_wrong_key() {
        let tmp = tempfile::tempdir().unwrap();
        let nile = tmp.path().join("nile");
        std::fs::create_dir_all(&nile).unwrap();
        std::fs::write(nile.join("user.json"), record().to_string()).unwrap();
        let layout = Layout::new(tmp.path().join("irori"));
        assert!(import_nile_dir(&nile, &layout).unwrap().login);
        assert_eq!(
            layout.read_credentials().unwrap().user_id,
            "amzn1.account.X"
        );

        let enc = encrypt(b"{}", "someone");
        assert!(decrypt(&enc, "other").is_err());
        assert_eq!(decrypt(&enc, "someone").unwrap(), b"{}");
        assert!(decrypt(&[0; 8], "x").is_err());
    }

    #[test]
    fn syncs_only_new_installs_whose_folder_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let nile = tmp.path().join("nile");
        std::fs::create_dir_all(nile.join("manifests")).unwrap();
        let games = tmp.path().join("games");
        for dir in ["A", "B"] {
            std::fs::create_dir_all(games.join(dir)).unwrap();
        }
        let write_installed = |ids: &[(&str, &str)]| {
            let list: Vec<Value> = ids
                .iter()
                .map(|(id, dir)| {
                    serde_json::json!({
                        "id": id, "version": "1",
                        "path": games.join(dir).to_string_lossy(), "size": 5
                    })
                })
                .collect();
            std::fs::write(nile.join("installed.json"), Value::from(list).to_string()).unwrap();
        };
        write_installed(&[("a", "A"), ("gone", "Gone")]);
        std::fs::write(nile.join("manifests/a.raw"), b"manifest a").unwrap();
        let layout = Layout::new(tmp.path().join("irori"));
        let mut seen = BTreeSet::new();

        // A new install is added with its manifest; one without a folder is not.
        assert_eq!(
            import_unseen_installs(&nile, &layout, &mut seen).unwrap(),
            1
        );
        assert_eq!(layout.read_installed()["a"].path, games.join("A"));
        assert_eq!(layout.read_manifest("a").unwrap(), b"manifest a");
        assert_eq!(seen, BTreeSet::from(["a".to_string()]));

        // Taken out of Irori: not brought back. Installed later in Heroic: added.
        layout
            .write_installed(&crate::state::Installed::new())
            .unwrap();
        write_installed(&[("a", "A"), ("b", "B")]);
        assert_eq!(
            import_unseen_installs(&nile, &layout, &mut seen).unwrap(),
            1
        );
        let installed = layout.read_installed();
        assert!(!installed.contains_key("a"));
        assert_eq!(installed["b"].size, 5);
        assert_eq!(
            import_unseen_installs(&nile, &layout, &mut seen).unwrap(),
            0
        );

        // No Heroic data: nothing to do.
        let missing = tmp.path().join("missing");
        assert_eq!(
            import_unseen_installs(&missing, &layout, &mut seen).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn sync_heroic_installs_updates_live_store_once() {
        use irori_core::{Event, EventBus, Runner, Store as _};
        use irori_settings_schema::AppSettings;
        use std::sync::Arc;

        let tmp = tempfile::tempdir().unwrap();
        let heroic = tmp.path().join("heroic");
        let nile = heroic.join("nile_config/nile");
        std::fs::create_dir_all(&nile).unwrap();
        let game_dir = tmp.path().join("games/A");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(
            nile.join("installed.json"),
            serde_json::json!([{
                "id": "prod-a",
                "version": "1",
                "path": game_dir.to_string_lossy(),
                "size": 42
            }])
            .to_string(),
        )
        .unwrap();

        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        let store = crate::AmazonStore::with_dirs(
            bus,
            Arc::new(|| Arc::new(AppSettings::default())),
            tmp.path().join("irori/config"),
            tmp.path().join("irori/cache"),
            tmp.path().join("irori/sdk"),
            irori_amazon_api::Endpoints::default(),
            None,
        );
        let mut seen = BTreeSet::new();

        assert_eq!(
            store
                .sync_heroic_installs(&heroic, &mut seen)
                .await
                .unwrap(),
            1
        );
        assert!(store.game("prod-a").is_some_and(|g| g.is_installed));
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::LibraryChanged(Runner::Nile))
        ));
        assert!(rx.try_recv().is_err(), "emits LibraryChanged once");
        assert_eq!(
            store
                .sync_heroic_installs(&heroic, &mut seen)
                .await
                .unwrap(),
            0
        );
    }
}
