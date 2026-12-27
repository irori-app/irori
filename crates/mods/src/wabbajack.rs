//! Wabbajack modlists: the public gallery, Wabbajack's command line program
//! that installs a list without its window, and what it prints.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::Path;

use serde::Deserialize;

/// The index of the gallery's repositories (`name` → `modlists.json` URL).
pub const REPOSITORIES_URL: &str =
    "https://raw.githubusercontent.com/wabbajack-tools/mod-lists/master/repositories.json";

/// The lists the Wabbajack team features, as `repository/machineURL`.
pub const FEATURED_URL: &str =
    "https://raw.githubusercontent.com/wabbajack-tools/mod-lists/master/featured_lists.json";

/// The repository whose lists are all official.
const OFFICIAL_REPOSITORY: &str = "wj-featured";

/// Wabbajack's command line program, the pinned Linux x86_64 release.
pub mod engine {
    pub const LABEL: &str = "Wabbajack CLI 4.3.2.2";
    /// A `.tar.gz`.
    pub const URL: &str = "https://github.com/wabbajack-tools/wabbajack/releases/download/4.3.2.2/4.3.2.2-linux-x64.tar.gz";
    pub const SHA256: &str = "4e8e6722a1e63c0174b9ddad7c97bdcc47019b53f75f81d634bbe9fa9177c1b9";
    /// The program inside the unpacked release.
    pub const PROGRAM: &str = "Wabbajack-4.3.2.2/cli/wabbajack-cli";
    /// Hands over the Nexus Mods login, so the key is never written to disk
    /// for the program.
    pub const LOGIN_ENV: &str = "NEXUS_OAUTH_INFO";

    /// The value of [`LOGIN_ENV`] for the user's API key. The program only
    /// downloads with a "stored login"; this is one. `oauth` must be null, or
    /// it counts as an empty OAuth login.
    pub fn login(key: &str) -> String {
        serde_json::json!({ "oauth": null, "api_key": key }).to_string()
    }
}

/// Where one installation reads and writes.
#[derive(Debug)]
pub struct InstallPaths<'a> {
    /// The `.wabbajack` file the engine saves.
    pub list_file: &'a Path,
    pub output: &'a Path,
    pub downloads: &'a Path,
}

/// The arguments to download and install `list`.
pub fn install_args(list: &str, paths: &InstallPaths<'_>) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["install".into(), "-m".into(), list.into()];
    for (flag, path) in [
        ("-w", paths.list_file),
        ("-o", paths.output),
        ("-d", paths.downloads),
    ] {
        args.push(flag.into());
        args.push(path.into());
    }
    args
}

/// One modlist of the gallery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modlist {
    /// `repository/machineURL`, what the program calls it.
    pub id: String,
    pub title: String,
    pub author: String,
    pub version: String,
    pub game: String,
    pub readme: Option<String>,
    pub image: Option<String>,
    pub summary: String,
    pub tags: Vec<String>,
    pub website: Option<String>,
    pub discord: Option<String>,
    pub download_bytes: u64,
    pub installed_bytes: u64,
    /// Featured by the Wabbajack team; see [`mark_official`].
    pub official: bool,
    pub nsfw: bool,
}

#[derive(Deserialize)]
struct Entry {
    title: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    version: String,
    game: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    nsfw: bool,
    #[serde(default)]
    utility_list: bool,
    #[serde(default)]
    force_down: bool,
    links: Links,
    #[serde(default)]
    download_metadata: Option<Sizes>,
}

#[derive(Deserialize)]
struct Links {
    #[serde(rename = "machineURL")]
    machine_url: String,
    #[serde(default)]
    readme: Option<String>,
    #[serde(default)]
    image: Option<String>,
    #[serde(rename = "websiteURL", default)]
    website: Option<String>,
    #[serde(rename = "discordURL", default)]
    discord: Option<String>,
}

#[derive(Deserialize)]
struct Sizes {
    #[serde(rename = "SizeOfArchives", default)]
    archives: u64,
    #[serde(rename = "SizeOfInstalledFiles", default)]
    installed: u64,
}

/// The repositories of `repositories.json`.
pub fn parse_repositories(body: &[u8]) -> anyhow::Result<BTreeMap<String, String>> {
    Ok(serde_json::from_slice(body)?)
}

/// The featured lists of `featured_lists.json`, in lower case.
pub fn parse_featured(body: &[u8]) -> anyhow::Result<HashSet<String>> {
    let ids: Vec<String> = serde_json::from_slice(body)?;
    Ok(ids.into_iter().map(|id| id.to_lowercase()).collect())
}

/// Mark the lists Wabbajack counts as official: those of its own featured
/// repository and those named in [`parse_featured`].
pub fn mark_official(lists: &mut [Modlist], featured: &HashSet<String>) {
    for list in lists {
        list.official = list
            .id
            .split_once('/')
            .is_some_and(|(repository, _)| repository == OFFICIAL_REPOSITORY)
            || featured.contains(&list.id.to_lowercase());
    }
}

/// The lists of one repository. Lists that are down and tools are left out,
/// as is any entry that cannot be read.
pub fn parse_lists(repository: &str, body: &[u8]) -> anyhow::Result<Vec<Modlist>> {
    let entries: Vec<serde_json::Value> = serde_json::from_slice(body)?;
    Ok(entries
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Entry>(v).ok())
        .filter(|e| !(e.utility_list || e.force_down))
        .map(|e| {
            let sizes = e.download_metadata;
            Modlist {
                id: format!("{repository}/{}", e.links.machine_url),
                title: e.title,
                author: e.author,
                version: e.version,
                game: e.game,
                readme: e.links.readme.filter(|r| r.starts_with("https://")),
                image: e.links.image.filter(|r| r.starts_with("https://")),
                summary: e.description,
                tags: e.tags,
                website: e.links.website.filter(|r| r.starts_with("https://")),
                discord: e.links.discord.filter(|r| r.starts_with("https://")),
                download_bytes: sizes.as_ref().map_or(0, |s| s.archives),
                installed_bytes: sizes.as_ref().map_or(0, |s| s.installed),
                official: false,
                nsfw: e.nsfw,
            }
        })
        .collect())
}

/// One file a list downloads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListFile {
    pub name: String,
    pub author: String,
    pub version: String,
    pub summary: String,
    pub image: Option<String>,
    pub size_bytes: u64,
}

/// Where the gallery publishes what a list holds, for a `Modlist::id`.
pub fn contents_url(id: &str) -> Option<String> {
    let (repository, list) = id.split_once('/')?;
    let plain = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_. ".contains(c))
    };
    (plain(repository) && plain(list)).then(|| {
        format!(
            "https://raw.githubusercontent.com/wabbajack-tools/mod-lists/master/reports/{repository}/{}/status.json",
            list.replace(' ', "%20")
        )
    })
}

#[derive(Deserialize)]
struct Report {
    #[serde(rename = "Archives")]
    archives: Vec<ReportEntry>,
}

#[derive(Deserialize)]
struct ReportEntry {
    #[serde(rename = "Original")]
    original: Archive,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Archive {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    state: serde_json::Value,
}

/// The files of a list's status report, by name. The game's own files are
/// left out.
pub fn parse_contents(body: &[u8]) -> anyhow::Result<Vec<ListFile>> {
    let report: Report = serde_json::from_slice(body)?;
    let mut files: Vec<ListFile> = report
        .archives
        .into_iter()
        .map(|e| e.original)
        .filter(|a| {
            !a.state
                .get("$type")
                .and_then(|t| t.as_str())
                .is_some_and(|t| t.starts_with("GameFileSource"))
        })
        .map(|a| {
            let text = |key: &str| {
                a.state
                    .get(key)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            let (title, image) = (text("Name"), text("ImageURL"));
            ListFile {
                author: text("Author"),
                version: text("Version"),
                summary: text("Description"),
                image: image.starts_with("https://").then_some(image),
                name: if title.is_empty() { a.name } else { title },
                size_bytes: a.size,
            }
        })
        .collect();
    files.sort_by_cached_key(|f| f.name.to_lowercase());
    Ok(files)
}

/// Whether a list is for the game Nexus Mods calls `domain`. The gallery uses
/// Nexus's names, in any case, apart from a few.
pub fn is_for_game(list_game: &str, domain: &str) -> bool {
    let game = list_game.to_ascii_lowercase();
    let game = match game.as_str() {
        "vtmb" => "vampirebloodlines",
        "sevendaystodie" => "7daystodie",
        "stalker2" => "stalker2heartofchornobyl",
        other => other,
    };
    game.eq_ignore_ascii_case(domain)
}

/// A line of the program's output, without time and level.
pub fn message_of(line: &str) -> &str {
    let line = line.trim();
    // `00:00:00.343 [INFO] …`
    match line.split_once(' ') {
        Some((time, rest))
            if time.contains(':') && time.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            rest.split_once("] ")
                .filter(|(level, _)| level.starts_with('['))
                .map_or(rest, |(_, message)| message)
        }
        _ => line,
    }
}

/// The installation step a line announces.
pub fn step_of(line: &str) -> Option<&str> {
    message_of(line).strip_prefix("Next Step: ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_gallery_and_leaves_out_what_cannot_be_installed() {
        let body = br#"[
          {"title":"Good","author":"A","version":"1.0","game":"skyrimspecialedition",
           "links":{"machineURL":"good","readme":"https://example.org/r"},
           "download_metadata":{"SizeOfArchives":5,"SizeOfInstalledFiles":7}},
          {"title":"Down","game":"skyrimspecialedition","force_down":true,"links":{"machineURL":"d"}},
          {"title":"Tool","game":"skyrimspecialedition","utility_list":true,"links":{"machineURL":"t"}},
          {"title":"Broken"}
        ]"#;
        let lists = parse_lists("repo", body).unwrap_or_default();
        assert_eq!(lists.len(), 1);
        let list = lists.first().cloned();
        assert_eq!(list.as_ref().map(|l| l.id.as_str()), Some("repo/good"));
        assert_eq!(
            list.map(|l| (l.download_bytes, l.installed_bytes)),
            Some((5, 7))
        );
    }

    #[test]
    fn tells_official_and_adult_lists_apart() {
        let body = br#"[
          {"title":"A","game":"g","links":{"machineURL":"Featured"}},
          {"title":"B","game":"g","nsfw":true,"links":{"machineURL":"other"}}
        ]"#;
        let featured = parse_featured(br#"["Repo/featured"]"#).unwrap_or_default();
        let mut lists = parse_lists("repo", body).unwrap_or_default();
        mark_official(&mut lists, &featured);
        let flags: Vec<_> = lists.iter().map(|l| (l.official, l.nsfw)).collect();
        assert_eq!(flags, [(true, false), (false, true)]);
        let mut own = parse_lists("wj-featured", body).unwrap_or_default();
        mark_official(&mut own, &HashSet::new());
        assert!(own.iter().all(|l| l.official));
    }

    #[test]
    fn reads_what_a_list_holds_without_the_games_files() {
        let body = br#"{"Archives":[
          {"Original":{"Name":"b.7z","Size":3,"State":{"$type":"HttpDownloader, W"}}},
          {"Original":{"Name":"a.zip","Size":5,"State":{"$type":"NexusDownloader, W",
             "Name":"A Mod","Author":"Me","ImageURL":"https://example.org/i.png"}}},
          {"Original":{"Name":"game.dll","State":{"$type":"GameFileSourceDownloader, W"}}}
        ]}"#;
        let files = parse_contents(body).unwrap_or_default();
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["A Mod", "b.7z"]);
        assert!(contents_url("wj-featured/tpf").is_some());
        assert_eq!(contents_url("../tpf"), None);
        assert_eq!(contents_url("repo/a/b"), None);
    }

    #[test]
    fn matches_games_by_their_nexus_name() {
        assert!(is_for_game("Fallout4", "fallout4"));
        assert!(is_for_game("vtmb", "vampirebloodlines"));
        assert!(!is_for_game("skyrim", "skyrimspecialedition"));
    }

    #[test]
    fn finds_the_steps_in_the_output() {
        assert_eq!(
            step_of("00:00:01.2 [INFO] Next Step: Installing files"),
            Some("Installing files")
        );
        assert_eq!(step_of("00:00:01.2 [INFO] Loaded 247 lists"), None);
        assert_eq!(message_of("00:00:00.3 [ERROR] no space"), "no space");
    }

    #[test]
    fn hands_over_the_key_as_a_stored_login() {
        let login: serde_json::Value =
            serde_json::from_str(&engine::login("k")).unwrap_or_default();
        assert_eq!(login, serde_json::json!({ "api_key": "k", "oauth": null }));
    }
}
