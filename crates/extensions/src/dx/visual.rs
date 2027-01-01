//! Offline, deterministic recipes. Reopen only exact generated sources, save as a new project.
use super::{ExtensionKind, handle_ext_new, validate, validate_extension_dir};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

mod design;
mod source;
pub use design::{Block, Chart, Design, Time};
pub(super) use source::insert_demo_response;
pub use source::{MAX_SAMPLE, SAMPLE_BODY, Source, Target};

const PREFIX: &str = "// Irori visual 1 ";
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Badge,
    Collection,
    Panel,
    Request,
    Import,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<Design>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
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
            design: None,
            source: None,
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
    pub fn valid_title(&self) -> bool {
        !self.title.trim().is_empty()
            && self.title.chars().count() <= 32
            && !self.title.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
    }
    fn files(&self, id: &str) -> Result<(Value, String)> {
        ensure!(self.valid_title(), "Use a title with 1 to 32 characters");
        let external = matches!(self.layout, Layout::Request | Layout::Import);
        ensure!(
            external == self.source.is_some(),
            "Inconsistent data source"
        );
        if let Some(d) = &self.design {
            d.validate()?;
            ensure!(!external, "External projects do not use library filters");
        }
        let shelf = self.design.as_ref().is_some_and(|d| d.shelf);
        let (events, access) = match self.layout {
            Layout::Request | Layout::Import => self
                .source
                .as_ref()
                .context("Missing request")?
                .manifest(self.layout)?,
            Layout::Collection if shelf => (
                json!(["collection.filter", "ui.slot"]),
                json!({"library_read":true,"ui_slots":["bigpicture_shelf"]}),
            ),
            Layout::Panel if shelf => (
                json!(["collection.filter", "ui.slot"]),
                json!({"library_read":true,"ui_slots":["sidebar_page","bigpicture_shelf"]}),
            ),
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
        if external {
            js.push_str(include_str!("visual/request.js"));
            js.push_str(if self.layout == Layout::Import {
                include_str!("visual/import.js")
            } else {
                include_str!("visual/response.js")
            });
        } else if self.layout == Layout::Badge {
            js.push_str(r#"irori.registerHook("ui.slot", () => ({ type: "badge", label: recipe.title, tone: "accent" }));
"#);
        } else if self.design.is_some() {
            js.push_str(include_str!("visual/library.js"));
            if self.layout == Layout::Panel {
                js.push_str(&format!("const source = {};\n", serde_json::to_string(id)?));
                js.push_str(include_str!("visual/panel.js"));
            }
            if shelf {
                js.push_str(include_str!("visual/shelf.js"));
            }
            let hook = match (self.layout, shelf) {
                (Layout::Panel, true) => {
                    r#"irori.registerHook("ui.slot", ({slot}) => slot === "bigpicture_shelf" ? shelf() : panel());"#
                }
                (Layout::Panel, false) => r#"irori.registerHook("ui.slot", panel);"#,
                (Layout::Collection, true) => r#"irori.registerHook("ui.slot", shelf);"#,
                _ => "",
            };
            js.push_str(hook);
            js.push('\n');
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
