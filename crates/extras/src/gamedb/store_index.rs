//! LizardByte GameDB native store index: Steam and GOG external IDs sharded
//! by the first byte of `SHA-256(uid)`.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{Client, OwnStoreId, fresh_json, save_json};

const MANIFEST_TTL: Duration = Duration::from_secs(24 * 3600);
const SHARD_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_SHARD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Default, Clone, Deserialize, Serialize)]
#[serde(default)]
struct Manifest {
    schema_version: u32,
    shards_per_store: u32,
    shard_algorithm: String,
    partial: bool,
}

impl Manifest {
    fn supported(&self) -> bool {
        self.schema_version == 1
            && self.shards_per_store == 256
            && self.shard_algorithm == "uid-sha256-first-byte-hex"
    }
}

type Shard = BTreeMap<String, Vec<u64>>;

pub(super) enum Indexed {
    Ids(Vec<u64>),
    Absent,
    Unknown,
}

pub(super) fn shard_of(uid: &str) -> String {
    let digest = Sha256::digest(uid.as_bytes());
    format!("{:02x}", digest[0])
}

pub(super) async fn lookup_store_index(
    client: &Client,
    dir: &Path,
    own: OwnStoreId,
) -> Result<Indexed> {
    let manifest_path = dir.join("store-index").join("manifest.json");
    let manifest: Option<Manifest> =
        match fresh_json::<Option<Manifest>>(&manifest_path, MANIFEST_TTL).await {
            Some(m) => m,
            None => {
                let fetched = client
                    .get_json::<Manifest>("/store-index/v1/manifest.json", MAX_MANIFEST_BYTES)
                    .await?
                    .filter(Manifest::supported);
                save_json(&manifest_path, &fetched).await;
                fetched
            }
        };
    let Some(manifest) = manifest else {
        return Ok(Indexed::Unknown);
    };

    let (store, uid) = match own {
        OwnStoreId::Steam(id) => ("steam", id.to_string()),
        OwnStoreId::Gog(id) => ("gog", id.to_string()),
    };
    let shard = shard_of(&uid);
    let shard_path = dir
        .join("store-index")
        .join(store)
        .join(format!("{shard}.json"));
    let rows: Shard = match fresh_json(&shard_path, SHARD_TTL).await {
        Some(rows) => rows,
        None => match client
            .get_json::<Shard>(
                &format!("/store-index/v1/{store}/{shard}.json"),
                MAX_SHARD_BYTES,
            )
            .await?
        {
            Some(rows) => {
                save_json(&shard_path, &rows).await;
                rows
            }
            None => return Ok(Indexed::Unknown),
        },
    };
    Ok(match rows.get(&uid) {
        Some(ids) => Indexed::Ids(ids.iter().copied().filter(|id| *id > 0).collect()),
        None if manifest.partial => Indexed::Unknown,
        None => Indexed::Absent,
    })
}
