//! Package/build selection, extra-file filtering, and ProseMirror description
//! extraction for Game Jolt payloads.

use std::collections::HashMap;

use serde_json::Value;

use crate::model::{GameBuild, GameOverview, GamePackage, GameRelease, LaunchOption, Os, Sellable};

/// Whether the logged-in user can download `package` based on `sellables`.
pub fn is_package_accessible(package: &GamePackage, sellables: &[Sellable]) -> bool {
    if package.is_game_owner {
        return true;
    }
    let Some(sellable) = sellables.iter().find(|s| s.package_id() == package.id) else {
        return true;
    };
    if sellable.is_owned {
        return true;
    }
    matches!(
        sellable.sellable_type.to_ascii_lowercase().as_str(),
        "" | "free" | "pwyw"
    )
}

/// One installable package/build choice for a target OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageCandidate {
    pub package: GamePackage,
    pub release: Option<GameRelease>,
    pub build: GameBuild,
    pub executable_path: Option<String>,
}

impl PackageCandidate {
    pub fn display_name(&self, game_title: &str) -> String {
        let pkg = self.package.title.trim();
        let base = if pkg.is_empty() { game_title } else { pkg };
        match self
            .release
            .as_ref()
            .map(|r| r.version_number.trim())
            .filter(|v| !v.is_empty())
        {
            Some(ver) => format!("{base} ({ver})"),
            None => base.to_string(),
        }
    }

    pub fn version(&self) -> Option<String> {
        self.release
            .as_ref()
            .map(|r| r.version_number.trim().to_string())
            .filter(|v| !v.is_empty())
    }
}

/// Downloadable non-OS extra file (soundtrack, artbook, `os_other` goodies).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraBuildCandidate {
    pub package_title: String,
    pub build: GameBuild,
}

/// Best accessible downloadable package/build candidates for `os`, sorted by
/// package sort order (primary package first).
pub fn playable_packages(overview: &GameOverview, os: Os) -> Vec<PackageCandidate> {
    let releases_by_id: HashMap<u64, &GameRelease> =
        overview.releases.iter().map(|r| (r.id, r)).collect();

    let mut packages: Vec<&GamePackage> = overview
        .packages
        .iter()
        .filter(|p| {
            (p.status.is_empty() || p.status.eq_ignore_ascii_case("active"))
                && is_package_accessible(p, &overview.sellables)
        })
        .collect();
    packages.sort_by_key(|p| (p.sort, p.id));

    let mut out = Vec::new();
    for package in packages {
        let mut builds: Vec<&GameBuild> = overview
            .builds
            .iter()
            .filter(|b| {
                b.game_package_id == package.id && b.is_active_downloadable() && b.supports(os)
            })
            .collect();
        if builds.is_empty() {
            continue;
        }
        // Prefer latest published release, 64-bit, non-installer archives, newest modified.
        builds.sort_by_key(|b| {
            let pub_on = releases_by_id
                .get(&b.game_release_id)
                .map(|r| r.published_on)
                .unwrap_or(0);
            (
                std::cmp::Reverse(pub_on),
                std::cmp::Reverse(b.supports_64(os)),
                b.is_installer,
                std::cmp::Reverse(b.effective_modified_on()),
                std::cmp::Reverse(b.id),
            )
        });
        let Some(&best) = builds.first() else {
            continue;
        };
        let executable_path = best_launch_option(&overview.launch_options, best.id, os);
        out.push(PackageCandidate {
            package: package.clone(),
            release: releases_by_id.get(&best.game_release_id).copied().cloned(),
            build: best.clone(),
            executable_path,
        });
    }
    out
}

/// Accessible downloadable `os_other`-only builds (e.g. soundtracks, PDFs,
/// goodies) offered beside the game.
pub fn extra_candidates(overview: &GameOverview) -> Vec<ExtraBuildCandidate> {
    let mut packages: Vec<&GamePackage> = overview
        .packages
        .iter()
        .filter(|p| {
            (p.status.is_empty() || p.status.eq_ignore_ascii_case("active"))
                && is_package_accessible(p, &overview.sellables)
        })
        .collect();
    packages.sort_by_key(|p| (p.sort, p.id));

    let mut out = Vec::new();
    for package in packages {
        for build in overview.builds.iter().filter(|b| {
            b.game_package_id == package.id
                && b.is_active_downloadable()
                && b.os_other
                && !b.supports(Os::Windows)
                && !b.supports(Os::Linux)
                && !b.supports(Os::Mac)
        }) {
            out.push(ExtraBuildCandidate {
                package_title: package.title.clone(),
                build: build.clone(),
            });
        }
    }
    out
}

fn best_launch_option(options: &[LaunchOption], build_id: u64, os: Os) -> Option<String> {
    let mut matching: Vec<&LaunchOption> = options
        .iter()
        .filter(|o| {
            o.game_build_id == build_id && o.matches_os(os) && !o.executable_path.trim().is_empty()
        })
        .collect();
    matching.sort_by_key(|o| std::cmp::Reverse(o.is_64()));
    matching
        .first()
        .map(|o| o.executable_path.trim().to_string())
}

/// Extract readable plain text from Game Jolt's ProseMirror `description_content`
/// JSON string. Returns `None` if input is empty or not valid ProseMirror JSON.
pub fn prosemirror_to_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let doc: Value = serde_json::from_slice(trimmed.as_bytes()).ok()?;
    let nodes = doc.get("content").and_then(Value::as_array)?;
    let mut out = String::new();
    for node in nodes {
        render_prosemirror_node(node, &mut out, 0);
    }
    let cleaned = out.trim().to_string();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn render_prosemirror_node(node: &Value, out: &mut String, depth: usize) {
    if depth > 32 {
        return;
    }
    let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "text" => {
            if let Some(t) = node.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
        }
        "hardBreak" => out.push('\n'),
        "paragraph" | "heading" | "codeBlock" => {
            if let Some(children) = node.get("content").and_then(Value::as_array) {
                let start = out.len();
                for child in children {
                    render_prosemirror_node(child, out, depth + 1);
                }
                if out.len() > start {
                    push_block_break(out);
                }
            }
        }
        "listItem" => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("- ");
            if let Some(children) = node.get("content").and_then(Value::as_array) {
                for child in children {
                    render_prosemirror_node(child, out, depth + 1);
                }
            }
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        "bulletList" | "orderedList" | "blockquote" | "spoiler" => {
            if let Some(children) = node.get("content").and_then(Value::as_array) {
                for child in children {
                    render_prosemirror_node(child, out, depth + 1);
                }
            }
            push_block_break(out);
        }
        _ => {
            if let Some(children) = node.get("content").and_then(Value::as_array) {
                for child in children {
                    render_prosemirror_node(child, out, depth + 1);
                }
            }
        }
    }
}

fn push_block_break(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
    if out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else if !out.is_empty() {
        out.push_str("\n\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SellableResource;

    #[test]
    fn prosemirror_extracts_readable_paragraphs_and_lists() {
        let doc = r#"{
            "version": "3",
            "content": [
                {"type": "heading", "content": [{"type": "text", "text": "About"}]},
                {"type": "paragraph", "content": [
                    {"type": "text", "text": "Hello "},
                    {"type": "text", "marks": [{"type": "strong"}], "text": "world"}
                ]},
                {"type": "bulletList", "content": [
                    {"type": "listItem", "content": [
                        {"type": "paragraph", "content": [{"type": "text", "text": "First"}]}
                    ]},
                    {"type": "listItem", "content": [
                        {"type": "paragraph", "content": [{"type": "text", "text": "Second"}]}
                    ]}
                ]}
            ]
        }"#;
        let text = prosemirror_to_text(doc).expect("parsed text");
        assert!(text.contains("About"));
        assert!(text.contains("Hello world"));
        assert!(text.contains("- First"));
        assert!(text.contains("- Second"));
        assert_eq!(prosemirror_to_text("not json"), None);
    }

    #[test]
    fn sellables_filter_blocks_unowned_paid_packages_and_keeps_free_demo() {
        let overview = GameOverview {
            packages: vec![
                GamePackage {
                    id: 1,
                    title: "Full Game".into(),
                    sort: 1,
                    status: "active".into(),
                    ..Default::default()
                },
                GamePackage {
                    id: 2,
                    title: "Free Demo".into(),
                    sort: 2,
                    status: "active".into(),
                    ..Default::default()
                },
            ],
            sellables: vec![
                Sellable {
                    id: 10,
                    sellable_type: "paid".into(),
                    is_owned: false,
                    resource_model: Some(SellableResource { id: 1 }),
                    ..Default::default()
                },
                Sellable {
                    id: 11,
                    sellable_type: "free".into(),
                    is_owned: false,
                    resource_model: Some(SellableResource { id: 2 }),
                    ..Default::default()
                },
            ],
            builds: vec![
                GameBuild {
                    id: 100,
                    game_package_id: 1,
                    build_type: "downloadable".into(),
                    os_windows_64: true,
                    ..Default::default()
                },
                GameBuild {
                    id: 200,
                    game_package_id: 2,
                    build_type: "downloadable".into(),
                    os_windows_64: true,
                    ..Default::default()
                },
            ],
            launch_options: vec![LaunchOption {
                id: 1,
                game_build_id: 200,
                os: "windows_64".into(),
                executable_path: "Demo/game.exe".into(),
            }],
            ..Default::default()
        };

        let picked = playable_packages(&overview, Os::Windows);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].package.id, 2);
        assert_eq!(picked[0].build.id, 200);
        assert_eq!(picked[0].executable_path.as_deref(), Some("Demo/game.exe"));
    }

    #[test]
    fn prefers_64bit_and_non_installer_build_in_latest_release() {
        let overview = GameOverview {
            packages: vec![GamePackage {
                id: 1,
                title: "Game".into(),
                ..Default::default()
            }],
            releases: vec![
                GameRelease {
                    id: 10,
                    game_package_id: 1,
                    version_number: "1.0.0".into(),
                    published_on: 100,
                    ..Default::default()
                },
                GameRelease {
                    id: 11,
                    game_package_id: 1,
                    version_number: "1.1.0".into(),
                    published_on: 200,
                    ..Default::default()
                },
            ],
            builds: vec![
                GameBuild {
                    id: 1,
                    game_package_id: 1,
                    game_release_id: 10,
                    build_type: "downloadable".into(),
                    os_windows_64: true,
                    ..Default::default()
                },
                GameBuild {
                    id: 2,
                    game_package_id: 1,
                    game_release_id: 11,
                    build_type: "downloadable".into(),
                    os_windows_64: true,
                    is_installer: true,
                    ..Default::default()
                },
                GameBuild {
                    id: 3,
                    game_package_id: 1,
                    game_release_id: 11,
                    build_type: "downloadable".into(),
                    os_windows: true,
                    os_windows_64: true,
                    is_installer: false,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let picked = playable_packages(&overview, Os::Windows);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].build.id, 3);
        assert_eq!(picked[0].version().as_deref(), Some("1.1.0"));
    }
}
