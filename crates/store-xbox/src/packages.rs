//! Which package of a Store product to install. A product can offer several
//! (a PC and an Xbox build of one bundle, editions of a game); the install
//! dialog lists them as builds and passes the chosen content ID back as
//! `InstallRequest::build`.

use std::collections::BTreeMap;
use std::path::Path;

use irori_core::BuildInfo;
use irori_msstore_api::ops::package_plan::{Choice, Plan};

/// Packages that install as a game: supported and not an add-on.
fn installable(plan: &Plan) -> impl Iterator<Item = &Choice> {
    plan.choices
        .iter()
        .filter(|c| c.supported && c.kind != "Durable")
}

/// Supported downloadable add-ons (`Durable`) offered by a package plan.
pub fn add_ons(plan: &Plan) -> Vec<&Choice> {
    plan.choices
        .iter()
        .filter(|c| c.supported && c.kind == "Durable")
        .collect()
}

/// Choose a downloadable add-on (`Durable`) package from `plan`.
pub fn choose_dlc<'a>(plan: &'a Plan, selected: Option<&str>) -> Option<&'a Choice> {
    let mut dlcs = plan
        .choices
        .iter()
        .filter(|c| c.supported && c.kind == "Durable");
    if let Some(selected) = selected.map(str::to_ascii_lowercase) {
        return dlcs.find(|c| c.content_id.to_ascii_lowercase() == selected);
    }
    dlcs.find(|c| c.platform == "Windows.Desktop").or_else(|| {
        plan.choices
            .iter()
            .find(|c| c.supported && c.kind == "Durable")
    })
}

/// Discover installed add-on folders under `<game_root>/dlc/` (matching product
/// IDs case-insensitively and validating package metadata or `MicrosoftGame.config`
/// at root or under `SRC/`).
pub fn discover_dlc_dirs(game_root: &Path, add_ons: &[&Choice]) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let Some(dlc_root) = find_child_dir_ci(game_root, "dlc") else {
        return found;
    };
    let Ok(entries) = std::fs::read_dir(&dlc_root) else {
        return found;
    };
    let subdirs: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            path.is_dir()
                .then(|| {
                    e.file_name()
                        .to_str()
                        .map(|n| (n.to_ascii_lowercase(), path))
                })
                .flatten()
        })
        .collect();
    for addon in add_ons {
        let pid_lower = addon.product_id.to_ascii_lowercase();
        let family_lower = addon
            .main_package_family_name
            .as_deref()
            .map(str::to_ascii_lowercase);
        if let Some((_, dir)) = subdirs.iter().find(|(name, dir)| {
            let name_match = name.as_str() == pid_lower
                || family_lower
                    .as_deref()
                    .is_some_and(|fam| name.as_str() == fam);
            name_match && is_valid_dlc_dir(dir)
        }) {
            found.insert(addon.product_id.clone(), dir.to_string_lossy().into_owned());
        }
    }
    found
}

fn find_child_dir_ci(parent: &Path, target: &str) -> Option<std::path::PathBuf> {
    let exact = parent.join(target);
    if exact.is_dir() {
        return Some(exact);
    }
    std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .find(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(target))
                && e.path().is_dir()
        })
        .map(|e| e.path())
}

fn is_valid_dlc_dir(dir: &Path) -> bool {
    dir.join(crate::install::PACKAGE_FILE).is_file()
        || dir.join(crate::install::XODUS_PACKAGE_FILE).is_file()
        || crate::config::find(dir).is_some()
}

/// The package to install: `selected` (a content ID) when it is one of the
/// product's installable packages, else the only one, else the first PC game.
pub fn choose<'a>(plan: &'a Plan, selected: Option<&str>) -> Option<&'a Choice> {
    if let Some(selected) = selected.map(str::to_ascii_lowercase) {
        return installable(plan).find(|c| c.content_id.to_ascii_lowercase() == selected);
    }
    installable(plan)
        .find(|c| c.kind == "Game" && c.platform == "Windows.Desktop")
        .or_else(|| installable(plan).find(|c| c.kind == "Game"))
        .or_else(|| installable(plan).next())
}

/// The choice offered in the install dialog, when there is more than one.
pub fn builds(plan: &Plan) -> Vec<BuildInfo> {
    let choices: Vec<&Choice> = installable(plan).collect();
    if choices.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<BuildInfo> = choices
        .into_iter()
        .map(|c| BuildInfo {
            build_id: c.content_id.clone(),
            version_name: label(c),
            date: String::new(),
            branch: None,
        })
        .collect();
    // The default first, so the dialog starts on it.
    if let Some(default) = choose(plan, None)
        && let Some(at) = out.iter().position(|b| b.build_id == default.content_id)
    {
        let item = out.remove(at);
        out.insert(0, item);
    }
    out
}

/// "Title (PC)" or the title with the package's platforms.
fn label(choice: &Choice) -> String {
    let platform = match choice.platform.as_str() {
        "Windows.Desktop" => "PC",
        "Windows.Xbox" | "Xbox.One" => "Xbox",
        other => other,
    };
    if platform.is_empty() {
        choice.title.clone()
    } else {
        format!("{} ({platform})", choice.title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(cid: &str, title: &str, platform: &str, kind: &str, supported: bool) -> Choice {
        Choice {
            product_id: "9NBLGGH4R315".into(),
            content_id: cid.into(),
            title: title.into(),
            platform: platform.into(),
            format: "MSIXVC".into(),
            kind: kind.into(),
            supported,
            parent_product_id: None,
            main_package_family_name: None,
            download_bytes: None,
            install_bytes: None,
        }
    }

    #[test]
    fn one_package_needs_no_choice() {
        let plan = Plan {
            choices: vec![choice("a", "Game", "Windows.Desktop", "Game", true)],
        };
        assert!(builds(&plan).is_empty());
        assert_eq!(choose(&plan, None).unwrap().content_id, "a");
    }

    #[test]
    fn several_packages_offer_the_pc_game_first() {
        let plan = Plan {
            choices: vec![
                choice("x", "Game", "Xbox.One", "Game", true),
                choice("p", "Game", "Windows.Desktop", "Game", true),
                choice("d", "Expansion", "Windows.Desktop", "Durable", true),
                choice("u", "Old", "Windows.Desktop", "Game", false),
            ],
        };
        let offered = builds(&plan);
        assert_eq!(offered.len(), 2);
        assert_eq!(offered[0].build_id, "p");
        assert_eq!(offered[0].version_name, "Game (PC)");
        assert_eq!(offered[1].version_name, "Game (Xbox)");
        assert_eq!(choose(&plan, None).unwrap().content_id, "p");
        assert_eq!(choose(&plan, Some("X")).unwrap().content_id, "x");
        // An add-on or an unsupported package is never installed as the game.
        assert!(choose(&plan, Some("d")).is_none());
        assert!(choose(&plan, Some("u")).is_none());
        // Add-on helpers pick supported Durable entries cleanly.
        assert_eq!(add_ons(&plan).len(), 1);
        assert_eq!(choose_dlc(&plan, None).unwrap().content_id, "d");
        assert_eq!(choose_dlc(&plan, Some("D")).unwrap().content_id, "d");
    }

    #[test]
    fn discovers_dlc_dirs_case_insensitively_and_under_src() {
        let tmp = tempfile::tempdir().unwrap();
        let dlc_dir = tmp.path().join("DLC").join("9dlc00000001");
        std::fs::create_dir_all(dlc_dir.join("SRC")).unwrap();
        std::fs::write(
            dlc_dir.join("SRC").join("MicrosoftGame.config"),
            "<Game><StoreId>9DLC00000001</StoreId></Game>",
        )
        .unwrap();
        let mut addon = choice("cid-dlc", "Expansion", "Windows.Desktop", "Durable", true);
        addon.product_id = "9DLC00000001".into();
        let plan = Plan {
            choices: vec![addon],
        };
        let discovered = discover_dlc_dirs(tmp.path(), &add_ons(&plan));
        assert_eq!(
            discovered.get("9DLC00000001").map(String::as_str),
            Some(dlc_dir.to_string_lossy().as_ref())
        );
    }
}
