//! Project signed catalog bytes to one compatible listing per ID. The wire
//! format retains a conservative `packs` list for older readers, which ignore
//! `releases`. Neither the envelope nor its signed bytes are rewritten.
use std::collections::{BTreeMap, HashMap, HashSet};

use semver::{BuildMetadata, Version, VersionReq};
use serde::Deserialize;

use super::{
    AddonKind, CatalogError, CatalogPackEntry, CatalogPayload, InstalledAddonRef, RevocationEntry,
    RevocationSeverity,
};

/// Requirements are mandatory on an additional release. Unknown constraints
/// must not silently turn into a grant for a client that cannot enforce them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    entry: CatalogPackEntry,
    irori: String,
    api_version: u32,
    platforms: Vec<String>,
}

/// Decode exactly once, without buffering a second generic JSON tree.
#[derive(Deserialize)]
struct Snapshot {
    seq: u64,
    issued_at: i64,
    expires_at: i64,
    key_id: String,
    #[serde(default)]
    revoked: Vec<RevocationEntry>,
    #[serde(default)]
    packs: Vec<CatalogPackEntry>,
    #[serde(default)]
    releases: Vec<Release>,
}

fn invalid(id: &str, reason: &str) -> CatalogError {
    CatalogError::InvalidPackEntry {
        pack_id: id.to_owned(),
        reason: reason.to_owned(),
    }
}

impl Release {
    fn compatible(&self, host: &Version, platform: &str) -> Result<bool, CatalogError> {
        if self.api_version == 0
            || self.platforms.is_empty()
            || self.platforms.len() > 32
            || self.platforms.iter().any(|p| {
                p.is_empty()
                    || p.len() > 32
                    || !p.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
            || self.irori.len() > 256
            || self.entry.size_bytes == 0
        {
            return Err(invalid(
                &self.entry.id,
                "invalid release requirements or size",
            ));
        }
        let range = VersionReq::parse(&self.irori)
            .map_err(|_| invalid(&self.entry.id, "invalid Irori requirement"))?;
        let supported = match self.entry.kind {
            AddonKind::Extension => self.api_version == 1,
            AddonKind::Pack => matches!(
                self.api_version,
                crate::PACK_MANIFEST_VERSION_V1 | crate::PACK_MANIFEST_VERSION_V2
            ),
        };
        Ok(supported && range.matches(host) && self.platforms.iter().any(|p| p == platform))
    }
}

struct Group {
    author: String,
    kind: AddonKind,
    versions: HashSet<Version>,
    selected: Option<(Version, CatalogPackEntry)>,
}

impl Group {
    fn new(entry: &CatalogPackEntry) -> Self {
        Self {
            author: entry.author.clone(),
            kind: entry.kind,
            versions: HashSet::new(),
            selected: None,
        }
    }

    fn check_identity(
        &mut self,
        entry: &CatalogPackEntry,
        version: &Version,
    ) -> Result<(), CatalogError> {
        if self.kind != entry.kind || self.author != entry.author {
            return Err(invalid(&entry.id, "conflicting catalog owner or kind"));
        }
        // A second archive at the same precedence is ambiguous even when it
        // carries another build label or the two ranges happen not to overlap.
        if self.versions.len() >= 128 || !self.versions.insert(version.clone()) {
            return Err(invalid(
                &entry.id,
                "duplicate version or excessive release history",
            ));
        }
        Ok(())
    }

    fn consider(&mut self, version: Version, entry: CatalogPackEntry) {
        if self
            .selected
            .as_ref()
            .is_none_or(|(other, _)| version.cmp_precedence(other).is_gt())
        {
            self.selected = Some((version, entry));
        }
    }

    fn listing(self) -> Option<CatalogPackEntry> {
        self.selected.map(|(_, entry)| entry)
    }
}

fn checked_version(entry: &CatalogPackEntry) -> Result<Version, CatalogError> {
    entry.validate()?;
    let mut version = Version::parse(&entry.version)
        .map_err(|_| invalid(&entry.id, "invalid release version"))?;
    version.build = BuildMetadata::EMPTY;
    Ok(version)
}

fn meets_details(entry: &CatalogPackEntry, host: &Version) -> bool {
    entry
        .details
        .as_ref()
        .is_none_or(|d| super::requirements::compatible_with(&d.compatibility, host).is_ok())
}

pub(super) fn project(raw: &str) -> Result<CatalogPayload, CatalogError> {
    let host = Version::parse(env!("CARGO_PKG_VERSION"))
        .map_err(|_| CatalogError::InvalidRootMetadata("invalid host version".into()))?;
    project_for(raw, &host, std::env::consts::OS)
}

pub(super) fn project_for(
    raw: &str,
    host: &Version,
    platform: &str,
) -> Result<CatalogPayload, CatalogError> {
    let snapshot: Snapshot =
        serde_json::from_str(raw).map_err(|e| CatalogError::MalformedJson {
            kind: "catalog.json payload",
            detail: e.to_string(),
        })?;
    let mut critical = HashMap::<&str, Vec<&RevocationEntry>>::new();
    for rev in &snapshot.revoked {
        if rev.severity == RevocationSeverity::Critical {
            critical.entry(&rev.id).or_default().push(rev);
        }
    }
    let revoked = |entry: &CatalogPackEntry| {
        critical
            .get(entry.id.as_str())
            .is_some_and(|rows| rows.iter().any(|rev| rev.versions.matches(&entry.version)))
    };

    // Allocate histories only for multi-version IDs, never for every card
    // in a large, conventional v1 catalog.
    let mut groups = BTreeMap::<String, Group>::new();
    for release in snapshot.releases {
        let eligible = release.compatible(host, platform)?;
        let entry = release.entry;
        let version = checked_version(&entry)?;
        let group = groups
            .entry(entry.id.clone())
            .or_insert_with(|| Group::new(&entry));
        group.check_identity(&entry, &version)?;
        if eligible && version.pre.is_empty() && meets_details(&entry, host) && !revoked(&entry) {
            group.consider(version, entry);
        }
    }

    // Keep the featured order, appending any new IDs in deterministic order.
    let mut seen = HashSet::with_capacity(snapshot.packs.len());
    for entry in &snapshot.packs {
        if !seen.insert(&entry.id) {
            return Err(invalid(&entry.id, "duplicate legacy ID"));
        }
    }
    drop(seen);
    let mut packs = Vec::with_capacity(snapshot.packs.len().max(groups.len()));
    for entry in snapshot.packs {
        let version = checked_version(&entry)?;
        let eligible = version.pre.is_empty() && meets_details(&entry, host);
        if let Some(mut group) = groups.remove(&entry.id) {
            group.check_identity(&entry, &version)?;
            // Preserve a disabled card for revoked legacy listings only if
            // no compatible alternative is available. Authorization always
            // rechecks the revocations, including those persisted offline.
            if eligible && (group.selected.is_none() || !revoked(&entry)) {
                group.consider(version, entry);
            }
            packs.extend(group.listing());
        } else if eligible {
            packs.push(entry);
        }
    }
    packs.extend(groups.into_values().filter_map(Group::listing));
    Ok(CatalogPayload {
        seq: snapshot.seq,
        issued_at: snapshot.issued_at,
        expires_at: snapshot.expires_at,
        key_id: snapshot.key_id,
        revoked: snapshot.revoked,
        packs,
    })
}

impl CatalogPackEntry {
    /// Only higher stable releases of the installed item count as an update.
    /// Check critical revocations separately even when rendering a legacy card.
    pub fn is_update_for(&self, installed: &InstalledAddonRef) -> bool {
        self.id == installed.id
            && self.kind == installed.kind
            && matches!((Version::parse(&installed.version), Version::parse(&self.version)),
                (Ok(old), Ok(new)) if new.pre.is_empty() && new.cmp_precedence(&old).is_gt())
    }
}
