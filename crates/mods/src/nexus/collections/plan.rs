//! What installing a collection means: its mods in the order to install them,
//! where each one comes from, and the load order its rules ask for. A pure
//! plan from the revision and the manifest; nothing is downloaded here.

use std::collections::HashMap;

use super::manifest::{Choices, Manifest, ManifestMod, Reference};
use super::{Revision, RevisionMod};

/// Where one of the collection's mods comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A file on Nexus Mods.
    Nexus {
        domain: String,
        mod_id: u64,
        file_id: u64,
    },
    /// Packed in the collection's archive, in this folder of `bundled/`.
    Bundle { folder: String },
    /// A direct download link.
    Direct { url: String },
    /// The user gets it from a web page (`browse`) or by following the
    /// author's instructions (`manual`).
    Manual {
        url: Option<String>,
        instructions: String,
    },
}

/// One mod to install.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanMod {
    /// Its place in the manifest's `mods`.
    pub index: usize,
    pub name: String,
    pub version: String,
    pub author: String,
    /// The file's name on Nexus Mods, when the revision lists it.
    pub file_name: String,
    /// Another file of a mod the collection also installs a bigger one of,
    /// such as a patch.
    pub addon: bool,
    pub size_bytes: u64,
    pub optional: bool,
    /// Mods of a lower phase install (and deploy) first.
    pub phase: u64,
    pub origin: Origin,
    pub md5: Option<String>,
    /// The installer choices the author made.
    pub choices: Option<Choices>,
}

/// A collection ready to install.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub name: String,
    pub domain: String,
    pub author: String,
    pub instructions: String,
    /// The mods in load order: earliest first, so the last of two mods that
    /// provide a file wins. Phase first, then what the rules ask for.
    pub mods: Vec<PlanMod>,
    /// A Bethesda game's plugins in the collection's load order (those the
    /// author left enabled).
    pub plugins: Vec<String>,
    /// The game versions the author made the collection for.
    pub game_versions: Vec<String>,
}

impl Plan {
    /// Mods the collection needs, not counting optional ones.
    pub fn required(&self) -> usize {
        self.mods.iter().filter(|m| !m.optional).count()
    }

    /// Total download size of the mods on Nexus Mods that `keep` allows.
    pub fn download_bytes(&self, keep: impl Fn(&PlanMod) -> bool) -> u64 {
        self.mods
            .iter()
            .filter(|m| keep(m) && matches!(m.origin, Origin::Nexus { .. }))
            .map(|m| m.size_bytes)
            .sum()
    }
}

/// The plan for `manifest`, with the revision's mod list for names and sizes.
pub fn plan(revision: &Revision, manifest: &Manifest) -> Plan {
    let listed: HashMap<u64, &RevisionMod> = revision.mods.iter().map(|m| (m.file_id, m)).collect();
    let mut mods: Vec<PlanMod> = manifest
        .mods
        .iter()
        .enumerate()
        .map(|(index, m)| plan_mod(index, m, &listed, &manifest.info.domain_name))
        .collect();
    mark_addons(&mut mods);
    let order = load_order(&mods, manifest);
    let by_index: HashMap<usize, PlanMod> = mods.into_iter().map(|m| (m.index, m)).collect();
    let info = &manifest.info;
    Plan {
        name: if info.name.is_empty() {
            revision.summary.name.clone()
        } else {
            info.name.clone()
        },
        domain: if info.domain_name.is_empty() {
            revision.summary.domain.clone()
        } else {
            info.domain_name.clone()
        },
        author: if info.author.is_empty() {
            revision.summary.author.clone()
        } else {
            info.author.clone()
        },
        instructions: if revision.instructions.is_empty() {
            info.install_instructions.clone()
        } else {
            revision.instructions.clone()
        },
        mods: order
            .into_iter()
            .filter_map(|i| by_index.get(&i).cloned())
            .collect(),
        plugins: manifest
            .plugins
            .iter()
            .filter(|p| p.enabled != Some(false) && !p.name.is_empty())
            .map(|p| p.name.clone())
            .collect(),
        game_versions: manifest.info.game_versions.clone(),
    }
}

/// Where one Nexus mod comes in several files, the biggest is the mod itself
/// and the others are its additions.
fn mark_addons(mods: &mut [PlanMod]) {
    let mut main: HashMap<(String, u64), (u64, u64)> = HashMap::new();
    for m in mods.iter() {
        if let Origin::Nexus {
            domain,
            mod_id,
            file_id,
        } = &m.origin
        {
            let best = main
                .entry((domain.clone(), *mod_id))
                .or_insert((m.size_bytes, *file_id));
            if m.size_bytes > best.0 {
                *best = (m.size_bytes, *file_id);
            }
        }
    }
    for m in mods {
        if let Origin::Nexus {
            domain,
            mod_id,
            file_id,
        } = &m.origin
        {
            m.addon = main
                .get(&(domain.clone(), *mod_id))
                .is_some_and(|(_, main_file)| main_file != file_id);
        }
    }
}

fn plan_mod(
    index: usize,
    m: &ManifestMod,
    listed: &HashMap<u64, &RevisionMod>,
    collection_domain: &str,
) -> PlanMod {
    let src = &m.source;
    let on_nexus = src.file_id.and_then(|f| listed.get(&f).copied());
    let origin = match src.kind.as_str() {
        "nexus" => match (src.mod_id.or(on_nexus.map(|l| l.mod_id)), src.file_id) {
            (Some(mod_id), Some(file_id)) => Origin::Nexus {
                domain: [m.domain_name.as_str(), collection_domain]
                    .into_iter()
                    .chain(on_nexus.map(|l| l.domain.as_str()))
                    .find(|d| !d.is_empty())
                    .unwrap_or_default()
                    .to_string(),
                mod_id,
                file_id,
            },
            _ => manual(m),
        },
        "bundle" => match src
            .file_expression
            .clone()
            .or_else(|| src.logical_filename.clone())
            .filter(|f| !f.is_empty() && !f.contains(['/', '\\']) && f != "..")
        {
            Some(folder) => Origin::Bundle { folder },
            None => manual(m),
        },
        "direct"
            if src
                .url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://")) =>
        {
            Origin::Direct {
                url: src.url.clone().unwrap_or_default(),
            }
        }
        _ => manual(m),
    };
    PlanMod {
        index,
        name: if m.name.is_empty() {
            on_nexus.map(|l| l.mod_name.clone()).unwrap_or_default()
        } else {
            m.name.clone()
        },
        version: m.version.clone(),
        author: m
            .author
            .clone()
            .or_else(|| on_nexus.map(|l| l.author.clone()))
            .unwrap_or_default(),
        file_name: on_nexus.map(|l| l.file_name.clone()).unwrap_or_default(),
        addon: false,
        size_bytes: on_nexus
            .map(|l| l.size_bytes)
            .or(src.file_size)
            .unwrap_or(0),
        optional: m.optional,
        phase: m.phase.unwrap_or(0),
        origin,
        md5: src.md5.clone(),
        choices: m.choices.clone(),
    }
}

fn manual(m: &ManifestMod) -> Origin {
    Origin::Manual {
        url: m.source.url.clone().filter(|u| u.starts_with("https://")),
        instructions: m
            .source
            .instructions
            .clone()
            .or_else(|| m.instructions.clone())
            .unwrap_or_default(),
    }
}

/// The manifest mod a rule's reference names, by the first thing that fits.
fn resolve(r: &Reference, mods: &[ManifestMod]) -> Option<usize> {
    let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
    mods.iter().position(|m| {
        let s = &m.source;
        same(&r.tag, &s.tag)
            || same(&r.file_md5, &s.md5)
            || same(&r.md5_hint, &s.md5)
            || same(&r.logical_file_name, &s.logical_filename)
            || same(&r.file_expression, &s.file_expression)
            || r.repo.as_ref().is_some_and(|p| {
                p.mod_id.is_some()
                    && p.mod_id == s.mod_id
                    && (p.file_id.is_none() || p.file_id == s.file_id)
            })
            || r.id_hint
                .as_deref()
                .is_some_and(|h| !m.name.is_empty() && h.starts_with(&m.name))
    })
}

/// Indices of `mods` in load order: by phase, and within it as the `before`
/// and `after` rules ask. Where rules contradict each other, the manifest's
/// own order breaks the tie.
fn load_order(mods: &[PlanMod], manifest: &Manifest) -> Vec<usize> {
    let n = mods.len();
    // edges[a] holds the mods that must load after `a`.
    let mut edges: Vec<Vec<usize>> = vec![Vec::new(); n];
    for rule in &manifest.mod_rules {
        let (Some(a), Some(b)) = (
            resolve(&rule.source, &manifest.mods),
            resolve(&rule.reference, &manifest.mods),
        ) else {
            continue;
        };
        if a == b || mods.get(a).map(|m| m.phase) != mods.get(b).map(|m| m.phase) {
            continue;
        }
        match rule.kind.as_str() {
            "before" => {
                if let Some(list) = edges.get_mut(a) {
                    list.push(b);
                }
            }
            "after" => {
                if let Some(list) = edges.get_mut(b) {
                    list.push(a);
                }
            }
            _ => {}
        }
    }
    let mut waiting = vec![0usize; n];
    for &next in edges.iter().flatten() {
        if let Some(slot) = waiting.get_mut(next) {
            *slot += 1;
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut done = vec![false; n];
    while order.len() < n {
        // The earliest (by phase, then manifest place) mod nothing waits on;
        // with a cycle, the earliest of those left.
        let pick = (0..n)
            .filter(|&i| !done.get(i).copied().unwrap_or(true))
            .min_by_key(|&i| {
                let phase = mods.get(i).map_or(u64::MAX, |m| m.phase);
                let blocked = waiting.get(i).copied().unwrap_or(0) > 0;
                (phase, blocked, i)
            });
        let Some(i) = pick else { break };
        if let Some(slot) = done.get_mut(i) {
            *slot = true;
        }
        order.push(i);
        if let Some(nexts) = edges.get(i) {
            for &next in nexts {
                if let Some(slot) = waiting.get_mut(next) {
                    *slot = slot.saturating_sub(1);
                }
            }
        }
    }
    order
}
