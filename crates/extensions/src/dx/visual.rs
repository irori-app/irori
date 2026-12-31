//! Offline, deterministic recipes. Reopen only exact generated sources, save as a new project.
use super::{ExtensionKind, handle_ext_new, validate, validate_extension_dir};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

const PREFIX: &str = "// Irori visual 1 ";
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Badge,
    Collection,
    Panel,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub layout: Layout,
    pub title: String,
    pub installed: bool,
    pub unplayed: bool,
    pub alphabetical: bool,
    pub public: bool,
}
impl Default for Recipe {
    fn default() -> Self {
        Self {
            layout: Layout::Panel,
            title: String::new(),
            installed: true,
            unplayed: true,
            alphabetical: true,
            public: false,
        }
    }
}
pub const GAMES: [(&str, bool, u32); 5] = [
    ("Solstice", true, 0),
    ("Vale Verde", true, 47),
    ("Bruma", false, 0),
    ("Aurora", true, 0),
    ("Cobalt", false, 225),
];

pub(super) fn fixture() -> Value {
    json!({"games":GAMES.iter().enumerate().map(|(n,(name,installed,minutes))|json!({
        "key":format!("steam:{n}"),"app_name":n.to_string(),"runner":"steam","title":name,
        "tags":[],"genres":[],"is_installed":installed,"playtime_mins":minutes
    })).collect::<Vec<_>>()})
}
pub(super) fn generated(source: &str) -> bool {
    source.starts_with(PREFIX)
}

impl Recipe {
    pub fn preview(&self) -> Vec<&'static str> {
        let mut titles: Vec<_> = GAMES
            .iter()
            .filter(|(_, installed, minutes)| {
                (!self.installed || *installed) && (!self.unplayed || *minutes == 0)
            })
            .map(|g| g.0)
            .collect();
        if self.alphabetical {
            titles.sort_unstable();
        }
        titles
    }
    fn files(&self, id: &str) -> Result<(Value, String)> {
        ensure!(
            !self.title.trim().is_empty()
                && self.title.chars().count() <= 32
                && !self.title.chars().any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            "Use a title with 1 to 32 characters"
        );
        let (events, access) = match self.layout {
            Layout::Badge => (json!(["ui.slot"]), json!({"ui_slots":["game_card_badge"]})),
            Layout::Collection => (json!(["collection.filter"]), json!({"library_read":true})),
            Layout::Panel => (
                json!(["collection.filter", "ui.slot"]),
                json!({"library_read":true,"ui_slots":["sidebar_page"]}),
            ),
        };
        let manifest = json!({"manifest_version":1,"api_version":"1","id":id,"name":self.title,"version":"0.1.0","entry":"index.js","events":events,"permissions":access});
        let rule = serde_json::to_string(self)?
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        let mut js = format!(
            "{PREFIX}{rule}\n/// <reference path=\"./irori.d.ts\" />\nconst recipe = {rule};\n"
        );
        if self.layout == Layout::Badge {
            js.push_str(r#"irori.registerHook("ui.slot", () => ({ type: "badge", label: recipe.title, tone: "accent" }));
"#);
        } else {
            js.push_str(r#"irori.registerHook("collection.filter", ({ games }) => {
  const items = games.filter(g => (!recipe.installed || g.is_installed) && (!recipe.unplayed || g.playtime_mins === 0));
  if (recipe.alphabetical) items.sort((a,b) => a.title < b.title ? -1 : a.title > b.title ? 1 : 0);
  return [{ id: "selection", name: recipe.title, public: recipe.public, ranked: true,
    game_keys: items.map(g => g.key), metric: items.length,
    ...(recipe.public ? {value: items.length, values: Object.fromEntries(items.slice(0,1024).map(g => [g.key, recipe.title]))} : {}) }];
});
"#);
            if self.layout == Layout::Panel {
                js.push_str(&format!("const source = {};\n", serde_json::to_string(id)?));
                js.push_str(r#"irori.registerHook("ui.slot", () => ({
  type: "card", title: recipe.title, children: [
    { type: "summary", source, collection: "selection" },
    { type: "grid", columns: 3, children: [0,1,2].map(index => ({ type: "cover", collection: "selection", index })) }
  ]
}));
"#);
            }
        }
        Ok((manifest, js))
    }

    pub fn save_as(&self, dir: &Path) -> Result<()> {
        self.files("community.preview")?;
        let tmp = tempfile::tempdir()?;
        let sub = tmp
            .path()
            .join(dir.file_name().context("Choose a new project folder")?);
        let created = handle_ext_new(&sub, ExtensionKind::Collection)?;
        ensure!(created.exit_code == 0, "{}", created.stderr);
        let id = validate_extension_dir(&sub, false)
            .ext_id
            .context("Choose a valid project ID")?;
        let (manifest, source) = self.files(&id)?;
        std::fs::write(
            sub.join("extension.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        std::fs::write(sub.join("index.js"), source)?;
        let report = validate_extension_dir(&sub, true);
        ensure!(
            report.is_ok(),
            "{}",
            validate::format_human_ext_report(&report)
        );
        std::fs::create_dir(dir)
            .context("Choose a new folder to keep your existing project intact")?;
        for file in [
            "index.js",
            "extension.json",
            "irori.d.ts",
            "extension-v1.schema.json",
        ] {
            let mut target = std::fs::File::create_new(dir.join(file))?;
            std::io::copy(&mut std::fs::File::open(sub.join(file))?, &mut target)?;
        }
        Ok(())
    }

    pub fn reopen(dir: &Path) -> Result<Option<Self>> {
        let bytes = validate::read_regular_bounded(
            &dir.join("index.js"),
            crate::consent::MAX_EXTENSION_BUNDLE_BYTES,
        )?;
        let js = std::str::from_utf8(&bytes)?;
        let Some(line) = js.lines().next().and_then(|s| s.strip_prefix(PREFIX)) else {
            return Ok(None);
        };
        let recipe: Self = serde_json::from_str(line)?;
        let meta: Value = serde_json::from_slice(&validate::read_regular_bounded(
            &dir.join("extension.json"),
            crate::consent::MAX_EXTENSION_MANIFEST_BYTES,
        )?)?;
        let id = meta["id"].as_str().context("Missing project ID")?;
        let (expected, source) = recipe.files(id)?;
        Ok((source == js && expected == meta).then_some(recipe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_visual_layout_round_trips_and_preserves_edits() {
        for layout in [Layout::Badge, Layout::Collection, Layout::Panel] {
            let tmp = tempfile::tempdir().unwrap();
            let p = tmp.path().join("community.first");
            let r = Recipe {
                layout,
                title: "First play".into(),
                ..Default::default()
            };
            assert_eq!(r.preview(), vec!["Aurora", "Solstice"]);
            r.save_as(&p).unwrap();
            assert_eq!(Recipe::reopen(&p).unwrap(), Some(r.clone()));
            assert!(r.save_as(&p).is_err());
            let file = p.join("index.js");
            let mut js = std::fs::read_to_string(&file).unwrap();
            js.push_str("// my edit");
            std::fs::write(file, js).unwrap();
            assert_eq!(Recipe::reopen(&p).unwrap(), None);
        }
    }
}
