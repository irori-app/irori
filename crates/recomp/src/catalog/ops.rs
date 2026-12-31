//! Lookup, grouping, and bounded JSON parsing operations for [`Catalog`] and
//! [`CatalogEntry`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};

use super::{BootKind, Catalog, CatalogEntry, CatalogSource, FileMode, GroupedEntry, TitleGroup};
use crate::MAX_CATALOG_BYTES;
use crate::match_asset::Os;

impl CatalogEntry {
    /// Whether this entry is hidden from the default storefront (tool, source-only,
    /// or upcoming placeholder).
    pub fn is_hidden_non_game(&self) -> bool {
        self.soon
            || self
                .boot
                .as_ref()
                .is_some_and(|b| matches!(b.kind, BootKind::NotAGame | BootKind::Source))
    }

    /// Parse `"owner/name"` for GitHub-hosted projects.
    pub fn github_repo(&self) -> Option<(&str, &str)> {
        if self.gitlab.is_some() || self.server.is_some() {
            return None;
        }
        let raw = self.repo.as_deref()?.trim();
        let trimmed = raw
            .strip_prefix("https://github.com/")
            .or_else(|| raw.strip_prefix("http://github.com/"))
            .unwrap_or(raw)
            .trim_end_matches('/');
        let (owner, name) = trimmed.split_once('/')?;
        if owner.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        Some((owner, name))
    }

    /// Canonical web URL of the upstream repository.
    pub fn repo_url(&self) -> Option<String> {
        if let Some(gl) = self
            .gitlab
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(format!("https://gitlab.com/{}", gl.trim_start_matches('/')));
        }
        if let (Some(server), Some(repo)) = (
            self.server
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            self.repo
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            let host = server
                .strip_prefix("https://")
                .or_else(|| server.strip_prefix("http://"))
                .unwrap_or(server)
                .trim_end_matches('/');
            return Some(format!("https://{host}/{}", repo.trim_start_matches('/')));
        }
        let (owner, name) = self.github_repo()?;
        Some(format!("https://github.com/{owner}/{name}"))
    }

    /// Whether the catalog lists a build for `system` (`"linux"`, `"windows"`, `"macos"`).
    pub fn supports_system(&self, system: &str) -> bool {
        self.systems.iter().any(|s| s.eq_ignore_ascii_case(system))
            || self.assets.keys().any(|k| k.eq_ignore_ascii_case(system))
            || self
                .quiver
                .as_ref()
                .is_some_and(|q| q.has_installable_build(system))
    }

    /// Release tag for `os`, honoring OS-specific overrides (`linux_tag`,
    /// `windows_tag`, `macos_tag`) before falling back to `tag`.
    pub fn tag_for_os(&self, os: Os) -> Option<&str> {
        let os_specific = match os {
            Os::Linux => self.linux_tag.as_deref(),
            Os::Windows => self.windows_tag.as_deref(),
            Os::Mac => self.macos_tag.as_deref(),
        };
        non_empty(os_specific).or_else(|| non_empty(self.tag.as_deref()))
    }

    /// Canonical lowercase project key (`"github.com/owner/repo"` or
    /// `"gitlab.com/group/repo"`) used to deduplicate entries across catalogs.
    pub fn project_key(&self) -> Option<String> {
        let mut key = if let Some(gl) = self
            .gitlab
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let path = gl.trim_start_matches('/').trim_end_matches('/');
            if path.is_empty() {
                "gitlab.com".to_owned()
            } else {
                format!("gitlab.com/{path}")
            }
        } else if let (Some(server), Some(repo)) = (
            self.server
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            self.repo
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            let host = server
                .strip_prefix("https://")
                .or_else(|| server.strip_prefix("http://"))
                .unwrap_or(server)
                .trim_end_matches('/');
            let path = repo.trim_start_matches('/').trim_end_matches('/');
            if path.is_empty() {
                host.to_owned()
            } else {
                format!("{host}/{path}")
            }
        } else {
            let (owner, name) = self.github_repo()?;
            format!("github.com/{owner}/{name}")
        };
        if key.is_empty() {
            return None;
        }
        key.make_ascii_lowercase();
        Some(key)
    }

    /// Zero-allocation check equivalent to `self.project_key().as_deref() == Some(target_key)`
    /// for a lowercase canonical `target_key`.
    pub(crate) fn matches_project_key(&self, target_key: &str) -> bool {
        if let Some(gl) = self
            .gitlab
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let path = gl.trim_start_matches('/').trim_end_matches('/');
            return if path.is_empty() {
                target_key.eq_ignore_ascii_case("gitlab.com")
            } else {
                strip_prefix_ascii_ci(target_key, "gitlab.com/")
                    .is_some_and(|rest| rest.eq_ignore_ascii_case(path))
            };
        }
        if let (Some(server), Some(repo)) = (
            self.server
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            self.repo
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            let host = server
                .strip_prefix("https://")
                .or_else(|| server.strip_prefix("http://"))
                .unwrap_or(server)
                .trim_end_matches('/');
            let path = repo.trim_start_matches('/').trim_end_matches('/');
            return if path.is_empty() {
                !host.is_empty() && target_key.eq_ignore_ascii_case(host)
            } else {
                strip_prefix_ascii_ci(target_key, host)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .is_some_and(|rest| rest.eq_ignore_ascii_case(path))
            };
        }
        let Some((owner, name)) = self.github_repo() else {
            return false;
        };
        strip_prefix_ascii_ci(target_key, "github.com/")
            .and_then(|rest| strip_prefix_ascii_ci(rest, owner))
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| rest.eq_ignore_ascii_case(name))
    }

    /// Catalog feeds this entry comes from (defaults to `[RecompLauncher]` when
    /// deserialized directly from `pc-catalog.json`).
    pub fn effective_sources(&self) -> Vec<CatalogSource> {
        if !self.sources.is_empty() {
            return self.sources.clone();
        }
        if self.quiver.is_some() && self.id.starts_with("quiver:") {
            vec![CatalogSource::Quiver]
        } else if self.unbaked.is_some()
            && (self.id.starts_with("unbaked:") || self.id.starts_with("unbaked-proj:"))
        {
            vec![CatalogSource::Unbaked]
        } else {
            vec![CatalogSource::RecompLauncher]
        }
    }

    /// Whether the upstream project is archived or ended.
    pub fn is_ended(&self) -> bool {
        self.archived
            || self
                .status
                .as_deref()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("ended"))
    }

    /// Web page URL on the specified catalog feed, when available.
    pub fn page_url_for(&self, source: CatalogSource) -> Option<String> {
        match source {
            CatalogSource::RecompLauncher => {
                let has_rl = self
                    .effective_sources()
                    .contains(&CatalogSource::RecompLauncher);
                (has_rl && !self.id.is_empty() && !self.id.starts_with("quiver:"))
                    .then(|| format!("https://recomplauncher.com/game/{}", self.id))
            }
            CatalogSource::Quiver => self
                .quiver
                .as_ref()
                .map(|q| q.slug.trim())
                .filter(|s| !s.is_empty())
                .map(|slug| format!("https://quiverlauncher.com/apps/{slug}")),
            CatalogSource::Unbaked => self
                .unbaked
                .as_ref()
                .map(|u| u.slug.trim())
                .filter(|s| !s.is_empty())
                .map(|slug| format!("https://unbaked.games/games/{slug}/")),
        }
    }

    /// Whether the catalog marks this port as supporting Easy Setup.
    pub fn is_easy_setup(&self) -> bool {
        self.support
            .as_ref()
            .and_then(|s| s.easy_setup.as_deref())
            .is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("none"))
            || self
                .boot
                .as_ref()
                .and_then(|b| b.files.as_ref())
                .is_some_and(|f| {
                    matches!(
                        f.how,
                        FileMode::Folder | FileMode::Flag | FileMode::Env | FileMode::None
                    )
                })
    }

    /// Expected BYOD file mode from `boot.files`, if present.
    pub fn file_mode(&self) -> FileMode {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .map(|f| f.how)
            .unwrap_or(FileMode::Unknown)
    }

    /// Best non-empty description for this port (`description` -> `blurb` -> `about.summary`).
    pub fn best_description(&self) -> Option<&str> {
        non_empty(self.description.as_deref())
            .or_else(|| non_empty(self.blurb.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    /// Best non-empty short blurb for cards (`blurb` -> `description` -> `about.summary`).
    pub fn best_blurb(&self) -> Option<&str> {
        non_empty(self.blurb.as_deref())
            .or_else(|| non_empty(self.description.as_deref()))
            .or_else(|| non_empty(self.about.as_ref().and_then(|a| a.summary.as_deref())))
    }

    /// Best human-readable description of what original game copy is required.
    pub fn requirement_text(&self) -> Option<&str> {
        self.boot
            .as_ref()
            .and_then(|b| b.files.as_ref())
            .and_then(|f| f.what.as_deref())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.needs.as_deref().filter(|s| !s.trim().is_empty()))
    }

    /// Whether community handheld reports confirm Steam Deck support.
    pub fn supports_steam_deck(&self) -> bool {
        self.handheld.as_ref().is_some_and(|h| {
            h.ok && h
                .devices
                .iter()
                .any(|d| d.eq_ignore_ascii_case("steam deck"))
        })
    }
}

impl Catalog {
    /// Group competing ports of the same game using `catalog.titles`, selecting
    /// each group's recommended `pick` as the primary card.
    pub fn grouped_entries(&self, include_non_games: bool) -> Vec<GroupedEntry> {
        let mut by_id: HashMap<&str, &Arc<CatalogEntry>> = HashMap::with_capacity(self.apps.len());
        for app in &self.apps {
            if !app.id.is_empty() && (include_non_games || !app.is_hidden_non_game()) {
                by_id.insert(app.id.as_str(), app);
            }
        }

        let mut consumed: HashSet<&str> = HashSet::with_capacity(self.apps.len());
        let mut out: Vec<GroupedEntry> = Vec::with_capacity(self.apps.len());

        let mut groups_by_id: HashMap<&str, &TitleGroup> =
            HashMap::with_capacity(self.titles.len());
        for group in &self.titles {
            if !group.id.is_empty() {
                groups_by_id.insert(group.id.as_str(), group);
            }
        }

        for app in &self.apps {
            if app.id.is_empty() || consumed.contains(app.id.as_str()) {
                continue;
            }
            if !include_non_games && app.is_hidden_non_game() {
                continue;
            }
            if let Some(title_id) = app.title.as_deref()
                && let Some(group) = groups_by_id.get(title_id)
            {
                let mut members: Vec<&Arc<CatalogEntry>> = group
                    .pc
                    .iter()
                    .filter_map(|id| by_id.get(id.as_str()).copied())
                    .filter(|entry| !consumed.contains(entry.id.as_str()))
                    .collect();
                if !members.iter().any(|m| m.id == app.id) {
                    members.push(app);
                }
                if members.len() > 1 {
                    let pick_id = group.pick_id();
                    let primary_idx = pick_id
                        .and_then(|pid| members.iter().position(|m| m.id == pid))
                        .unwrap_or_else(|| {
                            members
                                .iter()
                                .enumerate()
                                .max_by_key(|(_, m)| {
                                    (
                                        m.is_easy_setup(),
                                        m.downloads.unwrap_or(0),
                                        m.stars.unwrap_or(0),
                                    )
                                })
                                .map(|(i, _)| i)
                                .unwrap_or(0)
                        });
                    let primary_ref = members.remove(primary_idx);
                    consumed.insert(primary_ref.id.as_str());
                    let primary = Arc::clone(primary_ref);
                    let mut alternatives = Vec::with_capacity(members.len());
                    for alt in members {
                        consumed.insert(alt.id.as_str());
                        alternatives.push(Arc::clone(alt));
                    }
                    let group_name = if group.name.trim().is_empty() {
                        primary.name.clone()
                    } else {
                        group.name.clone()
                    };
                    out.push(GroupedEntry {
                        primary,
                        group_name,
                        why: group.why.clone(),
                        alternatives,
                    });
                    continue;
                }
            }

            consumed.insert(app.id.as_str());
            out.push(GroupedEntry {
                group_name: app.name.clone(),
                primary: Arc::clone(app),
                why: None,
                alternatives: Vec::new(),
            });
        }

        out
    }

    /// Upcoming (`soon: true`) game projects from the catalog, excluding
    /// non-game tools. Returned in catalog order as single-entry groups so the
    /// Recomp storefront can display them in its Coming soon tab.
    pub fn coming_soon_entries(&self) -> Vec<GroupedEntry> {
        self.apps
            .iter()
            .filter(|app| {
                !app.id.is_empty()
                    && app.soon
                    && !app
                        .boot
                        .as_ref()
                        .is_some_and(|b| matches!(b.kind, BootKind::NotAGame))
            })
            .map(|app| GroupedEntry {
                group_name: app.name.clone(),
                why: None,
                primary: Arc::clone(app),
                alternatives: Vec::new(),
            })
            .collect()
    }

    /// Follow `catalog.replaced` redirects (bounded to prevent cycles) to
    /// resolve a legacy or renamed app id into its current canonical id.
    pub fn resolve_id<'a>(&'a self, id: &'a str) -> &'a str {
        let mut current = id;
        for _ in 0..8 {
            let Some(next) = self.replaced.get(current) else {
                break;
            };
            let trimmed = next.trim();
            if trimmed.is_empty() || trimmed == current {
                break;
            }
            current = trimmed;
        }
        current
    }

    /// Find an entry by id (case-sensitive match), falling back to `replaced`
    /// redirects and Quiver `catalog_id` matches.
    pub fn find(&self, id: &str) -> Option<&CatalogEntry> {
        if let Some(direct) = self.apps.iter().find(|a| a.id == id) {
            return Some(direct.as_ref());
        }
        let resolved = self.resolve_id(id);
        if resolved != id
            && let Some(redirected) = self.apps.iter().find(|a| a.id == resolved)
        {
            return Some(redirected.as_ref());
        }
        let quiver_id = id.strip_prefix("quiver:").unwrap_or(id);
        if let Some(found) = self
            .apps
            .iter()
            .find(|a| a.quiver.as_ref().is_some_and(|q| q.catalog_id == quiver_id))
        {
            return Some(found.as_ref());
        }
        let unbaked_slug = id.strip_prefix("unbaked:").unwrap_or(id);
        self.apps
            .iter()
            .find(|a| a.unbaked.as_ref().is_some_and(|u| u.slug == unbaked_slug))
            .map(Arc::as_ref)
    }

    /// Find the unique entry matching a normalized `owner/repo` or full repo URL.
    pub fn find_by_repo(&self, repo: &str) -> Option<&CatalogEntry> {
        let probe = CatalogEntry {
            repo: Some(repo.to_owned()),
            ..Default::default()
        };
        let key = probe.project_key()?;
        let mut matches = self.apps.iter().filter(|a| a.matches_project_key(&key));
        let first = matches.next()?;
        matches.next().is_none().then_some(first.as_ref())
    }

    /// Look up the display name for an origin id (`"n64"` -> `"Nintendo 64"`).
    pub fn origin_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.origins
            .iter()
            .find(|o| o.id.eq_ignore_ascii_case(id))
            .map(|o| o.name.as_str())
            .unwrap_or(id)
    }
}

fn non_empty(opt: Option<&str>) -> Option<&str> {
    opt.map(str::trim).filter(|s| !s.is_empty())
}

fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.as_bytes().get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix.as_bytes()) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

/// Parse a catalog JSON buffer, enforcing [`MAX_CATALOG_BYTES`].
pub fn parse_bytes(bytes: &[u8]) -> Result<Catalog> {
    if bytes.len() > MAX_CATALOG_BYTES {
        bail!(
            "Recomp catalog exceeds the {} MiB safety limit",
            MAX_CATALOG_BYTES / (1024 * 1024)
        );
    }
    let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if !matches!(
        trimmed.iter().find(|b| !b.is_ascii_whitespace()),
        Some(b'{')
    ) {
        bail!("could not parse the Recomp catalog JSON: expected a top-level JSON object");
    }
    serde_json::from_slice(trimmed).context("could not parse the Recomp catalog JSON")
}

/// Stream-parse a catalog JSON reader (e.g. a `BufReader<File>`), enforcing
/// [`MAX_CATALOG_BYTES`] without buffering the full raw file in memory.
pub fn parse_reader<R: std::io::Read>(reader: R) -> Result<Catalog> {
    use std::io::Read as _;
    let mut limited = reader.take(MAX_CATALOG_BYTES as u64 + 1);
    let mut peek = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = limited
            .read(&mut byte)
            .context("reading the Recomp catalog failed")?;
        if n == 0 {
            bail!("could not parse the Recomp catalog JSON: expected a top-level JSON object");
        }
        peek.push(byte[0]);
        if peek.len() == 3 && peek == [0xEF, 0xBB, 0xBF] {
            peek.clear();
            continue;
        }
        if peek.len() < 3 && [0xEF, 0xBB, 0xBF].starts_with(&peek) {
            continue;
        }
        if peek.len() == 1 && byte[0].is_ascii_whitespace() {
            peek.clear();
            continue;
        }
        if peek.first() != Some(&b'{') {
            bail!("could not parse the Recomp catalog JSON: expected a top-level JSON object");
        }
        break;
    }
    let chained = std::io::Cursor::new(peek).chain(&mut limited);
    let catalog: Catalog =
        serde_json::from_reader(chained).context("could not parse the Recomp catalog JSON")?;
    if limited.limit() == 0 {
        bail!(
            "Recomp catalog exceeds the {} MiB safety limit",
            MAX_CATALOG_BYTES / (1024 * 1024)
        );
    }
    Ok(catalog)
}
